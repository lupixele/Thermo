using Microsoft.UI.Xaml;
using ThermoDock.Dock;

namespace ThermoDock;

public partial class App : Application
{
    private DockWindow? _dockWindow;

    public App()
    {
        InitializeComponent();
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        _dockWindow = new DockWindow();
        _dockWindow.Activate();
    }
}
