using System.IO.MemoryMappedFiles;
using System.Threading;
using System.Windows;
using System.Windows.Controls.Primitives;

namespace Pudding;

public partial class App : Application
{
    private Mutex? _instance, _legacyInstance;
    private bool _ownsInstance, _ownsLegacy;
    private EventWaitHandle? _activation;
    private RegisteredWaitHandle? _activationWait;
    private MemoryMappedFile? _navigation;
    private PuddingTray? _tray;
    private PuddingWindow? _window;
    internal PuddingRuntime Runtime { get; private set; } = null!;
    internal bool IsExiting { get; private set; }

    protected override void OnStartup(StartupEventArgs e)
    {
        if (e.Args is ["--self-test", var testOutput])
        { Shutdown(PuddingSelfTests.Run(testOutput)); return; }
        if (e.Args is ["--lighting-check", var lightingOutput])
        { base.OnStartup(e); _ = CheckLightingAsync(lightingOutput); return; }
        if (e.Args is ["--lighting-verify", var verifyOutput])
        { base.OnStartup(e); _ = CheckLightingAsync(verifyOutput, true); return; }

        _instance = new Mutex(true, "Local\\Pudding.App", out _ownsInstance);
        if (!_ownsInstance)
        {
            try
            {
                using var navigation = MemoryMappedFile.OpenExisting("Local\\Pudding.Navigation");
                using var view = navigation.CreateViewAccessor();
                view.Write(0, e.Args.Contains("--quit") ? -1 : (int)(e.Args.Contains("--lighting") ? PuddingFeature.Lighting : PuddingFeature.Home));
                using var signal = EventWaitHandle.OpenExisting("Local\\Pudding.Activate");
                signal.Set();
            }
            catch (Exception error) when (error is System.IO.IOException or WaitHandleCannotBeOpenedException)
            { MessageBox.Show("Pudding 正在启动，请稍后再打开。", "Pudding"); }
            Shutdown(); return;
        }
        if (e.Args.Contains("--quit")) { Shutdown(); return; }
        // Also exclude older Dock-only builds during the transition.
        _legacyInstance = new Mutex(true, "Local\\Pudding.Dock", out _ownsLegacy);
        if (!_ownsLegacy)
        { MessageBox.Show("请先退出正在运行的旧版 Pudding，再打开这个版本。", "Pudding"); Shutdown(); return; }

        base.OnStartup(e);
        Resources[SystemParameters.MenuPopupAnimationKey] = PopupAnimation.None;
        _navigation = MemoryMappedFile.CreateOrOpen("Local\\Pudding.Navigation", 4);
        _activation = new EventWaitHandle(false, EventResetMode.AutoReset, "Local\\Pudding.Activate");
        _activationWait = ThreadPool.RegisterWaitForSingleObject(_activation, (_, _) => Dispatcher.BeginInvoke(() =>
        {
            if (IsExiting) return;
            using var view = _navigation.CreateViewAccessor();
            int value = view.ReadInt32(0);
            if (value == -1) { RequestExit(); return; }
            ShowFeature(Enum.IsDefined(typeof(PuddingFeature), value) ? (PuddingFeature)value : PuddingFeature.Home);
        }), null, Timeout.Infinite, false);
        Runtime = new();
        _tray = new(() => ShowFeature(PuddingFeature.Home), RequestExit,
            () => Runtime.SetDockEnabled(!Runtime.DockEnabled), () => Runtime.DockEnabled);
        Runtime.Start();
        if (!e.Args.Contains("--background")) ShowFeature(e.Args.Contains("--lighting") ? PuddingFeature.Lighting : PuddingFeature.Home);
    }

    private async Task CheckLightingAsync(string output, bool verify = false) => Shutdown(await Lighting.LightingDiagnostics.RunAsync(output, verify));

    internal void ShowFeature(PuddingFeature feature)
    {
        if (IsExiting) return;
        if (_window is null)
        {
            var window = new PuddingWindow(Runtime, feature);
            _window = window;
            MainWindow = window;
            window.Closed += (_, _) =>
            {
                if (ReferenceEquals(_window, window))
                {
                    _window = null; MainWindow = null;
                }
            };
            window.Show();
        }
        else
        {
            _window.Navigate(feature);
            if (_window.WindowState == WindowState.Minimized) _window.WindowState = WindowState.Normal;
            _window.Activate();
        }
    }

    internal void RequestExit()
    {
        if (IsExiting) return;
        IsExiting = true;
        try
        {
            _window?.Flush();
            Runtime.Dispose();
        }
        catch (System.IO.IOException) { }
        finally
        {
            _tray?.Dispose(); _tray = null;
            _window?.Close();
            Shutdown();
        }
    }

    protected override void OnExit(ExitEventArgs e)
    {
        _activationWait?.Unregister(null);
        _activation?.Dispose(); _navigation?.Dispose();
        Runtime?.Dispose();
        _tray?.Dispose();
        Lighting.LightingSession.DisposeShared();
        if (_ownsLegacy) _legacyInstance?.ReleaseMutex();
        if (_ownsInstance) _instance?.ReleaseMutex();
        _legacyInstance?.Dispose(); _instance?.Dispose();
        base.OnExit(e);
    }
}
