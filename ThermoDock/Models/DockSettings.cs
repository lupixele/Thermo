using System.Collections.Generic;
using System.Text.Json.Serialization;

namespace ThermoDock.Models;

[JsonConverter(typeof(JsonStringEnumConverter))]
public enum DockSide
{
    Top,
    Bottom,
    Left,
    Right,
}

[JsonConverter(typeof(JsonStringEnumConverter))]
public enum DockSize
{
    Default,
    Compact,
}

[JsonConverter(typeof(JsonStringEnumConverter))]
public enum DockBackdrop
{
    Acrylic,
    Mica,
    MicaAlt,
    Transparent,
}

[JsonConverter(typeof(JsonStringEnumConverter))]
public enum DockSection
{
    Start,
    Center,
    End,
    Free,
}

[JsonConverter(typeof(JsonStringEnumConverter))]
public enum MetricKind
{
    CpuCore,
    CpuAvg,
    GpuCore,
    CpuUsage,
    GpuUsage,
    Memory,
}

public sealed class MetricPlacement
{
    public MetricKind Kind { get; set; }
    public DockSection Section { get; set; } = DockSection.Center;
    public int Order { get; set; }
    public double FreePositionRatio { get; set; } = 0.5;
    public bool Visible { get; set; } = true;
}

public sealed class DockSettings
{
    public DockSide Side { get; set; } = DockSide.Top;
    public DockSize DockSize { get; set; } = DockSize.Default;
    public DockBackdrop Backdrop { get; set; } = DockBackdrop.Acrylic;
    public bool AlwaysOnTop { get; set; } = true;
    public bool AutoHide { get; set; }
    public bool ShowSubtitles { get; set; } = true;

    public List<MetricPlacement> Metrics { get; set; } = CreateDefaultMetrics();

    public static List<MetricPlacement> CreateDefaultMetrics() =>
    [
        new() { Kind = MetricKind.CpuCore, Section = DockSection.Center, Order = 0, Visible = true },
        new() { Kind = MetricKind.CpuAvg, Section = DockSection.Center, Order = 1, Visible = true },
        new() { Kind = MetricKind.GpuCore, Section = DockSection.Center, Order = 2, Visible = true },
        new() { Kind = MetricKind.CpuUsage, Section = DockSection.Center, Order = 3, Visible = true },
        new() { Kind = MetricKind.GpuUsage, Section = DockSection.Center, Order = 4, Visible = true },
        new() { Kind = MetricKind.Memory, Section = DockSection.Center, Order = 5, Visible = true },
    ];
}
