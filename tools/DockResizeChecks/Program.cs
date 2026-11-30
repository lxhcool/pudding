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
    private const BindingFlags Members = BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic;
    private static readonly Assembly Product = typeof(DockWindow).Assembly;

    [STAThread]
    private static int Main(string[] args)
    {
        var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
        XNamespace ns = "http://schemas.microsoft.com/winfx/2006/xaml/presentation";
        var dictionary = XDocument.Load(Path.Combine(AppContext.BaseDirectory, "AppResources.xaml"))
            .Root!.Element(ns + "Application.Resources")!.Element(ns + "ResourceDictionary")!;
        app.Resources = (ResourceDictionary)XamlReader.Parse(dictionary.ToString()
            .Replace("Source=\"ShellTheme.xaml\"", "Source=\"/Pudding;component/ShellTheme.xaml\""));
        var frame = new DispatcherFrame();
        int result = 1;
        Dispatcher.CurrentDispatcher.InvokeAsync(async () =>
        {
            try
            {
                bool baseline = args.Contains("--baseline");
                if (!baseline) await CheckSaveAsync();
                await CheckAsync(baseline, args.FirstOrDefault());
                result = 0;
            }
            catch (Exception error) { Console.Error.WriteLine(error); }
            finally { frame.Continue = false; }
        });
        Dispatcher.PushFrame(frame);
        return result;
    }

    private static async Task CheckSaveAsync()
    {
        string folder = Path.Combine(AppContext.BaseDirectory, "resize-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(folder);
        string style = Path.Combine(folder, "style.json"), preferences = Path.Combine(folder, "settings.json");
        File.WriteAllText(style, "{\"iconSize\":28,\"hoverScale\":1.1}");
        object appearance = Activator.CreateInstance(Product.GetType("Pudding.DockAppearanceFile")!, Members, null,
            [style, preferences], null)!;
        var dock = new DockWindow();
        Field(dock, "_appearanceFile").SetValue(dock, appearance);
        nint taskbar = FindWindowW("Shell_TrayWnd", null);
        Field(dock, "_shellTaskbarHidden").SetValue(dock, taskbar != 0 && !IsWindowVisible(taskbar));
        var settings = (FrameworkElement)Property(dock, "SettingsView")!;
        var host = new Window { Content = settings, Width = 680, Height = 540, Left = -2000, Top = -1000,
            WindowStyle = WindowStyle.ToolWindow, ShowInTaskbar = false, ShowActivated = false };
        try
        {
            dock.Show();
            host.Show();
            await Task.Delay(200);
            if (!((FrameworkElement)Get(settings, "AppearancePage")!).IsVisible)
                throw new InvalidOperationException("The appearance editor must be visible.");
            object appBar = Get(dock, "_appBar")!;
            object reservation = Get(appBar, "_position") ?? throw new InvalidOperationException("Windows did not reserve the Dock edge.");
            object workArea = WorkArea();
            var slider = (Slider)Get(settings, "IconSizeSlider")!;
            slider.Value = 44;
            await Task.Delay(100);
            if (!Equals(reservation, Get(appBar, "_position")))
                throw new InvalidOperationException("The Dock reservation changed during the live preview.");
            var source = (HwndSource)Get(dock, "_source")!;
            var backdrop = (FrameworkElement)Get(dock, "Backdrop")!;
            var preview = (backdrop.Width, backdrop.Height, backdrop.PointToScreen(new Point()));
            GetWindowRect(source.Handle, out var previewBounds);
            await Task.Delay(550); // The normal auto-save timer must finish while settings is still visible.
            using (var saved = JsonDocument.Parse(File.ReadAllText(preferences)))
                if (saved.RootElement.GetProperty("iconSize").GetDouble() != 44)
                    throw new InvalidOperationException("Auto-save did not write the previewed size.");

            GetWindowRect(source.Handle, out var savedBounds);
            if (!Equals(reservation, Get(appBar, "_position")) || !Equals(workArea, WorkArea()) || !previewBounds.Equals(savedBounds) ||
                preview != (backdrop.Width, backdrop.Height, backdrop.PointToScreen(new Point())))
                throw new InvalidOperationException("Saving the size changed the desktop or Dock geometry while the editor was visible.");

            var setSection = settings.GetType().GetMethod("SetSection", Members)!;
            var sectionType = setSection.GetParameters()[0].ParameterType;
            setSection.Invoke(settings, [Enum.Parse(sectionType, "Pins")]);
            await Task.Delay(200);
            if (Equals(reservation, Get(appBar, "_position")) || Equals(workArea, WorkArea()))
                throw new InvalidOperationException("The saved size was not reflected in the work area after leaving the appearance editor.");

            setSection.Invoke(settings, [Enum.Parse(sectionType, "Appearance")]);
            slider.Value = 36;
            setSection.Invoke(settings, [Enum.Parse(sectionType, "Pins")]);
            await Task.Delay(200);
            using var savedOnLeave = JsonDocument.Parse(File.ReadAllText(preferences));
            if (savedOnLeave.RootElement.GetProperty("iconSize").GetDouble() != 36 || Equals(reservation, Get(appBar, "_position")))
                throw new InvalidOperationException("Leaving the editor before auto-save lost the new size.");
        }
        finally
        {
            host.Close();
            dock.Close();
        }
    }

    private static async Task CheckAsync(bool baseline, string? output)
    {
        string folder = Path.Combine(AppContext.BaseDirectory, "resize-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(folder);
        string style = Path.Combine(folder, "style.json"), preferences = Path.Combine(folder, "settings.json");
        File.WriteAllText(style, "{\"iconSize\":28,\"hoverScale\":1.1}");
        object appearance = Activator.CreateInstance(Product.GetType("Pudding.DockAppearanceFile")!, Members, null,
            [style, preferences], null)!;
        var dock = new DockWindow();
        Field(dock, "_appearanceFile").SetValue(dock, appearance);
        dock.SourceInitialized += (_, _) =>
        {
            // Exercise actual HWNDs without changing the user's reserved work area.
            ((IDisposable?)Get(dock, "_appBar"))?.Dispose();
            Field(dock, "_appBar").SetValue(dock, null);
        };
        int dockResizes = 0, backdropResizes = 0, visibilityChanges = 0;
        HwndSourceHook dockHook = (nint _, int message, nint _, nint _, ref bool handled) =>
        {
            if (message == 5) dockResizes++;
            if (message == 0x18) visibilityChanges++;
            return 0;
        };
        HwndSourceHook blurHook = (nint _, int message, nint _, nint _, ref bool handled) =>
        {
            if (message == 5) backdropResizes++;
            return 0;
        };
        HwndSource? source = null, blurSource = null;
        try
        {
            dock.Show();
            await Task.Delay(200);
            foreach (string timer in new[] { "_windowTimer", "_clockTimer", "_notificationTimer" })
                ((DispatcherTimer)Get(dock, timer)!).Stop();
            var settings = Property(dock, "SettingsView")!;
            var slider = (Slider)Get(settings, "IconSizeSlider")!;
            source = (HwndSource)Get(dock, "_source")!;
            if (Get(dock, "_blurBackdrop") is { } blur)
                blurSource = (HwndSource)Get(blur, "_window")!;
            source.AddHook(dockHook);
            blurSource?.AddHook(blurHook);
            slider.Value = 16;
            await Task.Delay(100);
            Point emptyEdge = dock.PointToScreen(new Point(2, dock.ActualHeight - 30));
            nint hit = WindowFromPoint(new NativePoint((int)emptyEdge.X, (int)emptyEdge.Y));
            if (!baseline && (hit == source.Handle || hit == blurSource?.Handle))
                throw new InvalidOperationException("Transparent space beside the resized Dock intercepts desktop clicks.");
            var backdrop = (FrameworkElement)Get(dock, "Backdrop")!;
            Point transparentTop = backdrop.PointToScreen(new Point(backdrop.Width / 2, -12));
            nint topHit = WindowFromPoint(new NativePoint((int)transparentTop.X, (int)transparentTop.Y));
            if (!baseline && (topHit == source.Handle || topHit == blurSource?.Handle))
                throw new InvalidOperationException("The transparent glass host above the Dock intercepts desktop clicks.");
            dockResizes = backdropResizes = visibilityChanges = 0;
            double width = dock.Width;
            object? committed = baseline ? null : Property(appearance, "Committed");
            for (int step = 17; step <= 48; step++)
            {
                slider.Value = step;
                await Task.Delay(16);
                CheckCentered(dock);
                if (!baseline && !Equals(Property(appearance, "Committed"), committed))
                    throw new InvalidOperationException("Preview changes altered the committed work area dimensions.");
            }
            for (int step = 47; step >= 16; step--)
            {
                slider.Value = step;
                await Task.Delay(16);
                CheckCentered(dock);
            }
            await Task.Delay(100);
            if (!baseline && (dockResizes != 0 || backdropResizes != 0 || visibilityChanges != 0 || dock.Width != width))
                throw new InvalidOperationException($"Drag recreated native geometry: Dock={dockResizes}, backdrop={backdropResizes}, visibility={visibilityChanges}.");
            ((DispatcherTimer)Get(settings, "_saveTimer")!).Stop();
            // Several slider events in one UI turn must render the latest value.
            slider.Value = 22; slider.Value = 34; slider.Value = 42;
            await Task.Delay(100);
            var current = Property(appearance, "Current")!;
            var prepared = Get(dock, "_preparedLayout")!;
            if ((double)Property(current, "IconSize")! != 42 ||
                (double)Property(Property(prepared, "Appearance")!, "IconSize")! != 42)
                throw new InvalidOperationException("The rendered layout lost the latest preview value.");
            Call(settings, "Flush");
            await Task.Delay(100);
            if (JsonDocument.Parse(File.ReadAllText(preferences)).RootElement.GetProperty("iconSize").GetDouble() != 42)
                throw new InvalidOperationException("The final slider value was not saved.");
            if (!baseline && (double)Property(Property(appearance, "Committed")!, "IconSize")! != 42)
                throw new InvalidOperationException("Saving did not commit the final work area dimensions.");
            var report = new { Passed = true, Baseline = baseline, DockResizes = dockResizes,
                BackdropResizes = backdropResizes, VisibilityChanges = visibilityChanges, LatestValue = 42,
                Checks = baseline ? new[] { "Captured native window changes during the original slider preview" } :
                    new[] { "Dragging across the full icon size range keeps the Dock centered",
                    "Dock and backdrop HWNDs keep stable sizes during preview", "The latest preview value renders and persists",
                    "Preview preserves the committed work area until settings are saved",
                    "Transparent space beside the Dock allows clicks to pass through",
                    "Transparent space above the Dock allows clicks to pass through",
                    "Auto-save while appearance settings are visible leaves the dock and desktop geometry unchanged",
                    "Leaving appearance settings saves pending values and updates the desktop reservation" } };
            string json = JsonSerializer.Serialize(report, new JsonSerializerOptions { WriteIndented = true });
            Console.WriteLine(json);
            if (output is not null && !output.StartsWith("--")) File.WriteAllText(output, json);
        }
        finally
        {
            source?.RemoveHook(dockHook);
            blurSource?.RemoveHook(blurHook);
            dock.Close();
        }
    }

    private static void CheckCentered(DockWindow dock)
    {
        var backdrop = (FrameworkElement)Get(dock, "Backdrop")!;
        if (Math.Abs(Canvas.GetLeft(backdrop) + backdrop.Width / 2 - dock.Width / 2) > 0.1)
            throw new InvalidOperationException("The preview moved away from the window center.");
    }
    private static FieldInfo Field(object target, string name) => target.GetType().GetField(name, Members)!;
    private static object? Get(object target, string name) => Field(target, name).GetValue(target);
    private static object? Property(object target, string name) => target.GetType().GetProperty(name, Members)!.GetValue(target);
    private static object? Call(object target, string method) => target.GetType().GetMethod(method, Members)!.Invoke(target, null);
    private static object WorkArea() => Product.GetType("Pudding.NativeWindows")!
        .GetMethod("WorkArea", BindingFlags.Static | BindingFlags.NonPublic)!.Invoke(null, null)!;
    [StructLayout(LayoutKind.Sequential)] private readonly record struct NativePoint(int X, int Y);
    [StructLayout(LayoutKind.Sequential)] private readonly record struct NativeRect(int Left, int Top, int Right, int Bottom);
    [DllImport("user32.dll")] private static extern nint WindowFromPoint(NativePoint point);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern nint FindWindowW(string name, string? title);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(nint window);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(nint window, out NativeRect rect);
}
