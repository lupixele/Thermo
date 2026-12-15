using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using ThermoDock.Models;

namespace ThermoDock.Dock;

public sealed partial class DockItemControl : Control
{
    private const double HorizontalChromeSeparation = 2;
    private const double VerticalChromeSeparation = 1;
    private const double DockEdgeGap = 2;

    public DockItemControl()
    {
        DefaultStyleKey = typeof(DockItemControl);
    }

    public static readonly DependencyProperty TitleProperty =
        DependencyProperty.Register(nameof(Title), typeof(string), typeof(DockItemControl), new PropertyMetadata(string.Empty));

    public string Title
    {
        get => (string)GetValue(TitleProperty);
        set => SetValue(TitleProperty, value);
    }

    public static readonly DependencyProperty SubtitleProperty =
        DependencyProperty.Register(nameof(Subtitle), typeof(string), typeof(DockItemControl), new PropertyMetadata(string.Empty, OnSubtitleChanged));

    public string Subtitle
    {
        get => (string)GetValue(SubtitleProperty);
        set => SetValue(SubtitleProperty, value);
    }

    public static readonly DependencyProperty ShowSubtitleProperty =
        DependencyProperty.Register(nameof(ShowSubtitle), typeof(bool), typeof(DockItemControl), new PropertyMetadata(true, OnSubtitleChanged));

    public bool ShowSubtitle
    {
        get => (bool)GetValue(ShowSubtitleProperty);
        set => SetValue(ShowSubtitleProperty, value);
    }

    public static readonly DependencyProperty GlyphProperty =
        DependencyProperty.Register(nameof(Glyph), typeof(string), typeof(DockItemControl), new PropertyMetadata("\uE9CA"));

    public string Glyph
    {
        get => (string)GetValue(GlyphProperty);
        set => SetValue(GlyphProperty, value);
    }

    public static readonly DependencyProperty ToolTipTextProperty =
        DependencyProperty.Register(nameof(ToolTipText), typeof(string), typeof(DockItemControl), new PropertyMetadata(null, OnToolTipTextChanged));

    public string? ToolTipText
    {
        get => (string?)GetValue(ToolTipTextProperty);
        set => SetValue(ToolTipTextProperty, value);
    }

    public static readonly DependencyProperty InnerMarginProperty =
        DependencyProperty.Register(nameof(InnerMargin), typeof(Thickness), typeof(DockItemControl), new PropertyMetadata(new Thickness(2, 2, 2, 0)));

    public Thickness InnerMargin
    {
        get => (Thickness)GetValue(InnerMarginProperty);
        set => SetValue(InnerMarginProperty, value);
    }

    public static readonly DependencyProperty IsCompactProperty =
        DependencyProperty.Register(nameof(IsCompact), typeof(bool), typeof(DockItemControl), new PropertyMetadata(false, OnLayoutPropertyChanged));

    public bool IsCompact
    {
        get => (bool)GetValue(IsCompactProperty);
        set => SetValue(IsCompactProperty, value);
    }

    public static readonly DependencyProperty DockSideProperty =
        DependencyProperty.Register(nameof(DockSide), typeof(DockSide), typeof(DockItemControl), new PropertyMetadata(DockSide.Top, OnLayoutPropertyChanged));

    public DockSide DockSide
    {
        get => (DockSide)GetValue(DockSideProperty);
        set => SetValue(DockSideProperty, value);
    }

    private ToolTip? _toolTip;

    private static void OnSubtitleChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is DockItemControl control)
        {
            control.UpdateSubtitleState();
        }
    }

    private static void OnToolTipTextChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is DockItemControl control)
        {
            control.UpdateToolTip();
        }
    }

    private static void OnLayoutPropertyChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is DockItemControl control)
        {
            control.UpdateLayoutState();
        }
    }

    protected override void OnApplyTemplate()
    {
        base.OnApplyTemplate();
        PointerEntered -= OnPointerEntered;
        PointerExited -= OnPointerExited;
        Loaded -= OnLoaded;

        PointerEntered += OnPointerEntered;
        PointerExited += OnPointerExited;
        Loaded += OnLoaded;

        UpdateLayoutState();
        UpdateSubtitleState();
        UpdateToolTip();
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        UpdateToolTip();
    }

    private void UpdateSubtitleState()
    {
        bool show = ShowSubtitle && !IsCompact && !string.IsNullOrEmpty(Subtitle);
        VisualStateManager.GoToState(this, show ? "SubtitleVisible" : "SubtitleHidden", true);
    }

    private void UpdateLayoutState()
    {
        VisualStateManager.GoToState(this, IsCompact ? "Compact" : "DefaultLayout", true);
        UpdateSubtitleState();

        var vertical = DockSide is DockSide.Left or DockSide.Right;
        var edgeGap = IsCompact ? 0 : DockEdgeGap;

        InnerMargin = vertical
            ? new Thickness(
                DockSide == DockSide.Left ? edgeGap : 0,
                VerticalChromeSeparation,
                DockSide == DockSide.Right ? edgeGap : 0,
                VerticalChromeSeparation)
            : new Thickness(
                HorizontalChromeSeparation,
                DockSide == DockSide.Top ? edgeGap : 0,
                HorizontalChromeSeparation,
                DockSide == DockSide.Bottom ? edgeGap : 0);
    }

    private void UpdateToolTip()
    {
        if (XamlRoot is null || string.IsNullOrEmpty(ToolTipText))
        {
            ToolTipService.SetToolTip(this, null);
            _toolTip = null;
            return;
        }

        _toolTip ??= new ToolTip();
        _toolTip.Content = ToolTipText;
        _toolTip.XamlRoot = XamlRoot;
        ToolTipService.SetToolTip(this, _toolTip);
    }

    private void OnPointerEntered(object sender, PointerRoutedEventArgs e)
    {
        VisualStateManager.GoToState(this, "PointerOver", true);
    }

    private void OnPointerExited(object sender, PointerRoutedEventArgs e)
    {
        VisualStateManager.GoToState(this, "Normal", true);
    }

    protected override void OnPointerPressed(PointerRoutedEventArgs e)
    {
        base.OnPointerPressed(e);
        VisualStateManager.GoToState(this, "Pressed", true);
    }

    protected override void OnPointerReleased(PointerRoutedEventArgs e)
    {
        base.OnPointerReleased(e);
        VisualStateManager.GoToState(this, "PointerOver", true);
    }

    protected override void OnPointerCanceled(PointerRoutedEventArgs e)
    {
        base.OnPointerCanceled(e);
        VisualStateManager.GoToState(this, "Normal", true);
    }
}
