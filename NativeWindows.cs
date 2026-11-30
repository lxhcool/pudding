using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace Pudding;

internal sealed record OpenWindow(nint Handle, string Title, string? AppId, string? ImagePath, uint ProcessId)
{
    internal uint OwnerProcessId { get; init; } = ProcessId;
}

internal static partial class NativeWindows
{
    private const int ExStyle = -20;
    private const int ExToolWindow = 0x80;
    private const int ExAppWindow = 0x40000;
    private const uint QueryLimitedInformation = 0x1000;
    private static readonly PropertyKey AppIdKey = new(new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), 5);

    internal static IReadOnlyList<OpenWindow> Snapshot()
    {
        var windows = new List<OpenWindow>();
        var processes = new Dictionary<uint, (string? AppId, string? ImagePath)>();
        nint shell = GetShellWindow();

        EnumWindows((window, _) =>
        {
            if (!IsWindowVisible(window) || window == shell)
                return true;

            int style = GetWindowLongW(window, ExStyle);
            if ((style & ExToolWindow) != 0 || ((style & ExAppWindow) == 0 && GetWindow(window, 4) != 0))
                return true;

            if (DwmGetWindowAttribute(window, 14, out uint cloaked, sizeof(uint)) == 0 && cloaked != 0)
                return true;

            GetWindowThreadProcessId(window, out uint pid);
            if (pid == Environment.ProcessId || pid == 0)
                return true;

            var buffer = new StringBuilder(1024);
            if (GetWindowTextW(window, buffer, buffer.Capacity) == 0)
                return true;
            string title = buffer.ToString();
            buffer.Clear();
            GetClassNameW(window, buffer, buffer.Capacity);
            string windowClass = buffer.ToString();
            if (windowClass is "Progman" or "WorkerW" or "Shell_TrayWnd" or "Shell_SecondaryTrayWnd")
                return true;

            uint ownerProcessId = pid;
            string? appId = ReadWindowAppId(window);
            if (windowClass == "ApplicationFrameWindow")
            {
                uint childProcess = FindPackagedChild(window, pid);
                if (childProcess != 0)
                    pid = childProcess;
                else if (appId is null)
                    return true;
            }

            var process = GetProcess(pid);
            windows.Add(new OpenWindow(window, title, appId ?? process.AppId, process.ImagePath, pid)
                { OwnerProcessId = ownerProcessId });
            return true;
        }, 0);
        return windows;

        (string? AppId, string? ImagePath) GetProcess(uint pid)
        {
            if (processes.TryGetValue(pid, out var information))
                return information;

            using SafeProcessHandle process = OpenProcess(QueryLimitedInformation, false, pid);
            if (!process.IsInvalid)
            {
                var identifier = new StringBuilder(512);
                uint idLength = (uint)identifier.Capacity;
                information = (
                    GetApplicationUserModelId(process, ref idLength, identifier) == 0 ? identifier.ToString() : null,
                    ReadProcessImagePath(process));
            }

            processes.Add(pid, information);
            return information;
        }

        uint FindPackagedChild(nint window, uint frameProcess)
        {
            uint result = 0;
            EnumChildWindows(window, (child, _) =>
            {
                GetWindowThreadProcessId(child, out uint childProcess);
                if (childProcess == 0 || childProcess == frameProcess || GetProcess(childProcess).AppId is null)
                    return true;

                result = childProcess;
                return false;
            }, 0);
            return result;
        }
    }

    internal static bool SwitchTo(nint window, bool minimize)
    {
        if (!IsWindow(window))
            return false;

        if (minimize)
            return ShowWindowAsync(window, 6);

        if (IsIconic(window))
            ShowWindowAsync(window, 9);
        else if (!IsWindowVisible(window))
            ShowWindowAsync(window, 5);

        return SetForegroundWindow(window) || GetForegroundWindow() == window;
    }

    internal static bool RequestClose(nint window) =>
        !IsWindow(window) || PostMessageW(window, 0x0010, 0, 0); // WM_CLOSE

    internal static bool RequestClose(OpenWindow window) =>
        IsSameWindow(window) && RequestClose(window.Handle);

    internal static bool IsSameWindow(OpenWindow window) =>
        GetWindowThreadProcessId(window.Handle, out uint owner) != 0 && owner == window.OwnerProcessId;

    internal static bool OpenStartMenu()
    {
        const uint systemCommand = 0x0112;
        const int startMenu = 0xF130;
        nint desktop = GetShellWindow();
        return desktop != 0 && PostMessageW(desktop, systemCommand, startMenu, 0);
    }

    internal static bool SendWindowsShortcut(ushort key) => SendShortcut(0x5B, 0x0001, key);

    internal static bool SendContextMenuShortcut() => SendShortcut(0xA0, 0, 0x79); // Left Shift + F10.

    internal static bool SendTaskManagerShortcut()
    {
        const ushort control = 0xA2, shift = 0xA0, escape = 0x1B;
        const uint keyUp = 2;
        if (GetAsyncKeyState(0x11) < 0 || GetAsyncKeyState(0x10) < 0 || GetAsyncKeyState(0x12) < 0 ||
            GetAsyncKeyState(0x5B) < 0 || GetAsyncKeyState(0x5C) < 0)
            return false;

        // Let Windows open Task Manager so it gets its own process group.
        Input[] press = [Input.Key(control, 0), Input.Key(shift, 0), Input.Key(escape, 0)];
        Input[] release = [Input.Key(control, keyUp), Input.Key(shift, keyUp), Input.Key(escape, keyUp)];
        Input[] sequence = [.. press, .. release.Reverse()];
        int size = Marshal.SizeOf<Input>();
        uint sent = SendInput((uint)sequence.Length, sequence, size);
        if (sent == sequence.Length)
            return true;

        int down = (int)Math.Min(sent, (uint)press.Length);
        int up = Math.Max(0, (int)sent - press.Length);
        if (down > up)
            SendInput((uint)(down - up), release.Take(down - up).Reverse().ToArray(), size);
        return false;
    }

    internal static bool SendImeShift(nint foreground)
    {
        if (foreground == 0 || GetForegroundWindow() != foreground ||
            GetAsyncKeyState(0x10) < 0 || GetAsyncKeyState(0x11) < 0 || GetAsyncKeyState(0x12) < 0 ||
            GetAsyncKeyState(0x5B) < 0 || GetAsyncKeyState(0x5C) < 0)
            return false;

        const ushort leftShiftScanCode = 0x2A;
        const uint keyUp = 0x0002;
        Input release = Input.ScanKey(leftShiftScanCode, keyUp);
        int size = Marshal.SizeOf<Input>();
        uint sent = SendInput(2, [Input.ScanKey(leftShiftScanCode, 0), release], size);
        if (sent == 1)
            SendInput(1, [release], size);
        return sent == 2;
    }

    private static bool SendShortcut(ushort modifier, uint modifierFlags, ushort key)
    {
        const uint keyUp = 0x0002;
        Input modifierUp = Input.Key(modifier, modifierFlags | keyUp);
        Input releaseKey = Input.Key(key, keyUp);
        Input[] shortcut = [Input.Key(modifier, modifierFlags), Input.Key(key, 0), releaseKey, modifierUp];
        int size = Marshal.SizeOf<Input>();
        uint sent = SendInput((uint)shortcut.Length, shortcut, size);
        if (sent == shortcut.Length)
            return true;

        // Release any keys Windows accepted if the sequence was interrupted.
        if (sent == 2)
            SendInput(2, [releaseKey, modifierUp], size);
        else if (sent != 0)
            SendInput(1, [modifierUp], size);
        return false;
    }

    internal static bool RequestSleep()
    {
        const uint queryAndAdjustPrivileges = 0x0028;
        if (!OpenProcessToken(GetCurrentProcess(), queryAndAdjustPrivileges, out var token))
            return false;

        using (token)
        {
            if (!LookupPrivilegeValueW(null, "SeShutdownPrivilege", out long privilege))
                return false;

            const uint enabled = 2;
            var requested = new TokenPrivileges { Count = 1, Privilege = privilege, Attributes = enabled };
            if (!AdjustTokenPrivileges(token, false, in requested, Marshal.SizeOf<TokenPrivileges>(),
                    out var previous, out _) || Marshal.GetLastPInvokeError() != 0)
                return false;

            try
            {
                return SetSuspendState(0, 0, 0);
            }
            finally
            {
                RestoreTokenPrivileges(token, false, in previous, 0, 0, 0);
            }
        }
    }

    internal static bool IsPuddingWindow(nint window)
    {
        GetWindowThreadProcessId(window, out uint process);
        return process == Environment.ProcessId;
    }

    internal static bool IsMinimized(nint window) => IsIconic(window);

    internal static nint RootOwner(nint window) => window == 0 ? 0 : GetAncestor(window, 3);

    internal static bool IsStartMenuWindow(nint window)
    {
        string? imageName = ReadWindowExecutableName(window);
        return string.Equals(imageName, "StartMenuExperienceHost.exe", StringComparison.OrdinalIgnoreCase)
            || string.Equals(imageName, "SearchHost.exe", StringComparison.OrdinalIgnoreCase);
    }

    private static string? ReadWindowExecutableName(nint window)
    {
        if (GetWindowThreadProcessId(window, out uint pid) == 0)
            return null;

        using SafeProcessHandle process = OpenProcess(QueryLimitedInformation, false, pid);
        return process.IsInvalid ? null : Path.GetFileName(ReadProcessImagePath(process));
    }

    private static string? ReadProcessImagePath(SafeProcessHandle process)
    {
        var path = new StringBuilder(1024);
        uint length = (uint)path.Capacity;
        if (QueryFullProcessImageNameW(process, 0, path, ref length))
            return path.ToString();
        if (Marshal.GetLastPInvokeError() != 122)
            return null;

        path.EnsureCapacity(32768);
        length = (uint)path.Capacity;
        return QueryFullProcessImageNameW(process, 0, path, ref length) ? path.ToString() : null;
    }

    internal static nint WindowIcon(nint window)
    {
        if (SendMessageTimeoutW(window, 0x7F, 1, 0, 2, 50, out nint icon) != 0 && icon != 0)
            return icon;

        return nint.Size == 8 ? GetClassLongPtrW(window, -14) : (nint)GetClassLongW(window, -14);
    }

    internal static DisplayArea PrimaryDisplay()
    {
        nint monitor = MonitorFromPoint(default, 1);
        var info = new MonitorInfo { Size = Marshal.SizeOf<MonitorInfo>() };
        if (GetMonitorInfoW(monitor, ref info))
            return new DisplayArea(monitor, info.Monitor, info.Work);

        var screen = new ScreenRect { Right = GetSystemMetrics(0), Bottom = GetSystemMetrics(1) };
        return new DisplayArea(monitor, screen, screen);
    }

    internal static ScreenRect WorkArea() => PrimaryDisplay().Work;

    internal static bool IsPrimaryFullscreen(DisplayArea display, nint shellFullscreenWindow)
    {
        nint foreground = GetForegroundWindow();
        if (foreground == 0 || foreground == GetShellWindow() || IsIconic(foreground))
            return false;

        GetWindowThreadProcessId(foreground, out uint pid);
        if (pid == Environment.ProcessId)
            return false;

        const uint extendedFrameBounds = 9;
        bool sameDisplay = foreground == shellFullscreenWindow && MonitorFromWindow(foreground, 2) == display.Handle;
        if (!sameDisplay)
        {
            if (DwmGetWindowAttribute(foreground, extendedFrameBounds, out ScreenRect bounds,
                    (uint)Marshal.SizeOf<ScreenRect>()) != 0 && !GetWindowRect(foreground, out bounds))
                return false;
            if (!CoversDisplay(bounds, display.Screen))
                return false;
        }

        var className = new StringBuilder(128);
        GetClassNameW(foreground, className, className.Capacity);
        return className.ToString() is not ("Progman" or "WorkerW" or "Shell_TrayWnd" or "Shell_SecondaryTrayWnd");
    }

    internal static bool CoversDisplay(ScreenRect window, ScreenRect screen)
    {
        const int tolerance = 2;
        return screen.Width > 0 && screen.Height > 0 &&
            window.Left <= screen.Left + tolerance && window.Top <= screen.Top + tolerance &&
            window.Right >= screen.Right - tolerance && window.Bottom >= screen.Bottom - tolerance;
    }

    internal static void PositionDock(nint handle, ScreenRect workArea, int bottomGap)
    {
        if (!GetWindowRect(handle, out ScreenRect window))
            return;

        int left = workArea.Left + (workArea.Width - window.Width) / 2;
        int top = workArea.Bottom - window.Height - bottomGap;
        if (window.Left != left || window.Top != top)
            TryMoveWindow(handle, left, top);
    }

    internal static bool TryMoveWindow(nint window, int left, int top) =>
        SetWindowPos(window, 0, left, top, 0, 0, 0x0015); // Keep the size, stacking order and activation.

    private static string? ReadWindowAppId(nint window)
    {
        Guid iid = typeof(IPropertyStore).GUID;
        int result = SHGetPropertyStoreForWindow(window, ref iid, out IPropertyStore? store);
        if (result < 0 || store is null)
            return null;

        try
        {
            PropertyKey key = AppIdKey;
            if (store.GetValue(ref key, out PropertyValue value) < 0)
                return null;
            try
            {
                return value.Type == 31 ? Marshal.PtrToStringUni(value.Pointer) : null;
            }
            finally
            {
                PropVariantClear(ref value);
            }
        }
        finally
        {
            Marshal.ReleaseComObject(store);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct ScreenRect
    {
        public int Left, Top, Right, Bottom;
        public readonly int Width => Right - Left;
        public readonly int Height => Bottom - Top;
    }

    internal readonly record struct DisplayArea(nint Handle, ScreenRect Screen, ScreenRect Work);

    internal sealed class WindowEventObserver : IDisposable
    {
        private readonly WinEventCallback _callback;
        private readonly nint[] _hooks;
        internal bool Active => _hooks.All(hook => hook != 0);

        internal WindowEventObserver(Action<nint> onForegroundChanged, Action<nint, bool> onVisibilityChanged)
        {
            const uint foregroundEvent = 3;
            const uint minimizeStart = 0x0016, minimizeEnd = 0x0017;
            const uint destroyed = 0x8001, shown = 0x8002, hidden = 0x8003;
            const uint cloaked = 0x8017, uncloaked = 0x8018;
            _callback = (_, eventType, window, objectId, childId, _, _) =>
            {
                if (window == 0 || objectId != 0 || childId != 0)
                    return;
                if (eventType == foregroundEvent)
                    onForegroundChanged(window);
                else if (eventType is minimizeStart or minimizeEnd)
                    onVisibilityChanged(window, true);
                else if (eventType is shown or uncloaked)
                {
                    int style = GetWindowLongW(window, ExStyle);
                    if (GetAncestor(window, 2) == window && (style & ExToolWindow) == 0 &&
                        ((style & ExAppWindow) != 0 || GetWindow(window, 4) == 0) && window != GetShellWindow())
                        onVisibilityChanged(window, true);
                }
                else
                    onVisibilityChanged(window, false);
            };
            const uint skipOwnProcess = 2;
            _hooks =
            [
                SetWinEventHook(foregroundEvent, foregroundEvent, 0, _callback, 0, 0, 0),
                SetWinEventHook(minimizeStart, minimizeEnd, 0, _callback, 0, 0, 0),
                SetWinEventHook(destroyed, hidden, 0, _callback, 0, 0, skipOwnProcess),
                SetWinEventHook(cloaked, uncloaked, 0, _callback, 0, 0, skipOwnProcess)
            ];
        }

        public void Dispose()
        {
            for (int i = 0; i < _hooks.Length; i++)
            {
                if (_hooks[i] == 0)
                    continue;
                UnhookWinEvent(_hooks[i]);
                _hooks[i] = 0;
            }
            GC.KeepAlive(_callback);
        }
    }

    internal sealed class MouseDownObserver : IDisposable
    {
        private readonly MouseCallback _callback;
        private nint _hook;

        internal MouseDownObserver(Action<int, int> onDown)
        {
            _callback = (code, message, data) =>
            {
                if (code == 0 && message == 0x0201)
                {
                    var point = Marshal.PtrToStructure<Point>(data);
                    onDown(point.X, point.Y);
                }
                return CallNextHookEx(0, code, message, data);
            };
            _hook = SetWindowsHookExW(14, _callback, GetModuleHandleW(null), 0);
        }

        internal bool IsActive => _hook != 0;

        public void Dispose()
        {
            if (_hook != 0)
            {
                UnhookWindowsHookEx(_hook);
                _hook = 0;
            }
            GC.KeepAlive(_callback);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Point
    {
        public int X, Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct MonitorInfo
    {
        public int Size;
        public ScreenRect Monitor, Work;
        public uint Flags;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Input
    {
        public uint Type;
        public InputData Data;

        internal static Input Key(ushort virtualKey, uint flags) => new()
        {
            Type = 1, // INPUT_KEYBOARD
            Data = new InputData { Keyboard = new KeyboardInput { VirtualKey = virtualKey, Flags = flags } }
        };

        internal static Input ScanKey(ushort scanCode, uint flags) => new()
        {
            Type = 1,
            Data = new InputData { Keyboard = new KeyboardInput { ScanCode = scanCode, Flags = flags | 0x0008 } }
        };
    }

    [StructLayout(LayoutKind.Explicit)]
    private struct InputData
    {
        [FieldOffset(0)] public KeyboardInput Keyboard;
        [FieldOffset(0)] public MouseInput Mouse;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct KeyboardInput
    {
        public ushort VirtualKey, ScanCode;
        public uint Flags, Time;
        public nuint ExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct MouseInput
    {
        public int X, Y;
        public uint MouseData, Flags, Time;
        public nuint ExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    private struct TokenPrivileges
    {
        public uint Count;
        public long Privilege;
        public uint Attributes;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct PropertyKey(Guid format, uint id)
    {
        public Guid Format = format;
        public uint Id = id;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct PropertyValue
    {
        public ushort Type, Reserved1, Reserved2, Reserved3;
        public nint Pointer, Extra;
    }

    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPropertyStore
    {
        [PreserveSig] int GetCount(out uint count);
        [PreserveSig] int GetAt(uint index, out PropertyKey key);
        [PreserveSig] int GetValue(ref PropertyKey key, out PropertyValue value);
    }

    private delegate bool WindowCallback(nint window, nint parameter);
    private delegate nint MouseCallback(int code, nint message, nint data);

    [DllImport("user32.dll")]
    private static extern nint SetWindowsHookExW(int kind, MouseCallback callback, nint module, uint threadId);

    [DllImport("user32.dll")]
    private static extern bool UnhookWindowsHookEx(nint hook);

    [DllImport("user32.dll")]
    private static extern nint CallNextHookEx(nint hook, int code, nint message, nint data);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern nint GetModuleHandleW(string? module);
    private delegate void WinEventCallback(nint hook, uint eventType, nint window, int objectId,
        int childId, uint threadId, uint milliseconds);

    [DllImport("user32.dll")]
    private static extern nint SetWinEventHook(uint minEvent, uint maxEvent, nint library,
        WinEventCallback callback, uint processId, uint threadId, uint flags);

    [DllImport("user32.dll")]
    private static extern bool UnhookWinEvent(nint hook);

    [DllImport("user32.dll")]
    private static extern bool EnumWindows(WindowCallback callback, nint parameter);

    [DllImport("user32.dll")]
    private static extern bool EnumChildWindows(nint parent, WindowCallback callback, nint parameter);

    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(nint window);

    [DllImport("user32.dll")]
    private static extern bool IsWindow(nint window);

    [DllImport("user32.dll")]
    private static extern nint GetShellWindow();

    [DllImport("user32.dll")]
    private static extern bool PostMessageW(nint window, uint message, nint wParam, nint lParam);

    [DllImport("user32.dll")]
    private static extern uint SendInput(uint count, [In] Input[] inputs, int size);

    [DllImport("user32.dll")]
    private static extern short GetAsyncKeyState(int key);

    [DllImport("kernel32.dll")]
    private static extern nint GetCurrentProcess();

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool OpenProcessToken(nint process, uint access, out SafeAccessTokenHandle token);

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
    private static extern bool LookupPrivilegeValueW(string? system, string name, out long luid);

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool AdjustTokenPrivileges(SafeAccessTokenHandle token, bool disableAll,
        in TokenPrivileges state, int size, out TokenPrivileges previous, out int returnedSize);

    [DllImport("advapi32.dll", EntryPoint = "AdjustTokenPrivileges")]
    private static extern bool RestoreTokenPrivileges(SafeAccessTokenHandle token, bool disableAll,
        in TokenPrivileges state, int size, nint previous, nint returnedSize);

    [DllImport("powrprof.dll")]
    [return: MarshalAs(UnmanagedType.U1)]
    private static extern bool SetSuspendState(byte hibernate, byte force, byte disableWakeEvents);

    [DllImport("user32.dll")]
    private static extern nint GetWindow(nint window, uint command);

    [DllImport("user32.dll")]
    private static extern int GetWindowLongW(nint window, int index);

    [DllImport("user32.dll")]
    private static extern nint SendMessageTimeoutW(nint window, uint message, nint wParam, nint lParam,
        uint flags, uint timeout, out nint result);

    [DllImport("user32.dll")]
    private static extern nint GetClassLongPtrW(nint window, int index);

    [DllImport("user32.dll")]
    private static extern uint GetClassLongW(nint window, int index);

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(nint window, out uint pid);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int GetWindowTextW(nint window, StringBuilder text, int maxCount);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int GetClassNameW(nint window, StringBuilder text, int maxCount);

    [DllImport("dwmapi.dll")]
    private static extern int DwmGetWindowAttribute(nint window, uint attribute, out uint value, uint size);

    [DllImport("dwmapi.dll")]
    private static extern int DwmGetWindowAttribute(nint window, uint attribute, out ScreenRect value, uint size);

    [DllImport("shell32.dll")]
    private static extern int SHGetPropertyStoreForWindow(nint window, ref Guid iid, out IPropertyStore? store);

    [DllImport("ole32.dll")]
    private static extern int PropVariantClear(ref PropertyValue value);

    [DllImport("kernel32.dll")]
    private static extern SafeProcessHandle OpenProcess(uint access, bool inherit, uint pid);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
    private static extern bool QueryFullProcessImageNameW(SafeProcessHandle process, uint flags, StringBuilder name, ref uint length);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int GetApplicationUserModelId(SafeProcessHandle process, ref uint length, StringBuilder appId);

    [DllImport("user32.dll")]
    internal static extern nint GetForegroundWindow();

    [DllImport("user32.dll")]
    private static extern bool SetForegroundWindow(nint window);

    [DllImport("user32.dll")]
    private static extern bool IsIconic(nint window);

    [DllImport("user32.dll")]
    private static extern bool ShowWindowAsync(nint window, int command);

    [DllImport("user32.dll")]
    private static extern nint MonitorFromPoint(Point point, uint flags);

    [DllImport("user32.dll")]
    private static extern nint GetAncestor(nint window, uint flags);

    [DllImport("user32.dll")]
    private static extern nint MonitorFromWindow(nint window, uint flags);

    [DllImport("user32.dll")]
    private static extern bool GetMonitorInfoW(nint monitor, ref MonitorInfo info);

    [DllImport("user32.dll")]
    private static extern int GetSystemMetrics(int index);

    [DllImport("user32.dll")]
    internal static extern bool GetWindowRect(nint window, out ScreenRect rect);

    [DllImport("user32.dll")]
    private static extern bool SetWindowPos(nint window, nint after, int x, int y, int cx, int cy, uint flags);
}
