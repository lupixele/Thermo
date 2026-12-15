using System;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Management;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using LibreHardwareMonitor.Hardware;

namespace ThermoDock.Services;

public sealed class HelperData
{
    public float CpuPackage { get; set; }
    public float CpuAverage { get; set; }
    public float? CpuClockMhz { get; set; }
    public int? CpuFanRpm { get; set; }
    public int? GpuFanRpm { get; set; }
    public float? GpuTemperature { get; set; }
    public long TimestampTicks { get; set; }
}

public sealed class HardwareReading
{
    public float? CpuPackage { get; set; }
    public float? CpuAverage { get; set; }
    public float? CpuClockMhz { get; set; }
    public int? CpuFanRpm { get; set; }
    public float? GpuCore { get; set; }
    public float? GpuClockMhz { get; set; }
    public int? GpuFanRpm { get; set; }
    public float? CpuUsage { get; set; }
    public float? GpuUsage { get; set; }
    public float? MemoryUsagePercent { get; set; }
    public float? MemoryUsedGb { get; set; }
    public float? MemoryTotalGb { get; set; }
    public bool IsCpuHelperConnected { get; set; }

    public string FormatCpuPackage() => CpuPackage.HasValue ? $"{Math.Round(CpuPackage.Value)}°C" : "--";
    public string FormatCpuAverage() => CpuAverage.HasValue ? $"{Math.Round(CpuAverage.Value)}°C" : "--";
    public string FormatGpuCore() => GpuCore.HasValue ? $"{Math.Round(GpuCore.Value)}°C" : "--";
    public string FormatCpuUsage() => CpuUsage.HasValue ? $"{Math.Round(CpuUsage.Value)}%" : "--";
    public string FormatGpuUsage() => GpuUsage.HasValue ? $"{Math.Round(GpuUsage.Value)}%" : "--";
    public string FormatMemoryUsage() => MemoryUsagePercent.HasValue ? $"{Math.Round(MemoryUsagePercent.Value)}%" : "--";
    public string FormatMemoryDock() => MemoryUsedGb.HasValue ? $"{MemoryUsedGb.Value:0.#} GB" : "--";
    public string FormatMemoryDetailed() =>
        (MemoryUsedGb.HasValue && MemoryTotalGb.HasValue)
            ? $"{FormatMemoryUsage()} ({MemoryUsedGb.Value:0.#}/{MemoryTotalGb.Value:0.#} GB)"
            : FormatMemoryUsage();

    public string FormatCpuClock() => CpuClockMhz.HasValue && CpuClockMhz.Value > 0
        ? $"{CpuClockMhz.Value / 1000.0f:0.0} GHz"
        : "--";

    public string FormatGpuClock() => GpuClockMhz.HasValue && GpuClockMhz.Value > 0
        ? $"{Math.Round(GpuClockMhz.Value)} MHz"
        : "--";

    public string FormatCpuFan() => CpuFanRpm.HasValue && CpuFanRpm.Value >= 0
        ? $"{CpuFanRpm.Value} RPM"
        : "--";

    public string FormatGpuFan() => GpuFanRpm.HasValue && GpuFanRpm.Value >= 0
        ? $"{GpuFanRpm.Value} RPM"
        : "--";

    public string FormatCpuCoreSubtitle()
    {
        if (CpuFanRpm.HasValue && CpuClockMhz.HasValue && CpuClockMhz.Value > 0)
        {
            return $"{CpuClockMhz.Value / 1000.0f:0.0} GHz · {CpuFanRpm.Value} RPM";
        }
        if (CpuFanRpm.HasValue)
        {
            return $"{CpuFanRpm.Value} RPM";
        }
        if (CpuClockMhz.HasValue && CpuClockMhz.Value > 0)
        {
            return $"{CpuClockMhz.Value / 1000.0f:0.0} GHz";
        }
        return "Package";
    }

    public string FormatGpuCoreSubtitle()
    {
        if (GpuClockMhz.HasValue && GpuClockMhz.Value > 0 && GpuFanRpm.HasValue)
        {
            return $"{Math.Round(GpuClockMhz.Value)} MHz · {GpuFanRpm.Value} RPM";
        }
        if (GpuFanRpm.HasValue)
        {
            return $"{GpuFanRpm.Value} RPM";
        }
        if (GpuClockMhz.HasValue && GpuClockMhz.Value > 0)
        {
            return $"{Math.Round(GpuClockMhz.Value)} MHz";
        }
        return "Graphics";
    }
}

/// <summary>
/// Unified hardware monitoring engine for both UI polling and the integrated
/// elevated <c>--helper</c> CPU MSR &amp; Lenovo WMI fan service.
/// </summary>
public sealed class HardwareMonitorService : IDisposable
{
    private const string PipeName = "ThermoCpuPipe";
    private static readonly string FallbackDir = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData),
        "Thermo");
    private static readonly string FallbackFile = Path.Combine(FallbackDir, "sensors.json");
    private static readonly string LogFile = Path.Combine(FallbackDir, "helper.log");

    public static HardwareMonitorService Instance { get; } = new();

    private readonly Computer? _computer;
    private readonly bool _isElevated;
    private readonly object _readingLock = new();
    private HardwareReading _currentReading = new();
    private long _prevIdleTime;
    private long _prevKernelTime;
    private long _prevUserTime;

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetSystemTimes(out long lpIdleTime, out long lpKernelTime, out long lpUserTime);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
    private sealed class MEMORYSTATUSEX
    {
        public uint dwLength = (uint)Marshal.SizeOf<MEMORYSTATUSEX>();
        public uint dwMemoryLoad;
        public ulong ullTotalPhys;
        public ulong ullAvailPhys;
        public ulong ullTotalPageFile;
        public ulong ullAvailPageFile;
        public ulong ullTotalVirtual;
        public ulong ullAvailVirtual;
        public ulong ullAvailExtendedVirtual;
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Auto, SetLastError = true)]
    private static extern bool GlobalMemoryStatusEx([In, Out] MEMORYSTATUSEX lpBuffer);

    private HardwareMonitorService()
    {
        _isElevated = new WindowsPrincipal(WindowsIdentity.GetCurrent())
            .IsInRole(WindowsBuiltInRole.Administrator);

        try
        {
            _computer = new Computer
            {
                IsCpuEnabled = _isElevated,
                IsGpuEnabled = true,
            };
            _computer.Open();
        }
        catch
        {
            _computer = null;
        }

        GetSystemTimes(out _prevIdleTime, out _prevKernelTime, out _prevUserTime);
    }

    public HardwareReading CurrentReading
    {
        get
        {
            lock (_readingLock)
            {
                return _currentReading;
            }
        }
    }

    public bool IsElevated => _isElevated;

    public async Task<HardwareReading> RefreshAsync()
    {
        float? gpuTemp = null;
        float? gpuLoad = null;
        float? gpuClock = null;
        int? gpuFan = null;
        float? directCpuPkg = null;
        float? directCpuAvg = null;
        float? directCpuClock = null;
        float? directCpuLoad = null;

        if (_computer is not null)
        {
            try
            {
                foreach (var hw in _computer.Hardware)
                {
                    hw.Update();

                    if (hw.HardwareType is HardwareType.GpuNvidia or HardwareType.GpuAmd or HardwareType.GpuIntel)
                    {
                        foreach (var s in hw.Sensors)
                        {
                            if (!s.Value.HasValue)
                            {
                                continue;
                            }

                            if (s.SensorType == SensorType.Temperature)
                            {
                                if (string.Equals(s.Name, "GPU Core", StringComparison.OrdinalIgnoreCase))
                                {
                                    gpuTemp = s.Value.Value;
                                }
                                else if (!gpuTemp.HasValue && s.Name.Contains("Core", StringComparison.OrdinalIgnoreCase))
                                {
                                    gpuTemp = s.Value.Value;
                                }
                            }
                            else if (s.SensorType == SensorType.Load &&
                                     string.Equals(s.Name, "GPU Core", StringComparison.OrdinalIgnoreCase))
                            {
                                gpuLoad = s.Value.Value;
                            }
                            else if (s.SensorType == SensorType.Clock &&
                                     string.Equals(s.Name, "GPU Core", StringComparison.OrdinalIgnoreCase))
                            {
                                gpuClock = s.Value.Value;
                            }
                            else if (s.SensorType == SensorType.Fan && !gpuFan.HasValue)
                            {
                                gpuFan = (int)Math.Round(s.Value.Value);
                            }
                        }
                    }
                    else if (hw.HardwareType == HardwareType.Cpu)
                    {
                        (directCpuPkg, directCpuAvg, directCpuClock, directCpuLoad) = ReadCpuFromHardware(hw);
                    }
                }
            }
            catch
            {
            }
        }

        HelperData? helperData = null;
        if (!directCpuPkg.HasValue || _isElevated == false)
        {
            helperData = await TryReadHelperPipeAsync();
        }

        int? cpuFan = null;
        if (_isElevated)
        {
            var (wmiCpuFan, wmiGpuFan, wmiCpuTemp, wmiCpuFreq) = TryReadLenovoWmiSensors();
            cpuFan = wmiCpuFan;
            gpuFan ??= wmiGpuFan;
            directCpuPkg ??= wmiCpuTemp;
            directCpuAvg ??= wmiCpuTemp;
            directCpuClock ??= wmiCpuFreq;
        }
        else if (helperData is not null)
        {
            cpuFan = helperData.CpuFanRpm;
            gpuFan = helperData.GpuFanRpm ?? gpuFan;
        }

        float cpuUsage = directCpuLoad ?? 0;
        if (GetSystemTimes(out long idleTime, out long kernelTime, out long userTime))
        {
            long diffIdle = idleTime - _prevIdleTime;
            long diffKernel = kernelTime - _prevKernelTime;
            long diffUser = userTime - _prevUserTime;
            long total = diffKernel + diffUser;

            _prevIdleTime = idleTime;
            _prevKernelTime = kernelTime;
            _prevUserTime = userTime;

            if (total > 0)
            {
                cpuUsage = Math.Clamp((float)(total - diffIdle) / total * 100.0f, 0.0f, 100.0f);
            }
        }

        float memPercent = 0;
        float memUsedGb = 0;
        float memTotalGb = 0;
        var memStatus = new MEMORYSTATUSEX();
        if (GlobalMemoryStatusEx(memStatus))
        {
            memPercent = memStatus.dwMemoryLoad;
            memTotalGb = (float)memStatus.ullTotalPhys / (1024 * 1024 * 1024);
            memUsedGb = (float)(memStatus.ullTotalPhys - memStatus.ullAvailPhys) / (1024 * 1024 * 1024);
        }

        var cpuPkg = directCpuPkg ?? helperData?.CpuPackage;
        var cpuAvg = directCpuAvg ?? helperData?.CpuAverage;
        var cpuClock = directCpuClock ?? helperData?.CpuClockMhz;
        gpuTemp ??= helperData?.GpuTemperature;

        var reading = new HardwareReading
        {
            GpuCore = gpuTemp,
            GpuClockMhz = gpuClock,
            GpuUsage = gpuLoad,
            GpuFanRpm = gpuFan,
            CpuPackage = cpuPkg,
            CpuAverage = cpuAvg,
            CpuClockMhz = cpuClock,
            CpuFanRpm = cpuFan,
            CpuUsage = cpuUsage,
            MemoryUsagePercent = memPercent,
            MemoryUsedGb = memUsedGb,
            MemoryTotalGb = memTotalGb,
            IsCpuHelperConnected = _isElevated || helperData is not null || directCpuPkg.HasValue,
        };

        lock (_readingLock)
        {
            _currentReading = reading;
        }

        return reading;
    }

    private static (float? Package, float? Average, float? ClockMhz, float? Load) ReadCpuFromHardware(IHardware hw)
    {
        float? pkg = null;
        float? avg = null;
        float? load = null;
        int coreCount = 0;
        float coreSum = 0;
        float coreMax = 0;
        int clockCount = 0;
        float clockSum = 0;

        foreach (var s in hw.Sensors)
        {
            if (!s.Value.HasValue)
            {
                continue;
            }

            if (s.SensorType == SensorType.Temperature)
            {
                if (string.Equals(s.Name, "CPU Package", StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(s.Name, "Core (Tctl/Tdie)", StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(s.Name, "Package", StringComparison.OrdinalIgnoreCase))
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
                    if (s.Value.Value > coreMax) coreMax = s.Value.Value;
                    coreCount++;
                }
            }
            else if (s.SensorType == SensorType.Clock && s.Name.Contains("Core", StringComparison.OrdinalIgnoreCase))
            {
                clockSum += s.Value.Value;
                clockCount++;
            }
            else if (s.SensorType == SensorType.Load &&
                     string.Equals(s.Name, "CPU Total", StringComparison.OrdinalIgnoreCase))
            {
                load = s.Value.Value;
            }
        }

        if (!avg.HasValue && coreCount > 0)
        {
            avg = coreSum / coreCount;
        }

        if (!pkg.HasValue && coreMax > 0)
        {
            pkg = coreMax;
        }

        float? clockAvg = clockCount > 0 ? clockSum / clockCount : null;
        return (pkg, avg, clockAvg, load);
    }

    private static (int? CpuFanRpm, int? GpuFanRpm, float? CpuTemp, float? CpuClockMhz) TryReadLenovoWmiSensors()
    {
        try
        {
            using var searcher = new ManagementObjectSearcher(@"root\WMI", "SELECT * FROM LENOVO_GAMEZONE_DATA");
            foreach (ManagementObject obj in searcher.Get())
            {
                int? fan1 = InvokeLenovoUintMethod(obj, "GetFan1Speed");
                int? fan2 = InvokeLenovoUintMethod(obj, "GetFan2Speed");
                int? cpuT = InvokeLenovoUintMethod(obj, "GetCPUTemp");
                int? cpuF = InvokeLenovoUintMethod(obj, "GetCpuFrequency");
                float? temp = cpuT is > 0 and < 130 ? cpuT : null;
                float? freq = cpuF is > 100 ? cpuF : null;
                return (fan1, fan2, temp, freq);
            }
        }
        catch
        {
        }

        return (null, null, null, null);
    }

    private static int? InvokeLenovoUintMethod(ManagementObject obj, string methodName)
    {
        try
        {
            using var outParams = obj.InvokeMethod(methodName, null, null);
            if (outParams?["Data"] is not null)
            {
                int val = Convert.ToInt32(outParams["Data"]);
                return val >= 0 ? val : null;
            }
        }
        catch
        {
        }

        return null;
    }

    private static async Task<HelperData?> TryReadHelperPipeAsync()
    {
        try
        {
            using var client = new NamedPipeClientStream(".", PipeName, PipeDirection.InOut, PipeOptions.Asynchronous);
            await client.ConnectAsync(150);

            var buffer = new byte[512];
            int read = await client.ReadAsync(buffer.AsMemory(0, buffer.Length));
            if (read > 0)
            {
                var data = JsonSerializer.Deserialize<HelperData>(new ReadOnlySpan<byte>(buffer, 0, read));
                if (data is not null && data.CpuPackage > 0)
                {
                    return data;
                }
            }
        }
        catch
        {
        }

        try
        {
            if (File.Exists(FallbackFile))
            {
                var json = await File.ReadAllTextAsync(FallbackFile);
                var data = JsonSerializer.Deserialize<HelperData>(json);
                if (data is not null && data.CpuPackage > 0)
                {
                    var age = TimeSpan.FromTicks(DateTime.UtcNow.Ticks - data.TimestampTicks);
                    if (age.TotalSeconds < 10)
                    {
                        return data;
                    }
                }
            }
        }
        catch
        {
        }

        return null;
    }

    public static void InstallElevationTask()
    {
        try
        {
            var exePath = Environment.ProcessPath;
            if (string.IsNullOrEmpty(exePath))
            {
                return;
            }

            var escaped = exePath.Replace("'", "''");
            var scriptPath = Path.Combine(Path.GetTempPath(), "thermo-helper-setup.ps1");
            var script = $@"
$action = New-ScheduledTaskAction -Execute '{escaped}' -Argument '--helper'
$trigger = New-ScheduledTaskTrigger -AtLogOn
$principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero)
Register-ScheduledTask -TaskName 'ThermoHardwareHelper' -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName 'ThermoHardwareHelper' -ErrorAction SilentlyContinue
";
            File.WriteAllText(scriptPath, script);

            Process.Start(new ProcessStartInfo
            {
                FileName = "powershell.exe",
                Arguments = $"-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{scriptPath}\"",
                UseShellExecute = true,
                Verb = "runas",
            });
        }
        catch
        {
        }
    }

    public static int RunHelperLoop()
    {
        Directory.CreateDirectory(FallbackDir);
        HelperLog("Thermo --helper starting. Elevated: " +
            new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator));

        using var mutex = new Mutex(true, @"Global\ThermoHelperInstance", out var isNew);
        if (!isNew)
        {
            HelperLog("Another helper instance already running. Exiting.");
            return 0;
        }

        Computer? computer = null;
        try
        {
            computer = new Computer { IsCpuEnabled = true, IsGpuEnabled = true };
            computer.Open();
            HelperLog("Computer.Open() succeeded.");
        }
        catch (Exception ex)
        {
            HelperLog("Computer.Open() failed: " + ex);
            computer?.Close();
            computer = null;
        }

        var sensorData = new HelperData();
        var lockObj = new object();

        var sampleThread = new Thread(() =>
        {
            bool loggedMissing = false;
            while (true)
            {
                try
                {
                    float? pkg = null;
                    float? avg = null;
                    float? clk = null;
                    float? gpuTemp = null;

                    if (computer is not null)
                    {
                        foreach (var hw in computer.Hardware)
                        {
                            if (hw.HardwareType == HardwareType.Cpu)
                            {
                                hw.Update();
                                (pkg, avg, clk, _) = ReadCpuFromHardware(hw);
                            }
                            else if (hw.HardwareType is HardwareType.GpuNvidia or HardwareType.GpuAmd or HardwareType.GpuIntel)
                            {
                                hw.Update();
                                foreach (var s in hw.Sensors)
                                {
                                    if (s.SensorType == SensorType.Temperature && s.Value.HasValue &&
                                        string.Equals(s.Name, "GPU Core", StringComparison.OrdinalIgnoreCase))
                                    {
                                        gpuTemp = s.Value.Value;
                                    }
                                }
                            }
                        }
                    }

                    var (cpuFan, gpuFan, wmiCpuTemp, wmiCpuFreq) = TryReadLenovoWmiSensors();
                    pkg ??= wmiCpuTemp;
                    avg ??= wmiCpuTemp;
                    clk ??= wmiCpuFreq;

                    if (!pkg.HasValue && !loggedMissing)
                    {
                        loggedMissing = true;
                        HelperLog("CPU Package sensor returned null on tick.");
                    }

                    if (pkg.HasValue && pkg.Value > 0)
                    {
                        lock (lockObj)
                        {
                            sensorData.CpuPackage = pkg.Value;
                            sensorData.CpuAverage = avg ?? pkg.Value;
                            sensorData.CpuClockMhz = clk;
                            sensorData.CpuFanRpm = cpuFan;
                            sensorData.GpuFanRpm = gpuFan;
                            sensorData.GpuTemperature = gpuTemp;
                            sensorData.TimestampTicks = DateTime.UtcNow.Ticks;
                        }

                        try
                        {
                            var json = JsonSerializer.Serialize(sensorData);
                            var tmpFile = FallbackFile + ".tmp";
                            File.WriteAllText(tmpFile, json);
                            File.Move(tmpFile, FallbackFile, true);
                        }
                        catch (Exception ex)
                        {
                            HelperLog("WriteFallbackFile error: " + ex.Message);
                        }
                    }
                }
                catch (Exception ex)
                {
                    HelperLog("Sampling error: " + ex);
                }

                Thread.Sleep(1500);
            }
        })
        {
            IsBackground = true,
        };
        sampleThread.Start();

        HelperLog("Entering NamedPipe listening loop.");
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
                HelperLog("Pipe server exception: " + ex.Message);
                Thread.Sleep(200);
            }
        }
    }

    private static void HelperLog(string msg)
    {
        try
        {
            File.AppendAllText(LogFile, $"[{DateTime.UtcNow:HH:mm:ss}] {msg}\n");
        }
        catch
        {
        }
    }

    public void Dispose()
    {
        try
        {
            _computer?.Close();
        }
        catch
        {
        }
    }
}
