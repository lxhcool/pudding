using System.Runtime.CompilerServices;
using System.Windows.Interop;
using System.Windows.Media;

namespace Pudding;

internal static class EntryPoint
{
    [STAThread]
    private static int Main(string[] args)
    {
        if (args is ["--taskbar-guard", var parent, var ready])
            return int.TryParse(parent, out int parentId) ? WindowsTaskbar.Guard(parentId, ready) : 1;
        if (args is ["--restore-taskbar"])
        {
            WindowsTaskbar.Recover();
            return 0;
        }
        return RunApplication();
    }

    // The guard never initializes WPF or loads the application resources.
    [MethodImpl(MethodImplOptions.NoInlining)]
    private static int RunApplication()
    {
        // Small 2D surfaces can use WPF's software renderer while DWM still composites the glass backdrop.
        RenderOptions.ProcessRenderMode = RenderMode.SoftwareOnly;
        var app = new App();
        app.InitializeComponent();
        return app.Run();
    }
}
