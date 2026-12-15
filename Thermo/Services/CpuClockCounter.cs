using System;
using System.Runtime.InteropServices;

namespace Thermo.Services;

/// <summary>
/// Reads the live effective CPU frequency from Windows' PDH counters.
/// LibreHardwareMonitor's per-core MSR clocks (IA32_PERF_STATUS) are not readable on
/// every machine, while "\Processor Information(_Total)\Actual Frequency" works
/// without elevation and matches the clock Task Manager reports.
/// </summary>
internal sealed class CpuClockCounter : IDisposable
{
    private const uint PdhFmtDouble = 0x00000200;
    private const string CounterPath = @"\Processor Information(_Total)\Actual Frequency";

    private IntPtr _query;
    private IntPtr _counter;
    private readonly bool _available;

    public CpuClockCounter()
    {
        try
        {
            _available = PdhOpenQuery(null, IntPtr.Zero, out _query) == 0
                && PdhAddEnglishCounter(_query, CounterPath, IntPtr.Zero, out _counter) == 0
                && PdhCollectQueryData(_query) == 0; // prime the first sample
        }
        catch
        {
            _available = false;
        }
    }

    public float? ReadMhz()
    {
        if (!_available)
        {
            return null;
        }

        try
        {
            if (PdhCollectQueryData(_query) != 0)
            {
                return null;
            }

            if (PdhGetFormattedCounterValue(_counter, PdhFmtDouble, out _, out var value) != 0)
            {
                return null;
            }

            return value.DoubleValue > 0 ? (float)value.DoubleValue : null;
        }
        catch
        {
            return null;
        }
    }

    public void Dispose()
    {
        if (_query != IntPtr.Zero)
        {
            _ = PdhCloseQuery(_query);
            _query = IntPtr.Zero;
        }
    }

    [DllImport("pdh.dll", EntryPoint = "PdhOpenQueryW", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern uint PdhOpenQuery(string? szDataSource, IntPtr dwUserData, out IntPtr phQuery);

    [DllImport("pdh.dll", EntryPoint = "PdhAddEnglishCounterW", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern uint PdhAddEnglishCounter(IntPtr hQuery, string szFullCounterPath, IntPtr dwUserData, out IntPtr phCounter);

    [DllImport("pdh.dll")]
    private static extern uint PdhCollectQueryData(IntPtr hQuery);

    [DllImport("pdh.dll")]
    private static extern uint PdhGetFormattedCounterValue(IntPtr hCounter, uint dwFormat, out IntPtr lpdwType, out PdhFmtCounterValue pValue);

    [DllImport("pdh.dll")]
    private static extern uint PdhCloseQuery(IntPtr hQuery);

    [StructLayout(LayoutKind.Explicit)]
    private struct PdhFmtCounterValue
    {
        [FieldOffset(0)]
        public uint CStatus;

        [FieldOffset(8)]
        public double DoubleValue;
    }
}
