using System.Windows.Threading;

namespace Pudding;

internal enum PuddingFeature { Home, Dock, Lighting }

// Owns the Dock lifetime so closing the settings window leaves the Dock running.
internal sealed class PuddingRuntime : IDisposable
{
    private readonly PuddingPreferencesFile _preferences;
    private readonly WindowsTaskbar _taskbar = new();
    private bool _stoppingDock;
    private bool _disposed;
    internal bool TaskbarHidden { get; private set; }
    internal DockWindow? Dock { get; private set; }
    internal bool DockEnabled => Dock is not null;
    internal bool ShowNotificationBell => _preferences.Current.ShowNotificationBell;
    internal PuddingThemeMode Theme => _preferences.Current.Theme;
    internal string? SaveError { get; private set; }
    internal event Action? Changed;

    internal PuddingRuntime(PuddingPreferencesFile? preferences = null)
    {
        _preferences = preferences ?? new();
        var dispatcher = Dispatcher.CurrentDispatcher;
        _taskbar.GuardExited += () => dispatcher.BeginInvoke(DispatcherPriority.Background, () =>
        {
            if (!_disposed && TaskbarHidden && !_taskbar.IsHidden)
                HandleTaskbarRestored();
        });
    }

    internal void Start()
    {
        PuddingTheme.Apply(_preferences.Current.Theme);
        PuddingTheme.StartWatchingSystem();
        if (_preferences.Current.DockEnabled)
            SetDockEnabled(true, _preferences.Current.HideWindowsTaskbar);
        else
            Save();
    }

    internal void SetDockEnabled(bool enabled) => SetDockEnabled(enabled, hideTaskbarOnStart: false);

    private void SetDockEnabled(bool enabled, bool hideTaskbarOnStart)
    {
        if (enabled == DockEnabled) return;
        if (enabled)
        {
            var dock = new DockWindow { ShowWallpaperEngine = _preferences.Current.ShowWallpaperEngine };
            dock.SetNotificationBellVisible(ShowNotificationBell);
            dock.ConfigureQuickControls(_preferences.Current.QuickControls, SaveQuickControls);
            Dock = dock;
            dock.Closed += (_, _) =>
            {
                if (ReferenceEquals(Dock, dock)) Dock = null;
                if (!_stoppingDock)
                {
                    SetTaskbarHidden(false);
                    Save();
                    Changed?.Invoke();
                }
            };
            dock.ShowPrepared(hideTaskbarOnStart ? HideTaskbarForStartup : null);
        }
        else
        {
            SetTaskbarHidden(false);
            _stoppingDock = true;
            try { Dock?.Close(); Dock = null; }
            finally { _stoppingDock = false; }
        }
        if (!hideTaskbarOnStart)
            Save();
        Changed?.Invoke();

        void HideTaskbarForStartup() => SetTaskbarHidden(true);
    }

    internal void SetTaskbarHidden(bool hide)
    {
        if (hide == TaskbarHidden || hide && !DockEnabled)
            return;
        if (hide)
        {
            if (!_taskbar.Hide())
            {
                SaveError = $"未能隐藏任务栏。请确认恢复快捷键 {WindowsTaskbar.RecoveryShortcut} 可用。";
                Changed?.Invoke();
                return;
            }
            TaskbarHidden = true;
            Dock?.SetShellTaskbarHidden(true);
            Save();
            Changed?.Invoke();
            return;
        }

        _taskbar.Restore();
        if (!_taskbar.IsHidden)
            HandleTaskbarRestored();
    }

    private void HandleTaskbarRestored()
    {
        _taskbar.Restore();
        TaskbarHidden = false;
        Dock?.SetShellTaskbarHidden(false);
        Save();
        Changed?.Invoke();
    }

    internal void HideWallpaperEngine()
    {
        try
        {
            _preferences.Save(_preferences.Current with { ShowWallpaperEngine = false });
            if (Dock is { } dock)
                dock.HideAutomaticWallpaperIcon();
        }
        catch (Exception error) when (error is System.IO.IOException or UnauthorizedAccessException)
        {
            SaveError = "未能保存常驻应用设置。";
            Changed?.Invoke();
        }
    }

    internal void SetNotificationBellVisible(bool visible)
    {
        try
        {
            _preferences.Save(_preferences.Current with { ShowNotificationBell = visible });
            Dock?.SetNotificationBellVisible(visible);
            SaveError = null;
        }
        catch (Exception error) when (error is System.IO.IOException or UnauthorizedAccessException)
        { SaveError = "未能保存通知图标设置。"; }
        Changed?.Invoke();
    }

    internal void SetTheme(PuddingThemeMode mode)
    {
        try
        {
            _preferences.Save(_preferences.Current with { Theme = mode });
            PuddingTheme.Apply(mode);
            SaveError = null;
        }
        catch (Exception error) when (error is System.IO.IOException or UnauthorizedAccessException)
        { SaveError = "未能保存主题设置。"; }
        Changed?.Invoke();
    }

    private bool SaveQuickControls(QuickControlModules modules)
    {
        try
        {
            _preferences.Save(_preferences.Current with { QuickControls = modules });
            return true;
        }
        catch (Exception error) when (error is System.IO.IOException or UnauthorizedAccessException) { return false; }
    }

    private void Save()
    {
        try
        {
            var next = _preferences.Current with { DockEnabled = DockEnabled, HideWindowsTaskbar = TaskbarHidden };
            if (next != _preferences.Current) _preferences.Save(next);
            SaveError = null;
        }
        catch (Exception error) when (error is System.IO.IOException or UnauthorizedAccessException)
        { SaveError = "无法保存设置：" + error.Message; }
    }

    public void Dispose()
    {
        if (_disposed)
            return;
        _disposed = true;
        PuddingTheme.StopWatchingSystem();
        Save();
        _taskbar.Dispose();
        _stoppingDock = true;
        Dock?.Close();
        Dock = null;
    }
}
