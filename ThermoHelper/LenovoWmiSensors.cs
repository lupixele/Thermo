using System;
using System.Globalization;
using System.Management;

namespace ThermoHelper;

/// <summary>
/// Reads fan RPM and temperatures from Lenovo's WMI interface (root\WMI, LENOVO_OTHER_METHOD).
/// Laptop fans are driven by the embedded controller, so NVIDIA/AMD fan sensors are often
/// unavailable; Lenovo exposes them through these capability IDs instead. Requires elevation.
/// </summary>
internal sealed class LenovoWmiSensors : IDisposable
{
    private const uint CpuFanSpeedId = 0x04030001;
    private const uint GpuFanSpeedId = 0x04030002;
    private const uint CpuTemperatureId = 0x05040000;
    private const uint GpuTemperatureId = 0x05050000;

    private readonly ManagementObject _instance;

    private LenovoWmiSensors(ManagementObject instance) => _instance = instance;

    public static LenovoWmiSensors? TryCreate()
    {
        try
        {
            using var searcher = new ManagementObjectSearcher("root\\WMI", "SELECT * FROM LENOVO_OTHER_METHOD");
            foreach (var item in searcher.Get())
            {
                return new LenovoWmiSensors((ManagementObject)item);
            }
        }
        catch (Exception)
        {
            // Not a Lenovo machine, or the WMI provider is unavailable.
        }

        return null;
    }

    public LenovoReadings Read() => new(
        ReadFeature(CpuFanSpeedId),
        ReadFeature(GpuFanSpeedId),
        ReadFeature(CpuTemperatureId),
        ReadFeature(GpuTemperatureId));

    public void Dispose() => _instance.Dispose();

    private float? ReadFeature(uint capabilityId)
    {
        try
        {
            using var inParams = _instance.GetMethodParameters("GetFeatureValue");
            inParams["IDs"] = capabilityId;
            using var outParams = _instance.InvokeMethod("GetFeatureValue", inParams, null);
            var raw = outParams?["Value"];
            return raw is null ? null : Convert.ToSingle(raw, CultureInfo.InvariantCulture);
        }
        catch (Exception)
        {
            return null;
        }
    }
}

internal sealed record LenovoReadings(
    float? CpuFanRpm,
    float? GpuFanRpm,
    float? CpuTemperature,
    float? GpuTemperature);
