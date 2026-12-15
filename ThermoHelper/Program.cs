using System;
using System.IO;
using System.IO.Pipes;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text.Json;
using System.Threading;
using LibreHardwareMonitor.Hardware;

namespace ThermoHelper;

public class SensorData
{
    public float CpuPackage { get; set; }
    public float CpuAverage { get; set; }
    public float? CpuFanRpm { get; set; }
    public float? GpuFanRpm { get; set; }
    public float? CpuClockMhz { get; set; }
    public float? GpuTemperature { get; set; }
    public long TimestampTicks { get; set; }
}

public static class Program
{
    private const string PipeName = "ThermoCpuPipe";
    private static readonly string FallbackDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), "Thermo");
    private static readonly string FallbackFile = Path.Combine(FallbackDir, "sensors.json");
    private static readonly string LogFile = Path.Combine(FallbackDir, "helper.log");

    public static void Log(string msg)
    {
        try
        {
            File.AppendAllText(LogFile, $"[{DateTime.UtcNow:HH:mm:ss}] {msg}\n");
        }
        catch { }
    }

    public static void Main(string[] args)
    {
        Directory.CreateDirectory(FallbackDir);
        Log("ThermoHelper starting. Elevated: " + new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator));

        if (args.Length > 0 && string.Equals(args[0], "--dump-sensors", StringComparison.OrdinalIgnoreCase))
        {
            var dumpPath = Path.Combine(FallbackDir, "sensors-dump.txt");
            SensorDump.Write(dumpPath);
            Log("Sensor dump written to " + dumpPath);
            return;
        }

        using var mutex = new Mutex(true, @"Global\ThermoHelperInstance", out var isNew);
        if (!isNew)
        {
            Log("Another instance already running. Exiting.");
            return;
        }

        Computer? computer = null;
        try
        {
            computer = new Computer
            {
                IsCpuEnabled = true,
                IsGpuEnabled = false,
                IsMemoryEnabled = false,
                IsMotherboardEnabled = false,
                IsStorageEnabled = false,
                IsNetworkEnabled = false,
                IsControllerEnabled = false,
                IsBatteryEnabled = false,
                IsPsuEnabled = false
            };
            computer.Open();
            Log("Computer.Open() succeeded.");
        }
        catch (Exception ex)
        {
            Log("Computer.Open() failed: " + ex.ToString());
            computer?.Close();
            computer = null;
        }

        var sensorData = new SensorData();
        var lockObj = new object();

        // Background thread: update LHM CPU temperatures every 1.5 seconds
        var sampleThread = new Thread(() =>
        {
            var lenovo = LenovoWmiSensors.TryCreate();
            Log("Lenovo WMI sensors: " + (lenovo != null ? "available" : "unavailable"));

            while (true)
            {
                try
                {
                    float pkg = 0;
                    float avg = 0;
                    int coreCount = 0;
                    float coreSum = 0;
                    float maxCoreClock = 0;

                    if (computer != null)
                    {
                        foreach (var hw in computer.Hardware)
                        {
                            if (hw.HardwareType == HardwareType.Cpu)
                            {
                                hw.Update();
                                foreach (var s in hw.Sensors)
                                {
                                    if (!s.Value.HasValue) continue;

                                    if (s.SensorType == SensorType.Temperature)
                                    {
                                        if (string.Equals(s.Name, "CPU Package", StringComparison.OrdinalIgnoreCase))
                                        {
                                            pkg = s.Value.Value;
                                        }
                                        else if (string.Equals(s.Name, "Core Average", StringComparison.OrdinalIgnoreCase))
                                        {
                                            avg = s.Value.Value;
                                        }
                                        else if (s.Name.Contains("Core #", StringComparison.OrdinalIgnoreCase))
                                        {
                                            coreSum += s.Value.Value;
                                            coreCount++;
                                        }
                                    }
                                    else if (s.SensorType == SensorType.Clock &&
                                             s.Name.Contains("Core", StringComparison.OrdinalIgnoreCase))
                                    {
                                        // "CPU Core #1" on some CPUs, "P-Core #1"/"E-Core #1" on hybrid Intel.
                                        maxCoreClock = Math.Max(maxCoreClock, s.Value.Value);
                                    }
                                }
                            }
                        }

                        if (avg <= 0 && coreCount > 0)
                        {
                            avg = coreSum / coreCount;
                        }
                    }

                    float? cpuFanRpm = null;
                    float? gpuFanRpm = null;
                    float? gpuTemperature = null;
                    if (lenovo != null)
                    {
                        var lenovoReadings = lenovo.Read();
                        cpuFanRpm = lenovoReadings.CpuFanRpm;
                        gpuFanRpm = lenovoReadings.GpuFanRpm;
                        gpuTemperature = lenovoReadings.GpuTemperature;
                        if (pkg <= 0 && lenovoReadings.CpuTemperature > 0)
                        {
                            pkg = lenovoReadings.CpuTemperature.Value;
                        }
                    }

                    if (pkg > 0 || cpuFanRpm > 0 || gpuFanRpm > 0)
                    {
                        lock (lockObj)
                        {
                            sensorData.CpuPackage = pkg;
                            sensorData.CpuAverage = avg > 0 ? avg : pkg;
                            sensorData.CpuFanRpm = cpuFanRpm;
                            sensorData.GpuFanRpm = gpuFanRpm;
                            sensorData.CpuClockMhz = maxCoreClock > 0 ? (float?)maxCoreClock : null;
                            sensorData.GpuTemperature = gpuTemperature;
                            sensorData.TimestampTicks = DateTime.UtcNow.Ticks;
                        }

                        // Write fallback file
                        try
                        {
                            var json = JsonSerializer.Serialize(sensorData);
                            var tmpFile = FallbackFile + ".tmp";
                            File.WriteAllText(tmpFile, json);
                            File.Move(tmpFile, FallbackFile, true);
                        }
                        catch (Exception ex)
                        {
                            Log("WriteFallbackFile error: " + ex.Message);
                        }
                    }
                    else
                    {
                        Log("No CPU temperature or fan sensors found in tick.");
                    }
                }
                catch (Exception ex)
                {
                    Log("Sampling error: " + ex.ToString());
                }

                Thread.Sleep(1500);
            }
        })
        {
            IsBackground = true
        };
        sampleThread.Start();

        Log("Entering NamedPipe listening loop.");
        // Main thread: serve incoming pipe requests
        while (true)
        {
            try
            {
                var pipeSecurity = new PipeSecurity();
                pipeSecurity.AddAccessRule(new PipeAccessRule(
                    new SecurityIdentifier(WellKnownSidType.WorldSid, null),
                    PipeAccessRights.ReadWrite,
                    AccessControlType.Allow));

                using var server = NamedPipeServerStreamAcl.Create(
                    PipeName,
                    PipeDirection.InOut,
                    NamedPipeServerStream.MaxAllowedServerInstances,
                    PipeTransmissionMode.Byte,
                    PipeOptions.Asynchronous,
                    0,
                    0,
                    pipeSecurity);

                server.WaitForConnection();

                byte[] buffer;
                lock (lockObj)
                {
                    buffer = JsonSerializer.SerializeToUtf8Bytes(sensorData);
                }

                server.Write(buffer, 0, buffer.Length);
                server.Flush();
                server.Disconnect();
            }
            catch (Exception ex)
            {
                Log("Pipe server exception: " + ex.Message);
                Thread.Sleep(200);
            }
        }
    }
}
