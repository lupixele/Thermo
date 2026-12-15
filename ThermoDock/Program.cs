using System;
using System.Linq;
using System.Threading;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using ThermoDock.Services;
using WinRT;

namespace ThermoDock;

public static class Program
{
    [STAThread]
    public static int Main(string[] args)
    {
        if (args.Any(a => string.Equals(a, "--helper", StringComparison.OrdinalIgnoreCase)))
        {
            return HardwareMonitorService.RunHelperLoop();
        }

        using var uiMutex = new Mutex(true, @"Local\ThermoDockUIInstance", out var isNew);
        if (!isNew)
        {
            return 0;
        }

        ComWrappersSupport.InitializeComWrappers();
        Application.Start(_ =>
        {
            var context = new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread());
            SynchronizationContext.SetSynchronizationContext(context);
            new App();
        });

        return 0;
    }
}
