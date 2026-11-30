using System.Collections;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Threading;
using System.Xml.Linq;
using Pudding;

internal static class Program
{
    private const BindingFlags Members = BindingFlags.Instance | BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic;
    private static readonly Assembly Product = typeof(DockWindow).Assembly;
    private static readonly List<string> Checks = [];
    private static readonly List<Process> Fixtures = [];

    [STAThread]
    private static int Main(string[] args)
    {
        if (args is ["--taskbar-guard", var parent, var ready])
            return (int)Native("WindowsTaskbar", "Guard", int.Parse(parent), ready)!;
        if (args.FirstOrDefault() == "--fixture")
            return RunFixture(args);

        int result = 1;
        var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
        XNamespace ns = "http://schemas.microsoft.com/winfx/2006/xaml/presentation";
        var dictionary = XDocument.Load(Path.Combine(AppContext.BaseDirectory, "AppResources.xaml"))
            .Root!.Element(ns + "Application.Resources")!.Element(ns + "ResourceDictionary")!;
        app.Resources = (ResourceDictionary)XamlReader.Parse(dictionary.ToString()
            .Replace("Source=\"ShellTheme.xaml\"", "Source=\"/Pudding;component/ShellTheme.xaml\""));
        var frame = new DispatcherFrame();
        Dispatcher.CurrentDispatcher.InvokeAsync(async () =>
        {
            try
            {
                await RunChecksAsync(args.Skip(1).FirstOrDefault());
                result = 0;
            }
            catch (Exception error) { Console.Error.WriteLine(error); }
            finally
            {
                foreach (var process in Fixtures)
                {
                    if (!process.HasExited) process.Kill(entireProcessTree: true);
                    process.Dispose();
                }
                string output = args.FirstOrDefault() ?? Path.Combine(AppContext.BaseDirectory, "report.json");
                File.WriteAllText(output, JsonSerializer.Serialize(new { Passed = result == 0, Checks }, new JsonSerializerOptions { WriteIndented = true }));
                frame.Continue = false;
            }
        });
        Dispatcher.PushFrame(frame);
        return result;
    }

    private static async Task RunChecksAsync(string? clashImage)
    {
        string image = Path.Combine(AppContext.BaseDirectory, "PuddingLifecycleParent.exe");
        string helperImage = Path.Combine(AppContext.BaseDirectory, "PuddingLifecycleHelper.exe");
        File.Copy(Environment.ProcessPath!, image, overwrite: true);
        File.Copy(Environment.ProcessPath!, helperImage, overwrite: true);
        var dock = new DockWindow();
        typeof(DockWindow).GetField("_shellTaskbarHidden", Members)!.SetValue(dock, true);
        try
        {
            var hidden = await FixtureAsync(image, "tray");
            object hiddenWindow = Native("NativeWindows", "FindHiddenAppWindow", image)!;
            if (hiddenWindow is null)
                DumpWindows(hidden.Id);
            Check(hiddenWindow is not null, "Finds a unique hidden main window and excludes tool windows");
            object guard = Activator.CreateInstance(Product.GetType("Pudding.WindowsTaskbar")!, nonPublic: true)!;
            try
            {
                nint taskbar = FindWindowW("Shell_TrayWnd", null);
                bool alreadyHidden = taskbar != 0 && !IsWindowVisible(taskbar);
                Check(alreadyHidden || (bool)Call(guard, "Hide")!, "Runs with the actual Windows taskbar hidden and preserves its prior state");
                var app = AppFor(image);
                object group = Activator.CreateInstance(typeof(DockWindow).GetNestedType("Group", Members)!, app, true)!;
                object tile = Call(dock, "CreateTile", group)!;
                ((IList)typeof(DockWindow).GetField("_pinned", Members)!.GetValue(dock)!).Add(app);
                Call(dock, "RefreshWindows");
                var tileObj = FindTile(dock, image);
                var indicator = (Border)Property(tileObj, "Indicator")!;
                Check(indicator.Visibility == Visibility.Visible && indicator.BorderThickness.Left == 0 &&
                      indicator.Background is not null && indicator.Width == 4 && indicator.Height == 4,
                    "A pinned app running in the tray shows a subtle solid dot indicator");
                await (Task)Call(dock, "OpenBackgroundApplicationAsync", tile)!;
                Check(WindowsFor(image).Any(), "Opens an ordinary pinned tray application while the taskbar is hidden");
                Check(Process.GetProcessesByName(Path.GetFileNameWithoutExtension(image)).Length == 1,
                    "Restoring a tray application does not launch a second instance");
                var handle = (nint)Property(WindowsFor(image).Single(), "Handle")!;
                ShowWindow(handle, 6);
                await UntilAsync(() => (bool)Native("NativeWindows", "IsMinimized", handle)!);
                Call(dock, "RefreshWindows");
                Check(indicator.Visibility == Visibility.Visible && indicator.BorderThickness.Left == 0 &&
                      indicator.Background is not null && indicator.Width == 7 && indicator.Height == 2,
                    "A minimized window shows the slim minimized dash indicator");
                await ExitAsync(dock, image);
                Check(hidden.HasExited, "Exit removes the restored application process");
                Call(dock, "RefreshWindows");
                Check(indicator.Visibility == Visibility.Hidden, "The running indicator disappears after the process exits");
                if (clashImage is not null)
                    await CheckClashAsync(dock, clashImage);
            }
            finally { ((IDisposable)guard).Dispose(); }

            var unrelated = await FixtureAsync(helperImage, "helper");
            var parent = await FixtureAsync(image, "parent");
            string childMarker = _lastMarker + ".helper";
            await UntilAsync(() => File.Exists(childMarker));
            int childPid = int.Parse(File.ReadAllText(childMarker));
            Fixtures.Add(Process.GetProcessById(childPid));
            var processes = (IDictionary)Native("NativeWindows", "AppProcessImages", new[] { image }, null)!;
            Check(processes.Contains((uint)childPid) && !processes.Contains((uint)unrelated.Id),
                "Tracks a child executable without including an unrelated instance from the same folder");
            await ExitAsync(dock, image);
            Check(parent.HasExited && !IsRunning(childPid) && !unrelated.HasExited,
                "Exit removes the main process and its helper while preserving the unrelated instance");

            var respawn = await FixtureAsync(image, "respawn");
            string replacementMarker = _lastMarker + ".replacement";
            await ExitAsync(dock, image);
            await UntilAsync(() => File.Exists(replacementMarker));
            int replacement = int.Parse(File.ReadAllText(replacementMarker));
            if (IsRunning(replacement)) Fixtures.Add(Process.GetProcessById(replacement));
            Check(respawn.HasExited && !IsRunning(replacement), "Exit discovers and removes a replacement process created during shutdown");

            var stalled = await FixtureAsync(image, "stalled");
            var elapsed = Stopwatch.StartNew();
            Task exit = ExitAsync(dock, image);
            await Task.Delay(100);
            var exitingApps = (IEnumerable)typeof(DockWindow).GetField("_exitingApps", Members)!.GetValue(dock)!;
            Check(exitingApps.Cast<string>().Contains(image), "A pending shutdown stays marked as exiting until process verification finishes");
            Call(dock, "RefreshWindows");
            var button = (Button)Property(FindTile(dock, image), "Button")!;
            var opening = (ContextMenuEventArgs)Activator.CreateInstance(typeof(ContextMenuEventArgs), Members, null, [button, true], null)!;
            opening.RoutedEvent = ContextMenuService.ContextMenuOpeningEvent;
            button.RaiseEvent(opening);
            var exitItem = button.ContextMenu!.Items.OfType<MenuItem>().Single(item => item.Tag as string == "exit-application");
            Check(((TextBlock)exitItem.Header).Text == "正在退出…" && !exitItem.IsEnabled,
                "The menu explains that shutdown is in progress instead of showing an unexplained disabled exit");
            await exit;
            Check(stalled.HasExited && elapsed.Elapsed < TimeSpan.FromSeconds(5),
                "A stalled background shutdown finishes within five seconds without waiting for the native timeout");
            Check(((TextBlock)exitItem.Header).Text == "已退出" && !exitItem.IsEnabled,
                "An already open menu reports completion when process verification succeeds");

            var cancel = await FixtureAsync(image, "cancel");
            await ExitAsync(dock, image);
            Check(!cancel.HasExited && WindowsFor(image).Count() >= 2,
                "A refused shutdown and its save prompt remain open without force termination");
        }
        finally { dock.Close(); }
    }

    private static async Task CheckClashAsync(DockWindow dock, string image)
    {
        object? window = WindowsFor(image).SingleOrDefault();
        if (window is null) throw new InvalidOperationException("Open Clash Plus before running the live activation check.");
        nint handle = (nint)Property(window, "Handle")!;
        try
        {
            ShowWindow(handle, 0);
            Check(Native("NativeWindows", "FindHiddenAppWindow", image) is not null, "Finds the real hidden Clash Plus Flutter window");
            var app = AppFor(image);
            object group = Activator.CreateInstance(typeof(DockWindow).GetNestedType("Group", Members)!, app, true)!;
            object tile = Call(dock, "CreateTile", group)!;
            await (Task)Call(dock, "OpenBackgroundApplicationAsync", tile)!;
            Check(WindowsFor(image).Any(), "Restores the real Clash Plus window while the Windows taskbar is hidden");
        }
        finally { ShowWindow(handle, 5); }
    }

    private static string _lastMarker = "";
    private static async Task<Process> FixtureAsync(string image, string mode)
    {
        _lastMarker = Path.Combine(AppContext.BaseDirectory, Guid.NewGuid().ToString("N") + ".ready");
        var process = Start(image, mode, _lastMarker);
        Fixtures.Add(process);
        await UntilAsync(() => File.Exists(_lastMarker));
        return process;
    }

    private static async Task ExitAsync(DockWindow dock, string image) =>
        await ((Task)Call(dock, "ExitApplicationAsync", AppFor(image), new Button())!).WaitAsync(TimeSpan.FromSeconds(40));

    private static IEnumerable<object> WindowsFor(string image) => ((IEnumerable)Native("NativeWindows", "Snapshot")!)
        .Cast<object>().Where(window => string.Equals((string?)Property(window, "ImagePath"), image, StringComparison.OrdinalIgnoreCase));
    private static object FindTile(DockWindow dock, string id) =>
        ((IEnumerable)typeof(DockWindow).GetField("_tiles", Members)!.GetValue(dock)!).Cast<object>()
            .Single(tile => (string)Property(Property(Property(tile, "Group")!, "App")!, "Id")! == id);
    private static object? Property(object target, string name) => target.GetType().GetProperty(name, Members)!.GetValue(target);
    private static bool IsRunning(int pid)
    {
        try { using var process = Process.GetProcessById(pid); return !process.HasExited; }
        catch (ArgumentException) { return false; }
    }
    private static async Task UntilAsync(Func<bool> done)
    {
        for (int i = 0; i < 100 && !done(); i++) await Task.Delay(50);
        if (!done()) throw new TimeoutException("Fixture did not become ready.");
    }

    private static int RunFixture(string[] args)
    {
        string mode = args[1], marker = args[2];
        var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
        var main = new Window { Title = "Pudding lifecycle fixture", Width = 300, Height = 160,
            Left = -10000, Top = -10000, ShowActivated = false };
        main.Closing += (_, e) => { e.Cancel = true; main.Hide(); };
        if (mode == "cancel")
            app.SessionEnding += (_, e) =>
            {
                e.Cancel = true;
                new Window { Title = "Pudding fixture save prompt", Width = 200, Height = 100,
                    Left = -10000, Top = -10000, Owner = main, ShowActivated = false }.Show();
            };
        if (mode is "hidden" or "helper")
            app.SessionEnding += (_, e) => e.Cancel = true;
        if (mode == "stalled")
            app.SessionEnding += (_, e) => { Thread.Sleep(15000); e.Cancel = true; };
        if (mode == "respawn")
            app.SessionEnding += (_, _) => Start(Environment.ProcessPath!, "hidden", marker + ".replacement");
        main.Show();
        if (mode is "hidden" or "helper" or "tray" or "stalled") main.Hide();
        // A titled tool window must never be mistaken for a main window to restore.
        var helper = new Window { Title = "Pudding helper", Width = 80, Height = 60,
            WindowStyle = WindowStyle.ToolWindow, ShowInTaskbar = false, ShowActivated = false };
        new WindowInteropHelper(helper).EnsureHandle();
        if (mode == "parent")
            Start(Path.Combine(AppContext.BaseDirectory, "PuddingLifecycleHelper.exe"), "helper", marker + ".helper");
        File.WriteAllText(marker, Environment.ProcessId.ToString());
        app.Run();
        return 0;
    }

    private static Process Start(string image, string mode, string marker)
    {
        var info = new ProcessStartInfo(image) { UseShellExecute = false, CreateNoWindow = true, WindowStyle = ProcessWindowStyle.Hidden };
        foreach (string arg in new[] { "--fixture", mode, marker }) info.ArgumentList.Add(arg);
        return Process.Start(info)!;
    }

    private static object? Native(string type, string method, params object?[] args) =>
        Product.GetType("Pudding." + type)!.GetMethod(method, Members)!.Invoke(null, args);
    private static object? Call(object target, string method, params object?[] args) =>
        target.GetType().GetMethod(method, Members)!.Invoke(target, args);
    private static object AppFor(string image) => Activator.CreateInstance(Product.GetType("Pudding.DockApp")!,
        image, "Lifecycle fixture", image, image, false)!;
    private static void Check(bool condition, string message)
    {
        if (!condition) throw new InvalidOperationException(message);
        Checks.Add(message);
        Console.WriteLine(message);
    }

    [DllImport("user32.dll")] private static extern bool ShowWindow(nint window, int command);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern nint FindWindowW(string className, string? title);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(nint window);
    private delegate bool EnumCallback(nint window, nint state);
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumCallback callback, nint state);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(nint window, out uint pid);
    [DllImport("user32.dll")] private static extern int GetWindowLongW(nint window, int index);
    [DllImport("user32.dll")] private static extern nint GetWindow(nint window, uint command);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(nint window, out Rect rect);
    [DllImport("dwmapi.dll")] private static extern int DwmGetWindowAttribute(nint window, uint attribute, out uint value, uint size);
    [StructLayout(LayoutKind.Sequential)] private struct Rect { public int Left, Top, Right, Bottom; }
    private static void DumpWindows(int target) => EnumWindows((window, _) =>
    {
        GetWindowThreadProcessId(window, out uint pid);
        if (pid != target) return true;
        GetWindowRect(window, out var rect);
        DwmGetWindowAttribute(window, 14, out uint cloaked, 4);
        Console.WriteLine($"window={window} style={GetWindowLongW(window, -16):X} ex={GetWindowLongW(window, -20):X} owner={GetWindow(window, 4)} rect={rect.Left},{rect.Top},{rect.Right},{rect.Bottom} cloaked={cloaked}");
        return true;
    }, 0);
}
