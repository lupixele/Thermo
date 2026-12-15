using System;
using System.IO;
using System.Linq;
using System.Text.Json;
using ThermoDock.Models;

namespace ThermoDock.Services;

public sealed class SettingsService
{
    private static readonly string SettingsDir = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "Thermo");

    private static readonly string SettingsPath = Path.Combine(SettingsDir, "settings.json");

    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        WriteIndented = true,
    };

    public static SettingsService Instance { get; } = new();

    public DockSettings Current { get; private set; }

    public event Action<DockSettings>? SettingsChanged;

    private SettingsService()
    {
        Current = Load();
        EnsureAllMetricsPresent(Current);
    }

    public void Update(Action<DockSettings> mutator)
    {
        mutator(Current);
        EnsureAllMetricsPresent(Current);
        Save();
        SettingsChanged?.Invoke(Current);
    }

    private static void EnsureAllMetricsPresent(DockSettings settings)
    {
        settings.Metrics ??= DockSettings.CreateDefaultMetrics();
        foreach (MetricKind kind in Enum.GetValues<MetricKind>())
        {
            if (!settings.Metrics.Any(m => m.Kind == kind))
            {
                settings.Metrics.Add(new MetricPlacement
                {
                    Kind = kind,
                    Section = DockSection.Center,
                    Order = settings.Metrics.Count,
                    Visible = true,
                });
            }
        }
    }

    private static DockSettings Load()
    {
        try
        {
            if (File.Exists(SettingsPath))
            {
                var json = File.ReadAllText(SettingsPath);
                var loaded = JsonSerializer.Deserialize<DockSettings>(json, JsonOptions);
                if (loaded is not null)
                {
                    return loaded;
                }
            }
        }
        catch
        {
        }

        return new DockSettings();
    }

    private void Save()
    {
        try
        {
            Directory.CreateDirectory(SettingsDir);
            var json = JsonSerializer.Serialize(Current, JsonOptions);
            File.WriteAllText(SettingsPath, json);
        }
        catch
        {
        }
    }
}
