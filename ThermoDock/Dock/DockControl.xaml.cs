using System;
using System.Collections.Generic;
using System.Linq;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using ThermoDock.Models;
using ThermoDock.Services;
using Windows.ApplicationModel.DataTransfer;

namespace ThermoDock.Dock;

public sealed record AddMetricChoice(MetricKind Kind, string Glyph, string Name, string Status);

public sealed partial class DockControl : UserControl
{
    public event Action? QuitRequested;

    private readonly Dictionary<MetricKind, DockItemControl> _controls = new();
    private MetricKind? _contextMetric;
    private MetricKind? _draggedMetric;
    private DockSection _addTargetSection = DockSection.Center;
    private bool _isEditMode;

    public DockControl()
    {
        InitializeComponent();
        InitializeMetricControls();
        ApplySettings(SettingsService.Instance.Current);
    }

    private void InitializeMetricControls()
    {
        RegisterMetricControl(MetricKind.CpuCore, "\uE9D9", "CPU Core: --", "CPU Package / Die temperature");
        RegisterMetricControl(MetricKind.CpuAvg, "\uE9D9", "CPU Avg: --", "CPU Core average temperature");
        RegisterMetricControl(MetricKind.GpuCore, "\uE950", "GPU Core: --", "GPU Core temperature");
        RegisterMetricControl(MetricKind.CpuUsage, "\uE9D2", "CPU: --", "Processor utilization");
        RegisterMetricControl(MetricKind.GpuUsage, "\uE9D2", "GPU: --", "Graphics core utilization");
        RegisterMetricControl(MetricKind.Memory, "\uE964", "RAM: --", "Physical memory in use");
    }

    private void RegisterMetricControl(MetricKind kind, string glyph, string initialTitle, string tooltip)
    {
        var ctrl = new DockItemControl
        {
            Glyph = glyph,
            Title = initialTitle,
            ToolTipText = tooltip,
            Tag = kind,
            CanDrag = false,
            AllowDrop = false,
        };
        ctrl.Tapped += DockItem_Tapped;
        ctrl.ContextRequested += DockItem_ContextRequested;
        ctrl.DragStarting += DockItem_DragStarting;
        ctrl.DragOver += DockItem_DragOver;
        ctrl.Drop += DockItem_Drop;
        _controls[kind] = ctrl;
    }

    public void ApplySettings(DockSettings settings)
    {
        var isVertical = settings.Side is DockSide.Left or DockSide.Right;
        var isCompact = settings.DockSize == DockSize.Compact && !isVertical;

        Configure3SectionGrid(isVertical);

        if (isCompact)
        {
            ContentGrid.Margin = new Thickness(0);
            RootGrid.BorderThickness = new Thickness(0);
        }
        else
        {
            ContentGrid.Margin = settings.Side switch
            {
                DockSide.Top => new Thickness(6, 0, 6, 2),
                DockSide.Bottom => new Thickness(6, 2, 6, 0),
                DockSide.Left => new Thickness(0, 4, 2, 4),
                DockSide.Right => new Thickness(2, 4, 0, 4),
                _ => new Thickness(6, 0, 6, 2),
            };

            RootGrid.BorderThickness = settings.Side switch
            {
                DockSide.Top => new Thickness(0, 0, 0, 1),
                DockSide.Bottom => new Thickness(0, 1, 0, 0),
                DockSide.Left => new Thickness(0, 0, 1, 0),
                DockSide.Right => new Thickness(1, 0, 0, 0),
                _ => new Thickness(0, 0, 0, 1),
            };
        }

        StartPanel.Children.Clear();
        CenterPanel.Children.Clear();
        EndPanel.Children.Clear();
        FreeCanvas.Children.Clear();

        foreach (var placement in settings.Metrics.OrderBy(m => m.Section).ThenBy(m => m.Order))
        {
            if (!_controls.TryGetValue(placement.Kind, out var ctrl))
            {
                continue;
            }

            ctrl.DockSide = settings.Side;
            ctrl.IsCompact = isCompact;
            ctrl.ShowSubtitle = settings.ShowSubtitles;
            ctrl.Visibility = placement.Visible ? Visibility.Visible : Visibility.Collapsed;

            if (!placement.Visible)
            {
                continue;
            }

            if (placement.Section == DockSection.Free)
            {
                FreeCanvas.Children.Add(ctrl);
                continue;
            }

            ctrl.Width = double.NaN;
            ctrl.Height = double.NaN;

            var targetPanel = placement.Section switch
            {
                DockSection.Start => StartPanel,
                DockSection.End => EndPanel,
                _ => CenterPanel,
            };
            targetPanel.Children.Add(ctrl);
        }

        UpdateEditModeVisuals();
        LayoutFreeControls();

        var hasCenter = CenterPanel.Children.Count > 0 || _isEditMode;
        CenterZone.Visibility = hasCenter ? Visibility.Visible : Visibility.Collapsed;
        if (!hasCenter)
        {
            CenterColumn.Width = new GridLength(0);
            CenterRow.Height = new GridLength(0);
        }

        SyncContextMenuState(settings);
    }

    private void UpdateEditModeVisuals()
    {
        var addVis = _isEditMode ? Visibility.Visible : Visibility.Collapsed;
        StartAddButton.Visibility = addVis;
        CenterAddButton.Visibility = addVis;
        EndAddButton.Visibility = addVis;

        var zoneBg = _isEditMode
            ? (Brush)Application.Current.Resources["CardBackgroundFillColorDefaultBrush"]
            : new SolidColorBrush(Microsoft.UI.Colors.Transparent);
        var zoneBorder = _isEditMode
            ? (Brush)Application.Current.Resources["CardStrokeColorDefaultBrush"]
            : new SolidColorBrush(Microsoft.UI.Colors.Transparent);
        var thickness = _isEditMode ? new Thickness(1) : new Thickness(0);

        foreach (var ctrl in _controls.Values)
        {
            ctrl.CanDrag = _isEditMode;
            ctrl.AllowDrop = _isEditMode;
        }

        foreach (var zone in new[] { StartZone, CenterZone, EndZone })
        {
            zone.AllowDrop = _isEditMode;
            zone.Background = zoneBg;
            zone.BorderBrush = zoneBorder;
            zone.BorderThickness = thickness;
        }

        CenterZone.MinWidth = _isEditMode ? 48 : 0;
        EditDockMenuItem.Text = _isEditMode ? "Done Editing" : "Edit";
    }

    private void Configure3SectionGrid(bool isVertical)
    {
        if (isVertical)
        {
            StartColumn.Width = new GridLength(1, GridUnitType.Star);
            CenterColumn.Width = new GridLength(1, GridUnitType.Star);
            EndColumn.Width = new GridLength(1, GridUnitType.Star);

            StartRow.Height = new GridLength(1, GridUnitType.Star);
            CenterRow.Height = GridLength.Auto;
            EndRow.Height = new GridLength(1, GridUnitType.Star);

            SetZonePlacement(StartZone, row: 0, rowSpan: 1, col: 0, colSpan: 3);
            SetZonePlacement(CenterZone, row: 1, rowSpan: 1, col: 0, colSpan: 3);
            SetZonePlacement(EndZone, row: 2, rowSpan: 1, col: 0, colSpan: 3);

            ConfigureSectionOrientations(Orientation.Vertical);
        }
        else
        {
            StartColumn.Width = new GridLength(1, GridUnitType.Star);
            CenterColumn.Width = GridLength.Auto;
            EndColumn.Width = new GridLength(1, GridUnitType.Star);

            StartRow.Height = new GridLength(1, GridUnitType.Star);
            CenterRow.Height = GridLength.Auto;
            EndRow.Height = new GridLength(1, GridUnitType.Star);

            SetZonePlacement(StartZone, row: 0, rowSpan: 3, col: 0, colSpan: 1);
            SetZonePlacement(CenterZone, row: 0, rowSpan: 3, col: 1, colSpan: 1);
            SetZonePlacement(EndZone, row: 0, rowSpan: 3, col: 2, colSpan: 1);

            ConfigureSectionOrientations(Orientation.Horizontal);
        }
    }

    private void ConfigureSectionOrientations(Orientation orientation)
    {
        bool vertical = orientation == Orientation.Vertical;

        StartOuterPanel.Orientation = orientation;
        StartOuterPanel.HorizontalAlignment = vertical ? HorizontalAlignment.Stretch : HorizontalAlignment.Left;
        StartOuterPanel.VerticalAlignment = vertical ? VerticalAlignment.Top : VerticalAlignment.Stretch;
        StartPanel.Orientation = orientation;

        CenterOuterPanel.Orientation = orientation;
        CenterOuterPanel.HorizontalAlignment = vertical ? HorizontalAlignment.Stretch : HorizontalAlignment.Center;
        CenterOuterPanel.VerticalAlignment = vertical ? VerticalAlignment.Center : VerticalAlignment.Stretch;
        CenterPanel.Orientation = orientation;

        EndOuterPanel.Orientation = orientation;
        EndOuterPanel.HorizontalAlignment = vertical ? HorizontalAlignment.Stretch : HorizontalAlignment.Right;
        EndOuterPanel.VerticalAlignment = vertical ? VerticalAlignment.Bottom : VerticalAlignment.Stretch;
        EndPanel.Orientation = orientation;
    }

    private static void SetZonePlacement(FrameworkElement zone, int row, int rowSpan, int col, int colSpan)
    {
        Grid.SetRow(zone, row);
        Grid.SetRowSpan(zone, rowSpan);
        Grid.SetColumn(zone, col);
        Grid.SetColumnSpan(zone, colSpan);
    }

    public void UpdateReading(HardwareReading reading)
    {
        _controls[MetricKind.CpuCore].Title = $"CPU Core: {reading.FormatCpuPackage()}";
        _controls[MetricKind.CpuCore].Subtitle = reading.FormatCpuCoreSubtitle();

        _controls[MetricKind.CpuAvg].Title = $"CPU Avg: {reading.FormatCpuAverage()}";
        _controls[MetricKind.CpuAvg].Subtitle = "Core avg";

        _controls[MetricKind.GpuCore].Title = $"GPU Core: {reading.FormatGpuCore()}";
        _controls[MetricKind.GpuCore].Subtitle = reading.FormatGpuCoreSubtitle();

        _controls[MetricKind.CpuUsage].Title = $"CPU: {reading.FormatCpuUsage()}";
        _controls[MetricKind.CpuUsage].Subtitle = reading.FormatCpuClock();

        _controls[MetricKind.GpuUsage].Title = $"GPU: {reading.FormatGpuUsage()}";
        _controls[MetricKind.GpuUsage].Subtitle = reading.FormatGpuClock();

        _controls[MetricKind.Memory].Title = $"RAM: {reading.FormatMemoryDock()}";
        _controls[MetricKind.Memory].Subtitle = reading.FormatMemoryUsage();

        FlyoutCpuCore.Text = reading.FormatCpuPackage();
        FlyoutCpuAvg.Text = reading.FormatCpuAverage();
        FlyoutGpuCore.Text = reading.FormatGpuCore();
        FlyoutCpuClock.Text = reading.FormatCpuClock();
        FlyoutGpuClock.Text = reading.FormatGpuClock();
        FlyoutCpuFan.Text = reading.FormatCpuFan();
        FlyoutGpuFan.Text = reading.FormatGpuFan();
        FlyoutCpuUsage.Text = reading.FormatCpuUsage();
        FlyoutGpuUsage.Text = reading.FormatGpuUsage();
        FlyoutMemory.Text = reading.FormatMemoryDetailed();

        EnableHelperButton.Visibility = reading.IsCpuHelperConnected ? Visibility.Collapsed : Visibility.Visible;
        InstallHelperMenuItem.Visibility = reading.IsCpuHelperConnected ? Visibility.Collapsed : Visibility.Visible;

        if (FreeCanvas.Children.Count > 0)
        {
            LayoutFreeControls();
        }
    }

    private void SyncContextMenuState(DockSettings settings)
    {
        SideTopItem.IsChecked = settings.Side == DockSide.Top;
        SideBottomItem.IsChecked = settings.Side == DockSide.Bottom;
        SideLeftItem.IsChecked = settings.Side == DockSide.Left;
        SideRightItem.IsChecked = settings.Side == DockSide.Right;

        SizeDefaultItem.IsChecked = settings.DockSize == DockSize.Default;
        SizeCompactItem.IsChecked = settings.DockSize == DockSize.Compact;

        BackdropAcrylicItem.IsChecked = settings.Backdrop == DockBackdrop.Acrylic;
        BackdropMicaItem.IsChecked = settings.Backdrop == DockBackdrop.Mica;
        BackdropMicaAltItem.IsChecked = settings.Backdrop == DockBackdrop.MicaAlt;
        BackdropTransparentItem.IsChecked = settings.Backdrop == DockBackdrop.Transparent;

        MetricCpuCoreCheck.IsChecked = IsMetricVisible(settings, MetricKind.CpuCore);
        MetricCpuAvgCheck.IsChecked = IsMetricVisible(settings, MetricKind.CpuAvg);
        MetricGpuCoreCheck.IsChecked = IsMetricVisible(settings, MetricKind.GpuCore);
        MetricCpuUsageCheck.IsChecked = IsMetricVisible(settings, MetricKind.CpuUsage);
        MetricGpuUsageCheck.IsChecked = IsMetricVisible(settings, MetricKind.GpuUsage);
        MetricMemoryCheck.IsChecked = IsMetricVisible(settings, MetricKind.Memory);

        ShowSubtitlesItem.IsChecked = settings.ShowSubtitles;
        AlwaysOnTopItem.IsChecked = settings.AlwaysOnTop;
        AutoHideItem.IsChecked = settings.AutoHide;

        var vertical = settings.Side is DockSide.Left or DockSide.Right;
        MoveToStartItem.Text = vertical ? "Place at Top (Start)" : "Place on Left (Start)";
        MoveToCenterItem.Text = "Place in Center";
        MoveToEndItem.Text = vertical ? "Place at Bottom (End)" : "Place on Right (End)";
        MoveEarlierItem.Text = vertical ? "Move Up" : "Move Left";
        MoveLaterItem.Text = vertical ? "Move Down" : "Move Right";

        if (_contextMetric is { } kind)
        {
            var placement = settings.Metrics.FirstOrDefault(m => m.Kind == kind);
            BlockPlacementSubMenu.Visibility = Visibility.Visible;
            BlockPlacementSeparator.Visibility = Visibility.Visible;
            BlockPlacementSubMenu.Text = $"Block: {GetMetricDisplayName(kind)}";

            var section = placement?.Section ?? DockSection.Center;
            MoveToStartItem.IsChecked = section == DockSection.Start;
            MoveToCenterItem.IsChecked = section == DockSection.Center;
            MoveToEndItem.IsChecked = section == DockSection.End;
        }
        else
        {
            BlockPlacementSubMenu.Visibility = Visibility.Collapsed;
            BlockPlacementSeparator.Visibility = Visibility.Collapsed;
        }
    }

    private static bool IsMetricVisible(DockSettings settings, MetricKind kind) =>
        settings.Metrics.FirstOrDefault(m => m.Kind == kind)?.Visible ?? true;

    private static string GetMetricDisplayName(MetricKind kind) => kind switch
    {
        MetricKind.CpuCore => "CPU Core",
        MetricKind.CpuAvg => "CPU Avg",
        MetricKind.GpuCore => "GPU Core",
        MetricKind.CpuUsage => "CPU Usage",
        MetricKind.GpuUsage => "GPU Usage",
        MetricKind.Memory => "Memory (RAM)",
        _ => kind.ToString(),
    };

    private static string GetMetricGlyph(MetricKind kind) => kind switch
    {
        MetricKind.CpuCore => "\uE9D9",
        MetricKind.CpuAvg => "\uE9D9",
        MetricKind.GpuCore => "\uE950",
        MetricKind.CpuUsage => "\uE9D2",
        MetricKind.GpuUsage => "\uE9D2",
        MetricKind.Memory => "\uE964",
        _ => "\uE9CA",
    };

    private void DockItem_Tapped(object sender, TappedRoutedEventArgs e)
    {
        if (sender is FrameworkElement target)
        {
            DetailsFlyout.ShowAt(target);
        }
    }

    private void DockItem_ContextRequested(UIElement sender, ContextRequestedEventArgs args)
    {
        if (sender is DockItemControl { Tag: MetricKind kind } item)
        {
            _contextMetric = kind;
            SyncContextMenuState(SettingsService.Instance.Current);
            if (args.TryGetPosition(item, out var pos))
            {
                DockContextMenu.ShowAt(item, pos);
            }
            else
            {
                DockContextMenu.ShowAt(item);
            }

            args.Handled = true;
        }
    }

    private void RootGrid_ContextRequested(UIElement sender, ContextRequestedEventArgs args)
    {
        _contextMetric = null;
        SyncContextMenuState(SettingsService.Instance.Current);
        if (args.TryGetPosition(RootGrid, out var pos))
        {
            DockContextMenu.ShowAt(RootGrid, pos);
        }
        else
        {
            DockContextMenu.ShowAt(RootGrid);
        }

        args.Handled = true;
    }

    #region Edit Mode & Add (+) Buttons

    private void EditDockMenuItem_Click(object sender, RoutedEventArgs e)
    {
        _isEditMode = !_isEditMode;
        ApplySettings(SettingsService.Instance.Current);
    }

    private void EditFromFlyoutButton_Click(object sender, RoutedEventArgs e)
    {
        DetailsFlyout.Hide();
        _isEditMode = true;
        ApplySettings(SettingsService.Instance.Current);
    }

    private void AddSectionButton_Click(object sender, RoutedEventArgs e)
    {
        if (sender is not FrameworkElement { Tag: string tag } btn || !Enum.TryParse<DockSection>(tag, out var section))
        {
            return;
        }

        _addTargetSection = section;
        AddMetricHeaderText.Text = section switch
        {
            DockSection.Start => "Add / move block to Left (Start)",
            DockSection.End => "Add / move block to Right (End)",
            _ => "Add / move block to Center",
        };

        var settings = SettingsService.Instance.Current;
        AddMetricListView.ItemsSource = Enum.GetValues<MetricKind>().Select(kind =>
        {
            var m = settings.Metrics.FirstOrDefault(x => x.Kind == kind);
            string status = m is null || !m.Visible
                ? "Hidden"
                : m.Section == section ? "Here" : m.Section.ToString();
            return new AddMetricChoice(kind, GetMetricGlyph(kind), GetMetricDisplayName(kind), status);
        }).ToList();

        AddMetricFlyout.ShowAt(btn);
    }

    private void AddMetricListView_ItemClick(object sender, ItemClickEventArgs e)
    {
        if (e.ClickedItem is not AddMetricChoice choice)
        {
            return;
        }

        AddMetricFlyout.Hide();
        MoveMetricToSection(choice.Kind, _addTargetSection, ensureVisible: true);
    }

    #endregion

    #region Drag and Drop Reordering

    private void DockItem_DragStarting(UIElement sender, DragStartingEventArgs args)
    {
        if (!_isEditMode)
        {
            args.Cancel = true;
            return;
        }

        if (sender is DockItemControl { Tag: MetricKind kind })
        {
            _draggedMetric = kind;
            args.Data.RequestedOperation = DataPackageOperation.Move;
            args.Data.SetText(kind.ToString());
        }
    }

    private void DockItem_DragOver(object sender, DragEventArgs e)
    {
        if (_isEditMode && _draggedMetric is not null)
        {
            e.AcceptedOperation = DataPackageOperation.Move;
            e.Handled = true;
        }
    }

    private void DockItem_Drop(object sender, DragEventArgs e)
    {
        if (!_isEditMode || _draggedMetric is not { } sourceKind || sender is not DockItemControl { Tag: MetricKind targetKind } targetCtrl || sourceKind == targetKind)
        {
            return;
        }

        _draggedMetric = null;
        e.Handled = true;

        SettingsService.Instance.Update(s =>
        {
            var src = s.Metrics.FirstOrDefault(m => m.Kind == sourceKind);
            var dst = s.Metrics.FirstOrDefault(m => m.Kind == targetKind);
            if (src is null || dst is null)
            {
                return;
            }

            if (dst.Section == DockSection.Free)
            {
                var pt = e.GetPosition(targetCtrl);
                bool after = pt.X > targetCtrl.ActualWidth / 2.0;
                src.Section = DockSection.Free;
                src.FreePositionRatio = Math.Clamp(dst.FreePositionRatio + (after ? 0.02 : -0.02), 0.0, 1.0);
                src.Order = after ? dst.Order + 1 : Math.Max(0, dst.Order - 1);
                return;
            }

            var targetSection = dst.Section;
            src.Section = targetSection;

            var list = s.Metrics.Where(m => m.Section == targetSection && m.Kind != sourceKind).OrderBy(m => m.Order).ToList();
            int idx = list.FindIndex(m => m.Kind == targetKind);
            list.Insert(Math.Max(0, idx), src);
            for (int i = 0; i < list.Count; i++)
            {
                list[i].Order = i;
            }
        });
    }

    private void SectionZone_DragOver(object sender, DragEventArgs e)
    {
        if (_isEditMode && _draggedMetric is not null)
        {
            e.AcceptedOperation = DataPackageOperation.Move;
            e.Handled = true;
        }
    }

    private void FreeCanvas_SizeChanged(object sender, SizeChangedEventArgs e) => LayoutFreeControls();

    private void OuterPanel_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (FreeCanvas.Children.Count > 0)
        {
            LayoutFreeControls();
        }
    }

    private void LayoutFreeControls()
    {
        var settings = SettingsService.Instance.Current;
        bool isVertical = settings.Side is DockSide.Left or DockSide.Right;
        double canvasW = FreeCanvas.ActualWidth;
        double canvasH = FreeCanvas.ActualHeight;
        if (canvasW <= 0 || canvasH <= 0)
        {
            return;
        }

        double totalLen = isVertical ? canvasH : canvasW;
        const double gap = 2.0;

        // Collect free controls with their desired pixel start and size
        var freeItems = new List<(DockItemControl Ctrl, double DesiredPos, double Size, int Order)>();
        foreach (var child in FreeCanvas.Children)
        {
            if (child is not DockItemControl { Tag: MetricKind kind } ctrl)
            {
                continue;
            }

            var placement = settings.Metrics.FirstOrDefault(m => m.Kind == kind);
            double ratio = Math.Clamp(placement?.FreePositionRatio ?? 0.5, 0.0, 1.0);
            ctrl.Measure(new Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity));
            double size = isVertical ? ctrl.DesiredSize.Height : ctrl.DesiredSize.Width;
            double desired = ratio * Math.Max(0, totalLen - size);
            freeItems.Add((ctrl, desired, size, placement?.Order ?? 0));
        }

        if (freeItems.Count == 0)
        {
            return;
        }

        // Reserve space occupied by docked Start/End panels (and '+' buttons only when not free-placing to the edge)
        double minBound = 0;
        double maxBound = totalLen;
        if (StartPanel.Children.Count > 0)
        {
            double startOcc = isVertical ? StartOuterPanel.ActualHeight : StartOuterPanel.ActualWidth;
            minBound = Math.Max(minBound, startOcc + gap + 4);
        }
        if (EndPanel.Children.Count > 0)
        {
            double endOcc = isVertical ? EndOuterPanel.ActualHeight : EndOuterPanel.ActualWidth;
            maxBound = Math.Min(maxBound, totalLen - endOcc - gap - 4);
        }

        // Sort by desired position, then split around CenterOuterPanel if it occupies space
        freeItems.Sort((a, b) =>
        {
            int cmp = a.DesiredPos.CompareTo(b.DesiredPos);
            return cmp != 0 ? cmp : a.Order.CompareTo(b.Order);
        });

        var positions = new double[freeItems.Count];
        bool hasCenterObstacle = CenterPanel.Children.Count > 0 || _isEditMode;
        if (!hasCenterObstacle)
        {
            ResolveRange(freeItems, 0, freeItems.Count, minBound, maxBound, gap, positions);
        }
        else
        {
            double centerSize = isVertical ? CenterOuterPanel.ActualHeight : CenterOuterPanel.ActualWidth;
            if (centerSize <= 0 && _isEditMode)
            {
                centerSize = 32;
            }

            double centerStart = Math.Max(minBound, (totalLen - centerSize) / 2.0 - gap - 4);
            double centerEnd = Math.Min(maxBound, (totalLen + centerSize) / 2.0 + gap + 4);

            int split = 0;
            while (split < freeItems.Count && (freeItems[split].DesiredPos + freeItems[split].Size / 2.0) < (totalLen / 2.0))
            {
                split++;
            }

            if (split > 0)
            {
                ResolveRange(freeItems, 0, split, minBound, centerStart, gap, positions);
            }
            if (split < freeItems.Count)
            {
                ResolveRange(freeItems, split, freeItems.Count, centerEnd, maxBound, gap, positions);
            }
        }

        for (int i = 0; i < freeItems.Count; i++)
        {
            var ctrl = freeItems[i].Ctrl;
            if (isVertical)
            {
                ctrl.Width = canvasW;
                ctrl.Height = double.NaN;
                Canvas.SetLeft(ctrl, 0);
                Canvas.SetTop(ctrl, positions[i]);
            }
            else
            {
                ctrl.Width = double.NaN;
                ctrl.Height = canvasH;
                Canvas.SetLeft(ctrl, positions[i]);
                Canvas.SetTop(ctrl, 0);
            }
        }
    }

    private static void ResolveRange(
        List<(DockItemControl Ctrl, double DesiredPos, double Size, int Order)> items,
        int startIdx,
        int endIdx,
        double minBound,
        double maxBound,
        double gap,
        double[] positions)
    {
        for (int i = startIdx; i < endIdx; i++)
        {
            double pos = Math.Clamp(items[i].DesiredPos, minBound, Math.Max(minBound, maxBound - items[i].Size));
            if (i > startIdx)
            {
                double prevEnd = positions[i - 1] + items[i - 1].Size + gap;
                if (pos < prevEnd)
                {
                    pos = prevEnd;
                }
            }
            positions[i] = pos;
        }

        for (int i = endIdx - 1; i >= startIdx; i--)
        {
            double limit = i == endIdx - 1
                ? Math.Max(minBound, maxBound - items[i].Size)
                : positions[i + 1] - items[i].Size - gap;

            if (positions[i] > limit)
            {
                positions[i] = Math.Max(minBound, limit);
            }
        }
    }

    private void AddButton_Drop(object sender, DragEventArgs e)
    {
        if (!_isEditMode || _draggedMetric is not { } sourceKind || sender is not FrameworkElement { Tag: string tag } || !Enum.TryParse<DockSection>(tag, out var targetSection))
        {
            return;
        }

        _draggedMetric = null;
        e.Handled = true;
        MoveMetricToSection(sourceKind, targetSection, ensureVisible: true);
    }

    private void SectionZone_Drop(object sender, DragEventArgs e)
    {
        if (_draggedMetric is not { } sourceKind)
        {
            return;
        }

        _draggedMetric = null;
        e.Handled = true;

        // In Edit Mode, dropping anywhere on the bar places the block freely at the exact drop ratio.
        // Outside Edit Mode (or if dropped onto a specific zone), snap to that section.
        if (_isEditMode && FreeCanvas.ActualWidth > 0 && FreeCanvas.ActualHeight > 0)
        {
            var pt = e.GetPosition(FreeCanvas);
            var settings = SettingsService.Instance.Current;
            bool isVertical = settings.Side is DockSide.Left or DockSide.Right;
            double ratio = isVertical
                ? Math.Clamp(pt.Y / FreeCanvas.ActualHeight, 0.0, 1.0)
                : Math.Clamp(pt.X / FreeCanvas.ActualWidth, 0.0, 1.0);

            SettingsService.Instance.Update(s =>
            {
                var item = s.Metrics.FirstOrDefault(m => m.Kind == sourceKind);
                if (item is not null)
                {
                    item.Section = DockSection.Free;
                    item.FreePositionRatio = ratio;
                    item.Visible = true;
                }
            });
            return;
        }

        if (sender is FrameworkElement { Tag: string tag } && Enum.TryParse<DockSection>(tag, out var targetSection))
        {
            MoveMetricToSection(sourceKind, targetSection, ensureVisible: false);
        }
    }

    #endregion

    private static void MoveMetricToSection(MetricKind kind, DockSection targetSection, bool ensureVisible)
    {
        SettingsService.Instance.Update(s =>
        {
            var item = s.Metrics.FirstOrDefault(m => m.Kind == kind);
            if (item is null)
            {
                return;
            }

            if (ensureVisible)
            {
                item.Visible = true;
            }

            item.Section = targetSection;
            var sectionItems = s.Metrics.Where(m => m.Section == targetSection && m.Kind != kind).OrderBy(m => m.Order).ToList();
            sectionItems.Add(item);
            for (int i = 0; i < sectionItems.Count; i++)
            {
                sectionItems[i].Order = i;
            }
        });
    }

    private void MoveBlockSection_Click(object sender, RoutedEventArgs e)
    {
        if (_contextMetric is { } kind && sender is FrameworkElement { Tag: string tag } && Enum.TryParse<DockSection>(tag, out var section))
        {
            MoveMetricToSection(kind, section, ensureVisible: false);
        }
    }

    private void MoveBlockOrder_Click(object sender, RoutedEventArgs e)
    {
        if (_contextMetric is not { } kind || sender is not FrameworkElement { Tag: string tag } || !int.TryParse(tag, out var delta))
        {
            return;
        }

        SettingsService.Instance.Update(s =>
        {
            var item = s.Metrics.FirstOrDefault(m => m.Kind == kind);
            if (item is null)
            {
                return;
            }

            var list = s.Metrics.Where(m => m.Section == item.Section && m.Visible).OrderBy(m => m.Order).ToList();
            int idx = list.IndexOf(item);
            int targetIdx = idx + delta;
            if (idx < 0 || targetIdx < 0 || targetIdx >= list.Count)
            {
                return;
            }

            list.RemoveAt(idx);
            list.Insert(targetIdx, item);
            for (int i = 0; i < list.Count; i++)
            {
                list[i].Order = i;
            }
        });
    }

    private void HideBlock_Click(object sender, RoutedEventArgs e)
    {
        if (_contextMetric is { } kind)
        {
            SettingsService.Instance.Update(s =>
            {
                var item = s.Metrics.FirstOrDefault(m => m.Kind == kind);
                if (item is not null)
                {
                    item.Visible = false;
                }
            });
        }
    }

    private void SettingsMenuButton_Click(object sender, RoutedEventArgs e)
    {
        DetailsFlyout.Hide();
        _contextMetric = null;
        SyncContextMenuState(SettingsService.Instance.Current);
        DockContextMenu.ShowAt(ContentGrid);
    }

    private void SideMenuItem_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: string tag } && Enum.TryParse<DockSide>(tag, out var side))
        {
            SettingsService.Instance.Update(s => s.Side = side);
        }
    }

    private void SizeMenuItem_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: string tag } && Enum.TryParse<DockSize>(tag, out var size))
        {
            SettingsService.Instance.Update(s => s.DockSize = size);
        }
    }

    private void BackdropMenuItem_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: string tag } && Enum.TryParse<DockBackdrop>(tag, out var backdrop))
        {
            SettingsService.Instance.Update(s => s.Backdrop = backdrop);
        }
    }

    private void OpenMetricsFlyout_Click(object sender, RoutedEventArgs e)
    {
        SyncContextMenuState(SettingsService.Instance.Current);
        var anchor = _contextMetric is { } k && _controls.TryGetValue(k, out var ctrl)
            ? (FrameworkElement)ctrl
            : ContentGrid;
        MetricsFlyout.ShowAt(anchor);
    }

    private void MetricCheckBox_Click(object sender, RoutedEventArgs e)
    {
        if (sender is not CheckBox { Tag: string tag } cb || !Enum.TryParse<MetricKind>(tag, out var kind))
        {
            return;
        }

        SettingsService.Instance.Update(s =>
        {
            var m = s.Metrics.FirstOrDefault(x => x.Kind == kind);
            if (m is not null)
            {
                m.Visible = cb.IsChecked == true;
            }
        });
    }

    private void ResetLayoutItem_Click(object sender, RoutedEventArgs e)
    {
        SettingsService.Instance.Update(s => s.Metrics = DockSettings.CreateDefaultMetrics());
    }

    private void ShowSubtitlesItem_Click(object sender, RoutedEventArgs e)
    {
        SettingsService.Instance.Update(s => s.ShowSubtitles = !s.ShowSubtitles);
    }

    private void AlwaysOnTopItem_Click(object sender, RoutedEventArgs e)
    {
        SettingsService.Instance.Update(s => s.AlwaysOnTop = !s.AlwaysOnTop);
    }

    private void AutoHideItem_Click(object sender, RoutedEventArgs e)
    {
        SettingsService.Instance.Update(s => s.AutoHide = !s.AutoHide);
    }

    private void EnableHelperButton_Click(object sender, RoutedEventArgs e)
    {
        HardwareMonitorService.InstallElevationTask();
    }

    private void QuitButton_Click(object sender, RoutedEventArgs e)
    {
        DetailsFlyout.Hide();
        QuitRequested?.Invoke();
    }
}
