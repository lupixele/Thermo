using System;
using System.Diagnostics;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.UI.Composition;
using Microsoft.UI.Composition.SystemBackdrops;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using ThermoDock.Interop;
using ThermoDock.Models;
using ThermoDock.Services;
using Windows.UI;
using Windows.UI.ViewManagement;
using WinRT;
using WinUIEx;

namespace ThermoDock.Dock;

/// <summary>
/// Standalone Windows 11 AppBar Dock window for Thermo, with taskbar-matched
/// dark/light Acrylic tinting and foreground-aware fullscreen z-order handling
/// so switching out of a fullscreen app never leaves an empty AppBar hole.
/// </summary>
public sealed partial class DockWindow : WindowEx
{
    private enum DockAppBarMode
    {
        None,
        Pinned,
        AutoHide,
    }

    private static readonly Windows.UI.Color DarkAcrylicColor = Windows.UI.Color.FromArgb(255, 28, 28, 28);
    private static readonly Windows.UI.Color LightAcrylicColor = Windows.UI.Color.FromArgb(255, 243, 243, 243);

    private static readonly TimeSpan AutoHideCollapseDelay = TimeSpan.FromMilliseconds(250);
    private static readonly TimeSpan RevealPollInterval = TimeSpan.FromMilliseconds(50);
    private static readonly TimeSpan SlideRevealDuration = TimeSpan.FromMilliseconds(200);
    private static readonly TimeSpan SlideCollapseDuration = TimeSpan.FromMilliseconds(150);
    private static readonly TimeSpan SlideFrameInterval = TimeSpan.FromMilliseconds(8);
    private static readonly TimeSpan SensorPollInterval = TimeSpan.FromMilliseconds(1500);

    private readonly UISettings _uiSettings = new();

    private IntPtr _hwnd;
    private NativeMethods.APPBARDATA _appBarData;
    private uint _wmTaskbarRestart;
    private IntPtr _originalWndProc;
    private NativeMethods.WndProcDelegate? _customWndProc;
    private IntPtr _foregroundHook;
    private NativeMethods.WinEventDelegate? _foregroundWinEventDelegate;

    private DockAppBarMode _appBarMode;
    private bool _autoHideRegistrationSucceeded;
    private bool _isWindowTopmost;
    private bool _isFullScreenAppOpen;
    private bool _isDockRevealed = true;
    private bool _trackingMouseLeave;
    private bool _isDisposed;
    private bool _trayCreated;

    private NativeMethods.RECT _revealedRect;
    private NativeMethods.RECT _collapsedRect;
    private Rectangle _revealArea;

    private DesktopAcrylicController? _acrylicController;
    private MicaController? _micaController;
    private SystemBackdropConfiguration? _configurationSource;
    private DockBackdrop? _appliedBackdrop;
    private bool? _appliedIsLight;

    private DispatcherQueueTimer? _sensorTimer;
    private DispatcherQueueTimer? _collapseTimer;
    private DispatcherQueueTimer? _revealPollTimer;
    private DispatcherQueueTimer? _slideTimer;
    private NativeMethods.RECT _slideFromRect;
    private NativeMethods.RECT _slideToRect;
    private bool _slideIsRevealing;
    private Stopwatch? _slideStopwatch;
    private bool _refreshingSensors;

    public DockWindow()
    {
        InitializeComponent();

        IsTitleBarVisible = false;
        IsResizable = false;
        IsMinimizable = false;
        IsMaximizable = false;
        IsShownInSwitchers = false;

        if (AppWindow.Presenter is Microsoft.UI.Windowing.OverlappedPresenter overlappedPresenter)
        {
            overlappedPresenter.SetBorderAndTitleBar(false, false);
            overlappedPresenter.IsResizable = false;
        }

        _hwnd = WinRT.Interop.WindowNative.GetWindowHandle(this);

        int exStyle = NativeMethods.GetWindowLong(_hwnd, NativeMethods.GWL_EXSTYLE);
        NativeMethods.SetWindowLong(_hwnd, NativeMethods.GWL_EXSTYLE, exStyle | (int)NativeMethods.WS_EX_TOOLWINDOW);

        int style = NativeMethods.GetWindowLong(_hwnd, NativeMethods.GWL_STYLE);
        style &= ~(int)(NativeMethods.WS_MINIMIZEBOX | NativeMethods.WS_MAXIMIZEBOX);
        NativeMethods.SetWindowLong(_hwnd, NativeMethods.GWL_STYLE, style);

        RemoveWindowBorder();

        _wmTaskbarRestart = NativeMethods.RegisterWindowMessage("TaskbarCreated");
        _customWndProc = CustomWndProc;
        var procPtr = Marshal.GetFunctionPointerForDelegate(_customWndProc);
        _originalWndProc = NativeMethods.SetWindowLongPtr(_hwnd, NativeMethods.GWLP_WNDPROC, procPtr);

        _foregroundWinEventDelegate = OnForegroundWindowChanged;
        _foregroundHook = NativeMethods.SetWinEventHook(
            NativeMethods.EVENT_SYSTEM_FOREGROUND,
            NativeMethods.EVENT_SYSTEM_FOREGROUND,
            IntPtr.Zero,
            _foregroundWinEventDelegate,
            0,
            0,
            NativeMethods.WINEVENT_OUTOFCONTEXT);

        InitializeBackdropSupport();
        SetupTrayIcon();

        _uiSettings.ColorValuesChanged += UiSettings_ColorValuesChanged;
        DockBar.QuitRequested += () => Close();
        SettingsService.Instance.SettingsChanged += OnSettingsChanged;
        Activated += DockWindow_Activated;

        ApplySettingsAndPosition();
        StartSensorPolling();
    }

    private void UiSettings_ColorValuesChanged(UISettings sender, object args)
    {
        DispatcherQueue.TryEnqueue(() =>
        {
            if (!_isDisposed)
            {
                UpdateBackdrop(SettingsService.Instance.Current.Backdrop, force: true);
            }
        });
    }

    private bool IsSystemLightTheme()
    {
        var bg = _uiSettings.GetColorValue(UIColorType.Background);
        return bg.R > 128;
    }

    private void RemoveWindowBorder()
    {
        HwndExtensions.ToggleWindowStyle(_hwnd, false, WindowStyle.TiledWindow);
        uint cornerPref = 0;
        _ = NativeMethods.DwmSetWindowAttribute(_hwnd, NativeMethods.DWMWA_WINDOW_CORNER_PREFERENCE, ref cornerPref, sizeof(uint));
        uint borderNone = NativeMethods.DWMWA_COLOR_NONE;
        _ = NativeMethods.DwmSetWindowAttribute(_hwnd, NativeMethods.DWMWA_BORDER_COLOR, ref borderNone, sizeof(uint));
    }

    private void DockWindow_Activated(object sender, WindowActivatedEventArgs args)
    {
        RemoveWindowBorder();
        EvaluateFullscreenState();
    }

    private void OnSettingsChanged(DockSettings settings)
    {
        DispatcherQueue.TryEnqueue(() =>
        {
            if (!_isDisposed)
            {
                ApplySettingsAndPosition();
            }
        });
    }

    private void ApplySettingsAndPosition()
    {
        var settings = SettingsService.Instance.Current;
        DockBar.ApplySettings(settings);
        UpdateBackdrop(settings.Backdrop);

        var desiredMode = settings.AutoHide ? DockAppBarMode.AutoHide : DockAppBarMode.Pinned;
        var edge = GetAppBarEdge(settings.Side);

        if (_appBarData.hWnd != IntPtr.Zero)
        {
            if (_appBarData.uEdge == edge && _appBarMode == desiredMode)
            {
                UpdateWindowPosition();
                EvaluateFullscreenState();
                return;
            }

            DestroyAppBar();
        }

        CreateAppBar();
        EvaluateFullscreenState();
    }

    private void OnForegroundWindowChanged(IntPtr hWinEventHook, uint eventType, IntPtr hwnd, int idObject, int idChild, uint dwEventThread, uint dwmsEventTime)
    {
        DispatcherQueue.TryEnqueue(() =>
        {
            if (!_isDisposed)
            {
                EvaluateFullscreenState();
            }
        });
    }

    private void EvaluateFullscreenState()
    {
        var isFs = IsForegroundFullscreenOnDockMonitor();
        if (isFs != _isFullScreenAppOpen)
        {
            _isFullScreenAppOpen = isFs;
            if (_isFullScreenAppOpen)
            {
                StopRevealPollTimer();
                CollapseAutoHideDock(immediate: true);
            }
            else if (_appBarMode == DockAppBarMode.AutoHide && !_isDockRevealed)
            {
                StartRevealPollTimer();
            }
        }

        UpdateTopmostState();
    }

    private bool IsForegroundFullscreenOnDockMonitor()
    {
        var fg = NativeMethods.GetForegroundWindow();
        if (fg == IntPtr.Zero || fg == _hwnd || !NativeMethods.IsWindowVisible(fg) || NativeMethods.IsIconic(fg))
        {
            return false;
        }

        var className = GetWindowClassName(fg);
        if (className is "Progman" or "WorkerW" or "Shell_TrayWnd" or "Shell_SecondaryTrayWnd" or "CEF-OSC-WIDGET")
        {
            return false;
        }

        var dockMonitor = NativeMethods.MonitorFromWindow(_hwnd, NativeMethods.MONITOR_DEFAULTTONEAREST);
        var fgMonitor = NativeMethods.MonitorFromWindow(fg, NativeMethods.MONITOR_DEFAULTTONEAREST);
        if (fgMonitor != dockMonitor)
        {
            return false;
        }

        if (!NativeMethods.GetWindowRect(fg, out var fgRect))
        {
            return false;
        }

        var monInfo = new NativeMethods.MONITORINFO { cbSize = (uint)Marshal.SizeOf<NativeMethods.MONITORINFO>() };
        if (!NativeMethods.GetMonitorInfo(dockMonitor, ref monInfo))
        {
            return false;
        }

        var mon = monInfo.rcMonitor;
        bool coversMonitor = fgRect.left <= mon.left &&
                             fgRect.top <= mon.top &&
                             fgRect.right >= mon.right &&
                             fgRect.bottom >= mon.bottom;

        if (!coversMonitor)
        {
            return false;
        }

        if (NativeMethods.SHQueryUserNotificationState(out var state) == 0 &&
            state is NativeMethods.QUERY_USER_NOTIFICATION_STATE.QUNS_RUNNING_D3D_FULL_SCREEN
                  or NativeMethods.QUERY_USER_NOTIFICATION_STATE.QUNS_PRESENTATION_MODE)
        {
            return true;
        }

        return fgRect.Width >= mon.Width && fgRect.Height >= mon.Height;
    }

    private static string GetWindowClassName(IntPtr hwnd)
    {
        var sb = new StringBuilder(128);
        int len = NativeMethods.GetClassName(hwnd, sb, sb.Capacity);
        return len > 0 ? sb.ToString(0, len) : string.Empty;
    }

    private void UpdateTopmostState(bool bringToFront = false)
    {
        var settings = SettingsService.Instance.Current;
        var shouldStayOnTop = settings.AlwaysOnTop && !_isFullScreenAppOpen;
        const uint flags = NativeMethods.SWP_NOMOVE | NativeMethods.SWP_NOSIZE | NativeMethods.SWP_NOACTIVATE;

        if (shouldStayOnTop)
        {
            if (!_isWindowTopmost || bringToFront)
            {
                NativeMethods.SetWindowPos(_hwnd, NativeMethods.HWND_TOPMOST, 0, 0, 0, 0, flags);
                _isWindowTopmost = true;
            }
            return;
        }

        if (_isFullScreenAppOpen)
        {
            NativeMethods.SetWindowPos(_hwnd, NativeMethods.HWND_BOTTOM, 0, 0, 0, 0, flags);
            _isWindowTopmost = false;
            return;
        }

        NativeMethods.SetWindowPos(_hwnd, NativeMethods.HWND_TOPMOST, 0, 0, 0, 0, flags);
        NativeMethods.SetWindowPos(_hwnd, NativeMethods.HWND_NOTOPMOST, 0, 0, 0, 0, flags);
        _isWindowTopmost = false;
    }

    #region AppBar & Positioning

    private void CreateAppBar()
    {
        _appBarData = new NativeMethods.APPBARDATA
        {
            cbSize = (uint)Marshal.SizeOf<NativeMethods.APPBARDATA>(),
            hWnd = _hwnd,
            uCallbackMessage = NativeMethods.WM_APPBAR_CALLBACK,
        };

        _ = NativeMethods.SHAppBarMessage(NativeMethods.ABM_NEW, ref _appBarData);
        _appBarMode = DockAppBarMode.None;
        _autoHideRegistrationSucceeded = false;

        var settings = SettingsService.Instance.Current;
        if (settings.AutoHide && !IsTaskbarAutoHideOnSameEdge(settings.Side) && TrySetAutoHideRegistration(true))
        {
            _appBarMode = DockAppBarMode.AutoHide;
            _autoHideRegistrationSucceeded = true;
        }
        else
        {
            _appBarMode = DockAppBarMode.Pinned;
        }

        UpdateWindowPosition();

        if (_appBarMode == DockAppBarMode.AutoHide)
        {
            ApplyAutoHideRect(_revealedRect);
            ScheduleCollapseAutoHideDock();
        }
    }

    private void DestroyAppBar()
    {
        StopCollapseTimer();
        StopRevealPollTimer();
        StopSlideAnimation();

        if (_appBarMode == DockAppBarMode.AutoHide && !_isDockRevealed)
        {
            NativeMethods.ShowWindow(_hwnd, NativeMethods.SW_SHOWNOACTIVATE);
            _isDockRevealed = true;
        }

        if (_appBarMode == DockAppBarMode.AutoHide && _autoHideRegistrationSucceeded)
        {
            _ = TrySetAutoHideRegistration(false);
            _autoHideRegistrationSucceeded = false;
        }

        if (_appBarData.hWnd != IntPtr.Zero)
        {
            _ = NativeMethods.SHAppBarMessage(NativeMethods.ABM_REMOVE, ref _appBarData);
        }

        _appBarData = default;
        _appBarMode = DockAppBarMode.None;
    }

    private void UpdateWindowPosition()
    {
        var settings = SettingsService.Instance.Current;
        var dpi = NativeMethods.GetDpiForWindow(_hwnd);
        var scale = dpi > 0 ? dpi / 96.0 : 1.0;
        var effectiveSize = settings.Side is DockSide.Top or DockSide.Bottom ? settings.DockSize : DockSize.Default;

        if (_appBarMode == DockAppBarMode.AutoHide)
        {
            UpdateAppBarDataForEdge(settings.Side, effectiveSize, scale);
            _revealedRect = _appBarData.rc;
            _collapsedRect = BuildCollapsedRect(_revealedRect, settings.Side);
            _revealArea = GetRevealBounds(_revealedRect, GetMonitorBoundsRect(), settings.Side);
            ApplyAutoHideRect(_isDockRevealed ? _revealedRect : _collapsedRect);
            if (_isDockRevealed)
            {
                EnsureMouseLeaveTracking();
            }
            return;
        }

        UpdateAppBarDataForEdge(settings.Side, effectiveSize, scale);
        _ = NativeMethods.SHAppBarMessage(NativeMethods.ABM_QUERYPOS, ref _appBarData);

        switch (settings.Side)
        {
            case DockSide.Top:
                _appBarData.rc.bottom = _appBarData.rc.top + (int)(HeightForSize(effectiveSize) * scale);
                break;
            case DockSide.Bottom:
                _appBarData.rc.top = _appBarData.rc.bottom - (int)(HeightForSize(effectiveSize) * scale);
                break;
            case DockSide.Left:
                _appBarData.rc.right = _appBarData.rc.left + (int)(WidthForSize(effectiveSize) * scale);
                break;
            case DockSide.Right:
                _appBarData.rc.left = _appBarData.rc.right - (int)(WidthForSize(effectiveSize) * scale);
                break;
        }

        _ = NativeMethods.SHAppBarMessage(NativeMethods.ABM_SETPOS, ref _appBarData);
        NativeMethods.ShowWindow(_hwnd, NativeMethods.SW_SHOWNOACTIVATE);
        NativeMethods.MoveWindow(
            _hwnd,
            _appBarData.rc.left,
            _appBarData.rc.top,
            _appBarData.rc.Width,
            _appBarData.rc.Height,
            true);
        _isDockRevealed = true;
    }

    private void UpdateAppBarDataForEdge(DockSide side, DockSize size, double scale)
    {
        var mon = GetMonitorBoundsRect();
        var monInfo = new NativeMethods.MONITORINFO { cbSize = (uint)Marshal.SizeOf<NativeMethods.MONITORINFO>() };
        var monitor = NativeMethods.MonitorFromWindow(_hwnd, NativeMethods.MONITOR_DEFAULTTONEAREST);
        var work = NativeMethods.GetMonitorInfo(monitor, ref monInfo) ? monInfo.rcWork : mon;

        var hPx = (int)(HeightForSize(size) * scale);
        var wPx = (int)(WidthForSize(size) * scale);

        _appBarData.uEdge = GetAppBarEdge(side);
        _appBarData.rc = side switch
        {
            DockSide.Top => new NativeMethods.RECT { left = mon.left, top = mon.top, right = mon.right, bottom = mon.top + hPx },
            DockSide.Bottom => new NativeMethods.RECT { left = mon.left, top = mon.bottom - hPx, right = mon.right, bottom = mon.bottom },
            DockSide.Left => new NativeMethods.RECT { left = mon.left, top = work.top, right = mon.left + wPx, bottom = work.bottom },
            DockSide.Right => new NativeMethods.RECT { left = mon.right - wPx, top = work.top, right = mon.right, bottom = work.bottom },
            _ => _appBarData.rc,
        };
    }

    private NativeMethods.RECT GetMonitorBoundsRect()
    {
        var monitor = NativeMethods.MonitorFromWindow(_hwnd, NativeMethods.MONITOR_DEFAULTTONEAREST);
        var monInfo = new NativeMethods.MONITORINFO { cbSize = (uint)Marshal.SizeOf<NativeMethods.MONITORINFO>() };
        if (NativeMethods.GetMonitorInfo(monitor, ref monInfo))
        {
            return monInfo.rcMonitor;
        }

        return new NativeMethods.RECT
        {
            left = 0,
            top = 0,
            right = NativeMethods.GetSystemMetrics(NativeMethods.SM_CXSCREEN),
            bottom = NativeMethods.GetSystemMetrics(NativeMethods.SM_CYSCREEN),
        };
    }

    private bool TrySetAutoHideRegistration(bool register)
    {
        _appBarData.rc = GetMonitorBoundsRect();
        _appBarData.uEdge = GetAppBarEdge(SettingsService.Instance.Current.Side);
        _appBarData.lParam = register ? new IntPtr(1) : IntPtr.Zero;
        return NativeMethods.SHAppBarMessage(NativeMethods.ABM_SETAUTOHIDEBAR, ref _appBarData) != UIntPtr.Zero;
    }

    private static bool IsTaskbarAutoHideOnSameEdge(DockSide side)
    {
        var stateAbd = new NativeMethods.APPBARDATA { cbSize = (uint)Marshal.SizeOf<NativeMethods.APPBARDATA>() };
        var state = NativeMethods.SHAppBarMessage(NativeMethods.ABM_GETSTATE, ref stateAbd);
        if (((int)state & NativeMethods.ABS_AUTOHIDE) == 0)
        {
            return false;
        }

        var posAbd = new NativeMethods.APPBARDATA { cbSize = (uint)Marshal.SizeOf<NativeMethods.APPBARDATA>() };
        _ = NativeMethods.SHAppBarMessage(NativeMethods.ABM_GETTASKBARPOS, ref posAbd);
        return posAbd.uEdge == GetAppBarEdge(side);
    }

    private static uint GetAppBarEdge(DockSide side) => side switch
    {
        DockSide.Left => NativeMethods.ABE_LEFT,
        DockSide.Top => NativeMethods.ABE_TOP,
        DockSide.Right => NativeMethods.ABE_RIGHT,
        DockSide.Bottom => NativeMethods.ABE_BOTTOM,
        _ => NativeMethods.ABE_TOP,
    };

    private static double HeightForSize(DockSize size) => size == DockSize.Compact ? 24 : 38;
    private static double WidthForSize(DockSize size) => 86;

    #endregion

    #region Auto-Hide Animation

    private static NativeMethods.RECT BuildCollapsedRect(NativeMethods.RECT revealed, DockSide side)
    {
        var r = revealed;
        switch (side)
        {
            case DockSide.Top: r.bottom = r.top; break;
            case DockSide.Bottom: r.top = r.bottom; break;
            case DockSide.Left: r.right = r.left; break;
            case DockSide.Right: r.left = r.right; break;
        }
        return r;
    }

    private static Rectangle GetRevealBounds(NativeMethods.RECT dock, NativeMethods.RECT mon, DockSide side)
    {
        var area = side switch
        {
            DockSide.Top => Rectangle.FromLTRB(dock.left, mon.top, dock.right, dock.top + 2),
            DockSide.Bottom => Rectangle.FromLTRB(dock.left, dock.bottom - 1, dock.right, mon.bottom),
            DockSide.Left => Rectangle.FromLTRB(mon.left, dock.top, dock.left + 2, dock.bottom),
            DockSide.Right => Rectangle.FromLTRB(dock.right - 1, dock.top, mon.right, dock.bottom),
            _ => Rectangle.Empty,
        };
        return Rectangle.Intersect(area, Rectangle.FromLTRB(mon.left, mon.top, mon.right, mon.bottom));
    }

    private void ApplyAutoHideRect(NativeMethods.RECT rect)
    {
        if (rect.Width <= 0 || rect.Height <= 0)
        {
            NativeMethods.ShowWindow(_hwnd, NativeMethods.SW_HIDE);
            return;
        }

        NativeMethods.ShowWindow(_hwnd, NativeMethods.SW_SHOWNOACTIVATE);
        NativeMethods.MoveWindow(_hwnd, rect.left, rect.top, rect.Width, rect.Height, true);
    }

    private void ApplyAutoHideRectNoRepaint(NativeMethods.RECT rect)
    {
        if (rect.Width <= 0 || rect.Height <= 0)
        {
            NativeMethods.ShowWindow(_hwnd, NativeMethods.SW_HIDE);
            return;
        }

        NativeMethods.ShowWindow(_hwnd, NativeMethods.SW_SHOWNOACTIVATE);
        const uint flags = NativeMethods.SWP_NOZORDER | NativeMethods.SWP_NOACTIVATE | NativeMethods.SWP_NOCOPYBITS;
        NativeMethods.SetWindowPos(_hwnd, IntPtr.Zero, rect.left, rect.top, rect.Width, rect.Height, flags);
    }

    private void ScheduleCollapseAutoHideDock()
    {
        if (_appBarMode != DockAppBarMode.AutoHide || !_isDockRevealed)
        {
            return;
        }

        _collapseTimer ??= DispatcherQueue.CreateTimer();
        _collapseTimer.Stop();
        _collapseTimer.Interval = AutoHideCollapseDelay;
        _collapseTimer.IsRepeating = false;
        _collapseTimer.Tick -= CollapseTimer_Tick;
        _collapseTimer.Tick += CollapseTimer_Tick;
        _collapseTimer.Start();
    }

    private void CollapseTimer_Tick(DispatcherQueueTimer sender, object args)
    {
        if (_appBarMode == DockAppBarMode.AutoHide && _isDockRevealed && !IsCursorOverWindow(_revealedRect))
        {
            CollapseAutoHideDock(immediate: false);
        }
    }

    private void CollapseAutoHideDock(bool immediate)
    {
        if (_appBarMode != DockAppBarMode.AutoHide || !_isDockRevealed)
        {
            return;
        }

        StopCollapseTimer();
        _isDockRevealed = false;

        if (immediate)
        {
            StopSlideAnimation();
            ApplyAutoHideRect(_collapsedRect);
        }
        else
        {
            StartSlideAnimation(_revealedRect, _collapsedRect, revealing: false);
        }

        if (!_isFullScreenAppOpen)
        {
            StartRevealPollTimer();
        }
    }

    private void RevealAutoHideDock(bool immediate)
    {
        if (_appBarMode != DockAppBarMode.AutoHide || _isDockRevealed)
        {
            return;
        }

        StopRevealPollTimer();
        _isDockRevealed = true;
        UpdateTopmostState();

        if (immediate)
        {
            StopSlideAnimation();
            ApplyAutoHideRect(_revealedRect);
        }
        else
        {
            StartSlideAnimation(_collapsedRect, _revealedRect, revealing: true);
        }

        EnsureMouseLeaveTracking();
    }

    private void StartRevealPollTimer()
    {
        if (_appBarMode != DockAppBarMode.AutoHide || _isDockRevealed || _isFullScreenAppOpen)
        {
            return;
        }

        _revealPollTimer ??= DispatcherQueue.CreateTimer();
        _revealPollTimer.Stop();
        _revealPollTimer.Interval = RevealPollInterval;
        _revealPollTimer.IsRepeating = true;
        _revealPollTimer.Tick -= RevealPollTimer_Tick;
        _revealPollTimer.Tick += RevealPollTimer_Tick;
        _revealPollTimer.Start();
    }

    private void RevealPollTimer_Tick(DispatcherQueueTimer sender, object args)
    {
        if (_appBarMode != DockAppBarMode.AutoHide || _isDockRevealed || _isFullScreenAppOpen)
        {
            StopRevealPollTimer();
            return;
        }

        if (NativeMethods.GetCursorPos(out var pt) && _revealArea.Contains(pt.X, pt.Y))
        {
            RevealAutoHideDock(immediate: false);
            ScheduleCollapseAutoHideDock();
        }
    }

    private void StartSlideAnimation(NativeMethods.RECT from, NativeMethods.RECT to, bool revealing)
    {
        StopSlideAnimation();
        _slideFromRect = from;
        _slideToRect = to;
        _slideIsRevealing = revealing;
        _slideStopwatch = Stopwatch.StartNew();

        _slideTimer ??= DispatcherQueue.CreateTimer();
        _slideTimer.Interval = SlideFrameInterval;
        _slideTimer.IsRepeating = true;
        _slideTimer.Tick -= SlideTimer_Tick;
        _slideTimer.Tick += SlideTimer_Tick;
        _slideTimer.Start();
    }

    private void SlideTimer_Tick(DispatcherQueueTimer sender, object args)
    {
        if (_slideStopwatch is null)
        {
            StopSlideAnimation();
            return;
        }

        var duration = _slideIsRevealing ? SlideRevealDuration : SlideCollapseDuration;
        var t = Math.Clamp(_slideStopwatch.Elapsed.TotalMilliseconds / duration.TotalMilliseconds, 0.0, 1.0);
        var eased = 1.0 - Math.Pow(1.0 - t, 3);

        var current = new NativeMethods.RECT
        {
            left = Lerp(_slideFromRect.left, _slideToRect.left, eased),
            top = Lerp(_slideFromRect.top, _slideToRect.top, eased),
            right = Lerp(_slideFromRect.right, _slideToRect.right, eased),
            bottom = Lerp(_slideFromRect.bottom, _slideToRect.bottom, eased),
        };

        if (t >= 1.0)
        {
            StopSlideAnimation();
            ApplyAutoHideRect(_slideToRect);
        }
        else
        {
            ApplyAutoHideRectNoRepaint(current);
        }
    }

    private static int Lerp(int a, int b, double t) => a + (int)Math.Round((b - a) * t);

    private void StopCollapseTimer() => _collapseTimer?.Stop();
    private void StopRevealPollTimer() => _revealPollTimer?.Stop();
    private void StopSlideAnimation()
    {
        _slideTimer?.Stop();
        _slideStopwatch = null;
    }

    private void EnsureMouseLeaveTracking()
    {
        if (_trackingMouseLeave)
        {
            return;
        }

        var tme = new NativeMethods.TRACKMOUSEEVENT
        {
            cbSize = (uint)Marshal.SizeOf<NativeMethods.TRACKMOUSEEVENT>(),
            dwFlags = NativeMethods.TME_LEAVE,
            hwndTrack = _hwnd,
        };
        _trackingMouseLeave = NativeMethods.TrackMouseEvent(ref tme);
    }

    private static bool IsCursorOverWindow(NativeMethods.RECT rect)
    {
        return NativeMethods.GetCursorPos(out var pt) &&
               pt.X >= rect.left && pt.X < rect.right &&
               pt.Y >= rect.top && pt.Y < rect.bottom;
    }

    #endregion

    #region Backdrop (Taskbar-Matched Dark/Light Acrylic)

    private void InitializeBackdropSupport()
    {
        if (DesktopAcrylicController.IsSupported() || MicaController.IsSupported())
        {
            _configurationSource = new SystemBackdropConfiguration { IsInputActive = true };
        }
    }

    private void UpdateBackdrop(DockBackdrop backdrop, bool force = false)
    {
        bool isLight = IsSystemLightTheme();
        if (!force && _appliedBackdrop == backdrop && _appliedIsLight == isLight)
        {
            return;
        }

        Root.RequestedTheme = isLight ? ElementTheme.Light : ElementTheme.Dark;
        if (_configurationSource is not null)
        {
            _configurationSource.Theme = isLight ? SystemBackdropTheme.Light : SystemBackdropTheme.Dark;
        }

        CleanupBackdropControllers();
        SystemBackdrop = null;

        switch (backdrop)
        {
            case DockBackdrop.Transparent:
                SystemBackdrop = new TransparentTintBackdrop();
                break;

            case DockBackdrop.Mica:
                if (_configurationSource is not null && MicaController.IsSupported())
                {
                    _micaController = new MicaController { Kind = MicaKind.Base };
                    _micaController.AddSystemBackdropTarget(this.As<ICompositionSupportsSystemBackdrop>());
                    _micaController.SetSystemBackdropConfiguration(_configurationSource);
                }
                else
                {
                    SetupDesktopAcrylic(isLight);
                }
                break;

            case DockBackdrop.MicaAlt:
                if (_configurationSource is not null && MicaController.IsSupported())
                {
                    _micaController = new MicaController { Kind = MicaKind.BaseAlt };
                    _micaController.AddSystemBackdropTarget(this.As<ICompositionSupportsSystemBackdrop>());
                    _micaController.SetSystemBackdropConfiguration(_configurationSource);
                }
                else
                {
                    SetupDesktopAcrylic(isLight);
                }
                break;

            case DockBackdrop.Acrylic:
            default:
                SetupDesktopAcrylic(isLight);
                break;
        }

        _appliedBackdrop = backdrop;
        _appliedIsLight = isLight;
    }

    private void SetupDesktopAcrylic(bool isLight)
    {
        if (_configurationSource is not null && DesktopAcrylicController.IsSupported())
        {
            var tint = isLight ? LightAcrylicColor : DarkAcrylicColor;
            _acrylicController = new DesktopAcrylicController
            {
                Kind = DesktopAcrylicKind.Thin,
                TintColor = tint,
                FallbackColor = tint,
                TintOpacity = isLight ? 0.78f : 0.80f,
                LuminosityOpacity = isLight ? 0.84f : 0.90f,
            };
            _acrylicController.AddSystemBackdropTarget(this.As<ICompositionSupportsSystemBackdrop>());
            _acrylicController.SetSystemBackdropConfiguration(_configurationSource);
        }
        else
        {
            SystemBackdrop = new TransparentTintBackdrop();
        }
    }

    private void CleanupBackdropControllers()
    {
        if (_micaController is not null)
        {
            _micaController.RemoveAllSystemBackdropTargets();
            _micaController.Dispose();
            _micaController = null;
        }

        if (_acrylicController is not null)
        {
            _acrylicController.RemoveAllSystemBackdropTargets();
            _acrylicController.Dispose();
            _acrylicController = null;
        }
    }

    #endregion

    #region Tray Icon & Sensor Polling

    private void SetupTrayIcon()
    {
        var nid = new NativeMethods.NOTIFYICONDATA
        {
            cbSize = (uint)Marshal.SizeOf<NativeMethods.NOTIFYICONDATA>(),
            hWnd = _hwnd,
            uID = 1,
            uFlags = NativeMethods.NIF_MESSAGE | NativeMethods.NIF_ICON | NativeMethods.NIF_TIP,
            uCallbackMessage = NativeMethods.WM_TRAYICON,
            hIcon = NativeMethods.LoadIcon(IntPtr.Zero, NativeMethods.IDI_APPLICATION),
            szTip = "Thermo Hardware Monitor",
        };
        _trayCreated = NativeMethods.Shell_NotifyIcon(NativeMethods.NIM_ADD, ref nid);
    }

    private void RemoveTrayIcon()
    {
        if (!_trayCreated)
        {
            return;
        }

        var nid = new NativeMethods.NOTIFYICONDATA
        {
            cbSize = (uint)Marshal.SizeOf<NativeMethods.NOTIFYICONDATA>(),
            hWnd = _hwnd,
            uID = 1,
        };
        NativeMethods.Shell_NotifyIcon(NativeMethods.NIM_DELETE, ref nid);
        _trayCreated = false;
    }

    private void ShowTrayMenu()
    {
        var menu = NativeMethods.CreatePopupMenu();
        if (menu == IntPtr.Zero)
        {
            return;
        }

        try
        {
            var s = SettingsService.Instance.Current;
            NativeMethods.AppendMenu(menu, NativeMethods.MF_STRING | (s.Side == DockSide.Top ? NativeMethods.MF_CHECKED : 0), new UIntPtr(101), "Position: Top");
            NativeMethods.AppendMenu(menu, NativeMethods.MF_STRING | (s.Side == DockSide.Bottom ? NativeMethods.MF_CHECKED : 0), new UIntPtr(102), "Position: Bottom");
            NativeMethods.AppendMenu(menu, NativeMethods.MF_STRING | (s.Side == DockSide.Left ? NativeMethods.MF_CHECKED : 0), new UIntPtr(103), "Position: Left");
            NativeMethods.AppendMenu(menu, NativeMethods.MF_STRING | (s.Side == DockSide.Right ? NativeMethods.MF_CHECKED : 0), new UIntPtr(104), "Position: Right");
            NativeMethods.AppendMenu(menu, NativeMethods.MF_SEPARATOR, UIntPtr.Zero, string.Empty);
            NativeMethods.AppendMenu(menu, NativeMethods.MF_STRING | (s.DockSize == DockSize.Compact ? NativeMethods.MF_CHECKED : 0), new UIntPtr(105), "Compact Mode");
            NativeMethods.AppendMenu(menu, NativeMethods.MF_STRING | (s.AlwaysOnTop ? NativeMethods.MF_CHECKED : 0), new UIntPtr(106), "Always stay on top");
            NativeMethods.AppendMenu(menu, NativeMethods.MF_STRING | (s.AutoHide ? NativeMethods.MF_CHECKED : 0), new UIntPtr(107), "Auto-hide dock");
            NativeMethods.AppendMenu(menu, NativeMethods.MF_SEPARATOR, UIntPtr.Zero, string.Empty);
            NativeMethods.AppendMenu(menu, NativeMethods.MF_STRING, new UIntPtr(108), "Install CPU Sensor Helper");
            NativeMethods.AppendMenu(menu, NativeMethods.MF_STRING, new UIntPtr(199), "Quit Thermo");

            NativeMethods.GetCursorPos(out var pt);
            NativeMethods.SetForegroundWindow(_hwnd);
            uint cmd = NativeMethods.TrackPopupMenuEx(menu, NativeMethods.TPM_RETURNCMD | NativeMethods.TPM_RIGHTBUTTON, pt.X, pt.Y, _hwnd, IntPtr.Zero);

            switch (cmd)
            {
                case 101: SettingsService.Instance.Update(x => x.Side = DockSide.Top); break;
                case 102: SettingsService.Instance.Update(x => x.Side = DockSide.Bottom); break;
                case 103: SettingsService.Instance.Update(x => x.Side = DockSide.Left); break;
                case 104: SettingsService.Instance.Update(x => x.Side = DockSide.Right); break;
                case 105: SettingsService.Instance.Update(x => x.DockSize = x.DockSize == DockSize.Compact ? DockSize.Default : DockSize.Compact); break;
                case 106: SettingsService.Instance.Update(x => x.AlwaysOnTop = !x.AlwaysOnTop); break;
                case 107: SettingsService.Instance.Update(x => x.AutoHide = !x.AutoHide); break;
                case 108: HardwareMonitorService.InstallElevationTask(); break;
                case 199: Close(); break;
            }
        }
        finally
        {
            NativeMethods.DestroyMenu(menu);
        }
    }

    private void StartSensorPolling()
    {
        _sensorTimer = DispatcherQueue.CreateTimer();
        _sensorTimer.Interval = SensorPollInterval;
        _sensorTimer.IsRepeating = true;
        _sensorTimer.Tick += async (_, _) => await RefreshSensorsAsync();
        _sensorTimer.Start();
        _ = RefreshSensorsAsync();
    }

    private async System.Threading.Tasks.Task RefreshSensorsAsync()
    {
        if (_refreshingSensors || _isDisposed)
        {
            return;
        }

        _refreshingSensors = true;
        try
        {
            var reading = await HardwareMonitorService.Instance.RefreshAsync();
            if (!_isDisposed)
            {
                DockBar.UpdateReading(reading);
            }
        }
        finally
        {
            _refreshingSensors = false;
        }
    }

    #endregion

    #region WndProc & Cleanup

    private unsafe IntPtr CustomWndProc(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam)
    {
        if (msg == NativeMethods.WM_GETMINMAXINFO)
        {
            var result = NativeMethods.CallWindowProc(_originalWndProc, hwnd, msg, wParam, lParam);
            var minMax = (NativeMethods.MINMAXINFO*)lParam;
            minMax->ptMinTrackSize.X = 1;
            minMax->ptMinTrackSize.Y = 1;
            return result;
        }

        if (msg == NativeMethods.WM_WINDOWPOSCHANGING)
        {
            var pos = (NativeMethods.WINDOWPOS*)lParam;
            if ((pos->flags & NativeMethods.SWP_HIDEWINDOW) != 0 && !(_appBarMode == DockAppBarMode.AutoHide && !_isDockRevealed))
            {
                pos->flags &= ~NativeMethods.SWP_HIDEWINDOW;
                pos->flags |= NativeMethods.SWP_SHOWWINDOW;
            }
        }
        else if (msg == NativeMethods.WM_MOUSEMOVE && _appBarMode == DockAppBarMode.AutoHide)
        {
            EnsureMouseLeaveTracking();
            StopCollapseTimer();
        }
        else if (msg == NativeMethods.WM_MOUSELEAVE)
        {
            _trackingMouseLeave = false;
            if (_appBarMode == DockAppBarMode.AutoHide)
            {
                ScheduleCollapseAutoHideDock();
            }
        }
        else if (msg == NativeMethods.WM_APPBAR_CALLBACK)
        {
            int code = (int)wParam;
            if (code == NativeMethods.ABN_POSCHANGED)
            {
                UpdateWindowPosition();
            }
            else if (code == NativeMethods.ABN_FULLSCREENAPP)
            {
                DispatcherQueue.TryEnqueue(() =>
                {
                    if (!_isDisposed)
                    {
                        EvaluateFullscreenState();
                    }
                });
            }
        }
        else if (msg == NativeMethods.WM_TRAYICON)
        {
            int mouseMsg = (int)lParam & 0xFFFF;
            if (mouseMsg is NativeMethods.WM_RBUTTONUP or NativeMethods.WM_CONTEXTMENU)
            {
                ShowTrayMenu();
            }
            else if (mouseMsg == NativeMethods.WM_LBUTTONUP && _appBarMode == DockAppBarMode.AutoHide)
            {
                RevealAutoHideDock(immediate: false);
                ScheduleCollapseAutoHideDock();
            }
        }
        else if (msg == _wmTaskbarRestart && _wmTaskbarRestart != 0)
        {
            DispatcherQueue.TryEnqueue(() =>
            {
                if (!_isDisposed)
                {
                    DestroyAppBar();
                    CreateAppBar();
                    SetupTrayIcon();
                    EvaluateFullscreenState();
                }
            });
        }

        return NativeMethods.CallWindowProc(_originalWndProc, hwnd, msg, wParam, lParam);
    }

    private void DockWindow_Closed(object sender, WindowEventArgs args)
    {
        if (_isDisposed)
        {
            return;
        }

        _isDisposed = true;
        _uiSettings.ColorValuesChanged -= UiSettings_ColorValuesChanged;
        SettingsService.Instance.SettingsChanged -= OnSettingsChanged;
        _sensorTimer?.Stop();
        DestroyAppBar();
        RemoveTrayIcon();
        CleanupBackdropControllers();
        _configurationSource = null;

        if (_foregroundHook != IntPtr.Zero)
        {
            NativeMethods.UnhookWinEvent(_foregroundHook);
            _foregroundHook = IntPtr.Zero;
        }

        if (_originalWndProc != IntPtr.Zero)
        {
            NativeMethods.SetWindowLongPtr(_hwnd, NativeMethods.GWLP_WNDPROC, _originalWndProc);
            _originalWndProc = IntPtr.Zero;
        }

        HardwareMonitorService.Instance.Dispose();
    }

    #endregion
}
