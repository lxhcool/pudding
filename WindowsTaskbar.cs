using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;

namespace Pudding;

internal sealed class WindowsTaskbar : IDisposable
{
    private const string RestoreEvent = @"Local\Pudding.Taskbar.Restore";
    private const string ReadyEventPrefix = @"Local\Pudding.Taskbar.Ready.";
    internal const string RecoveryShortcut = "Ctrl + Alt + Shift + F10";
    private Process? _guard;
    private bool _guardReady;

    internal bool IsHidden => _guard is { HasExited: false };
    internal event Action? GuardExited;

    internal bool Hide()
    {
        if (IsHidden)
            return true;

        Restore();
        string readyName = ReadyEventPrefix + Guid.NewGuid().ToString("N");
        using var ready = new EventWaitHandle(false, EventResetMode.ManualReset, readyName);
        try
        {
            var launch = new ProcessStartInfo(Environment.ProcessPath!) { UseShellExecute = false, CreateNoWindow = true };
            if (string.Equals(Path.GetFileNameWithoutExtension(launch.FileName), "dotnet", StringComparison.OrdinalIgnoreCase))
                launch.ArgumentList.Add(Assembly.GetExecutingAssembly().Location);
            launch.ArgumentList.Add("--taskbar-guard");
            launch.ArgumentList.Add(Environment.ProcessId.ToString(System.Globalization.CultureInfo.InvariantCulture));
            launch.ArgumentList.Add(readyName);
            _guard = Process.Start(launch);
            for (int attempt = 0; attempt < 30 && _guard is { HasExited: false }; attempt++)
                if (ready.WaitOne(60) && !_guard.HasExited)
                {
                    _guard.Exited += OnGuardExited;
                    _guard.EnableRaisingEvents = true;
                    return _guardReady = true;
                }
        }
        catch (Exception error) when (error is Win32Exception or InvalidOperationException or UnauthorizedAccessException) { }
        Restore();
        return false;
    }

    internal void Restore()
    {
        if (_guard is null)
            return;
        if (!_guard.HasExited)
        {
            SignalRestore();
            if (!_guard.WaitForExit(1500))
                return;
        }
        bool recoverAfterFailure = _guardReady && _guard.ExitCode != 0;
        _guard.Exited -= OnGuardExited;
        _guard.Dispose();
        _guard = null;
        _guardReady = false;
        if (recoverAfterFailure)
            Recover();
    }

    private void OnGuardExited(object? sender, EventArgs args) => GuardExited?.Invoke();

    internal static bool SignalRestore()
    {
        if (!EventWaitHandle.TryOpenExisting(RestoreEvent, out var restore))
            return false;
        using (restore)
            return restore.Set();
    }

    internal static void Recover()
    {
        if (!SignalRestore())
            foreach (var bar in ShellBars())
                SetVisibility(bar.Window, visible: true);
    }

    internal static int Guard(int parentId, string readyName)
    {
        if (!readyName.StartsWith(ReadyEventPrefix, StringComparison.Ordinal) ||
            !Guid.TryParseExact(readyName.AsSpan(ReadyEventPrefix.Length), "N", out _))
            return 1;

        try
        {
            using var current = Process.GetCurrentProcess();
            using var parent = Process.GetProcessById(parentId);
            if (parent.SessionId != current.SessionId ||
                !string.Equals(parent.MainModule?.FileName, Environment.ProcessPath, StringComparison.OrdinalIgnoreCase))
                return 1;

            using var ready = EventWaitHandle.OpenExisting(readyName);
            using var restore = new EventWaitHandle(false, EventResetMode.ManualReset, RestoreEvent, out bool created);
            if (!created || parent.HasExited)
                return 1;

            PeekMessageW(out _, 0, 0, 0, 0); // Create the thread's message queue before binding its hotkey.
            const int recoveryHotkey = 1;
            if (!RegisterHotKey(0, recoveryHotkey, 0x4007, 0x79))
                return 1;

            var hidden = new HiddenTaskbarWindows(SetVisibility);
            var className = new StringBuilder(32);
            bool taskbarShown = false;
            const uint objectShown = 0x8002;
            WinEventCallback windowShown = (_, _, window, objectId, childId, _, _) =>
            {
                if (objectId == 0 && childId == 0 && window != 0 && IsTaskbarClass(window, className))
                    taskbarShown = true;
            };
            nint events = SetWinEventHook(objectShown, objectShown, 0, windowShown, 0, 0, 0);
            int result = 0;
            bool restored;
            try
            {
                if (restore.WaitOne(0) || parent.HasExited || !hidden.Hide(ShellBars()))
                    return 1;
                ready.Set();
                nint[] handles = [restore.SafeWaitHandle.DangerousGetHandle(), parent.SafeHandle.DangerousGetHandle()];
                const uint allInput = 0x04FF, inputAvailable = 4, timeout = 258, failed = uint.MaxValue;
                const uint hotkeyMessage = 0x0312, quitMessage = 0x0012, removeMessage = 1;
                bool restoreRequested = false;
                while (!restoreRequested)
                {
                    // The WinEvent hook handles Explorer changes promptly. A slow fallback
                    // covers missed notifications without redrawing or occupying the UI thread.
                    uint wake = MsgWaitForMultipleObjectsEx(2, handles, 2000, allInput, inputAvailable);
                    if (wake < 2)
                        break;
                    if (wake == failed)
                    {
                        result = 1;
                        break;
                    }
                    while (PeekMessageW(out var message, 0, 0, 0, removeMessage))
                        if (message.Id == quitMessage || message.Id == hotkeyMessage && message.WParam == recoveryHotkey)
                        {
                            restoreRequested = true;
                            break;
                        }
                    if ((taskbarShown || wake == timeout) && !restoreRequested && !restore.WaitOne(0) && !parent.HasExited)
                        hidden.Hide(ShellBars());
                    taskbarShown = false;
                }
            }
            finally
            {
                if (events != 0)
                    UnhookWinEvent(events);
                restored = hidden.Restore(ShellBars());
                for (int retry = 0; retry < 4 && !restored; retry++)
                {
                    Thread.Sleep(50);
                    restored = hidden.Restore(ShellBars());
                }
                GC.KeepAlive(windowShown);
                UnregisterHotKey(0, recoveryHotkey);
            }
            return restored ? result : 2;
        }
        catch (Exception error) when (error is ArgumentException or Win32Exception or InvalidOperationException or
            UnauthorizedAccessException or WaitHandleCannotBeOpenedException) { return 1; }
    }

    private static IReadOnlyList<ShellBar> ShellBars()
    {
        var bars = new List<ShellBar>(2);
        GetWindowThreadProcessId(GetShellWindow(), out uint explorer);
        if (explorer == 0)
            return bars;

        var name = new StringBuilder(32);
        EnumWindows((window, _) =>
        {
            if (GetWindowThreadProcessId(window, out uint owner) != 0 && owner == explorer &&
                IsTaskbarClass(window, name))
                bars.Add(new ShellBar(window, owner, IsWindowVisible(window)));
            return true;
        }, 0);
        return bars;
    }

    private static bool IsTaskbarClass(nint window, StringBuilder name) =>
        GetClassNameW(window, name, name.Capacity) > 0 && name.ToString() is "Shell_TrayWnd" or "Shell_SecondaryTrayWnd";

    private static bool SetVisibility(nint window, bool visible)
    {
        const uint keepPositionSizeOrderAndFocus = 0x17;
        const uint show = 0x40, hide = 0x80;
        return (IsWindowVisible(window) == visible ||
            SetWindowPos(window, 0, 0, 0, 0, 0, keepPositionSizeOrderAndFocus | (visible ? show : hide))) &&
            IsWindowVisible(window) == visible;
    }

    public void Dispose() => Restore();

    internal readonly record struct ShellBar(nint Window, uint Owner, bool Visible);

    internal sealed class HiddenTaskbarWindows(Func<nint, bool, bool> setVisibility)
    {
        private readonly HashSet<(nint Window, uint Owner)> _hidden = [];

        internal bool Hide(IReadOnlyList<ShellBar> current)
        {
            bool allHidden = current.Count > 0;
            foreach (var bar in current.Where(bar => bar.Visible))
            {
                if (setVisibility(bar.Window, false))
                    _hidden.Add((bar.Window, bar.Owner));
                else
                    allHidden = false;
            }
            return allHidden;
        }

        internal bool Restore(IReadOnlyList<ShellBar> current)
        {
            bool restored = true;
            foreach (var bar in current)
                if (_hidden.Contains((bar.Window, bar.Owner)))
                    restored &= setVisibility(bar.Window, true);
            return restored;
        }
    }

    private delegate bool EnumWindowCallback(nint window, nint parameter);
    private delegate void WinEventCallback(nint hook, uint eventType, nint window, int objectId, int childId, uint threadId, uint time);
    [StructLayout(LayoutKind.Sequential)]
    private struct Message
    {
        internal nint Window;
        internal uint Id;
        internal nuint WParam;
        internal nint LParam;
        internal uint Time;
        internal int X, Y;
        internal uint Private;
    }

    [DllImport("user32.dll")] private static extern bool PeekMessageW(out Message message, nint window, uint first, uint last, uint remove);
    [DllImport("user32.dll")] private static extern uint MsgWaitForMultipleObjectsEx(uint count, nint[] handles, uint timeout, uint wakeMask, uint flags);
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumWindowCallback callback, nint parameter);
    [DllImport("user32.dll")] private static extern nint GetShellWindow();
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(nint window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int GetClassNameW(nint window, StringBuilder name, int size);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(nint window);
    [DllImport("user32.dll")] private static extern bool SetWindowPos(nint window, nint after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] private static extern bool RegisterHotKey(nint window, int id, uint modifiers, uint key);
    [DllImport("user32.dll")] private static extern bool UnregisterHotKey(nint window, int id);
    [DllImport("user32.dll")] private static extern nint SetWinEventHook(uint firstEvent, uint lastEvent, nint module,
        WinEventCallback callback, uint processId, uint threadId, uint flags);
    [DllImport("user32.dll")] private static extern bool UnhookWinEvent(nint hook);
}
