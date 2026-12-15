using System;
using System.Globalization;
using System.IO;
using System.Text;
using LibreHardwareMonitor.Hardware;

namespace ThermoHelper;

/// <summary>
/// Writes every visible sensor (including sub-hardware) to a text file.
/// Used by "ThermoHelper.exe --dump-sensors" when diagnosing sensor name/layout issues.
/// </summary>
internal static class SensorDump
{
    public static void Write(string path)
    {
        var sb = new StringBuilder();
        var computer = new Computer
        {
            IsCpuEnabled = true,
            IsGpuEnabled = true
        };

        try
        {
            computer.Open();
            foreach (var hw in computer.Hardware)
            {
                DumpHardware(hw, sb, 0);
            }
        }
        catch (Exception ex)
        {
            sb.AppendLine("ERROR: " + ex);
        }
        finally
        {
            computer.Close();
        }

        File.WriteAllText(path, sb.ToString());
    }

    private static void DumpHardware(IHardware hw, StringBuilder sb, int depth)
    {
        hw.Update();
        sb.AppendLine(CultureInfo.InvariantCulture, $"{new string(' ', depth * 2)}{hw.HardwareType}: {hw.Name}");
        foreach (var s in hw.Sensors)
        {
            sb.AppendLine(CultureInfo.InvariantCulture, $"{new string(' ', depth * 2 + 2)}{s.SensorType} | {s.Name} | {s.Value}");
        }

        foreach (var sub in hw.SubHardware)
        {
            DumpHardware(sub, sb, depth + 1);
        }
    }
}
