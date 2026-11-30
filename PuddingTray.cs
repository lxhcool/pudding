using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Interop;
using System.Windows.Media.Imaging;
using System.Windows.Threading;

namespace Pudding;

// Native tray icon: no browser, WinForms host or recurring background timer.
internal sealed class PuddingTray : IDisposable
{
    private const int CallbackMessage = 0x8001;
    private readonly HwndSource _source;
    private readonly Action _open;
    private readonly Action _exit;
    private readonly Action _toggleDock;
    private readonly Func<bool> _dockEnabled;
    private readonly uint _taskbarCreated;
    private NotifyData _data;
    private readonly nint _icon;
    private bool _registered;
    private DispatcherTimer? _retryTimer;
    private int _retryCount;

    internal PuddingTray(Action open, Action exit, Action toggleDock, Func<bool> dockEnabled)
    {
        (_open, _exit, _toggleDock, _dockEnabled) = (open, exit, toggleDock, dockEnabled);
        _source = new HwndSource(new HwndSourceParameters("Pudding background") { WindowStyle = 0, Width = 0, Height = 0 });
        _source.AddHook(WindowMessage);
        _taskbarCreated = RegisterWindowMessage("TaskbarCreated");
        _icon = LoadTrayIcon();
        _data = new NotifyData
        {
            Size = Marshal.SizeOf<NotifyData>(), Window = _source.Handle, Id = 1, Flags = 7,
            Callback = CallbackMessage, Icon = _icon, Tip = "Pudding · 桌面美化", Info = "", Title = ""
        };
        if (!TryRegister())
        {
            _retryTimer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(500) };
            _retryTimer.Tick += (_, _) =>
            {
                if (TryRegister() || ++_retryCount >= 20)
                {
                    _retryTimer?.Stop();
                    _retryTimer = null;
                }
            };
            _retryTimer.Start();
        }
    }

    private bool TryRegister()
    {
        if (Shell_NotifyIcon(0, ref _data))
        {
            _registered = true;
            return true;
        }
        return false;
    }

    private static nint LoadTrayIcon()
    {
        const int size = 32;
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(PuddingIconArtwork.AtSize(size)));
        using var stream = new MemoryStream();
        encoder.Save(stream);
        var image = stream.ToArray();
        nint icon = CreateIconFromResourceEx(image, (uint)image.Length, true, 0x00030000, size, size, 0);
        return icon != 0 ? icon : LoadImage(0, Path.Combine(AppContext.BaseDirectory, "assets", "Pudding.ico"), 1, size, size, 0x10);
    }

    private nint WindowMessage(nint window, int message, nint wParam, nint lParam, ref bool handled)
    {
        if ((uint)message == _taskbarCreated)
            TryRegister();
        else if (message == CallbackMessage)
        {
            int mouseMessage = (int)(lParam.ToInt64() & 0xFFFF);
            if (mouseMessage == 0x0202) _open();
            else if (mouseMessage == 0x0205) ShowMenu();
            handled = true;
        }
        return 0;
    }

    private void ShowMenu()
    {
        nint menu = CreatePopupMenu();
        try
        {
            AppendMenu(menu, 0, 1, "打开 Pudding");
            AppendMenu(menu, _dockEnabled() ? 8u : 0u, 2, "启用 Dock");
            AppendMenu(menu, 0x800, 0, null);
            AppendMenu(menu, 0, 4, "退出 Pudding");
            GetCursorPos(out var point);
            SetForegroundWindow(_source.Handle);
            uint result = TrackPopupMenuEx(menu, 0x0102, point.X, point.Y, _source.Handle, 0);
            PostMessage(_source.Handle, 0, 0, 0);
            switch (result)
            {
                case 1: _open(); break;
                case 2: _toggleDock(); break;
                case 4: _exit(); break;
            }
        }
        finally { DestroyMenu(menu); }
    }

    public void Dispose()
    {
        _retryTimer?.Stop();
        _retryTimer = null;
        if (_registered)
            Shell_NotifyIcon(2, ref _data);
        _source.RemoveHook(WindowMessage);
        _source.Dispose();
        if (_icon != 0) DestroyIcon(_icon);
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct NotifyData
    {
        internal int Size;
        internal nint Window;
        internal uint Id, Flags;
        internal int Callback;
        internal nint Icon;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] internal string Tip;
        internal uint State, StateMask;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] internal string Info;
        internal uint Timeout;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] internal string Title;
        internal uint InfoFlags;
        internal Guid Guid;
        internal nint BalloonIcon;
    }
    [StructLayout(LayoutKind.Sequential)] private struct Point { internal int X, Y; }
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool Shell_NotifyIcon(uint message, ref NotifyData data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern uint RegisterWindowMessage(string name);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern nint LoadImage(nint instance, string path, uint type, int width, int height, uint flags);
    [DllImport("user32.dll")]
    private static extern nint CreateIconFromResourceEx(byte[] bits, uint size, [MarshalAs(UnmanagedType.Bool)] bool icon,
        uint version, int width, int height, uint flags);
    [DllImport("user32.dll")] private static extern bool DestroyIcon(nint icon);
    [DllImport("user32.dll")] private static extern nint CreatePopupMenu();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern bool AppendMenu(nint menu, uint flags, nuint id, string? text);
    [DllImport("user32.dll")] private static extern bool DestroyMenu(nint menu);
    [DllImport("user32.dll")] private static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(nint window);
    [DllImport("user32.dll")] private static extern uint TrackPopupMenuEx(nint menu, uint flags, int x, int y, nint window, nint parameters);
    [DllImport("user32.dll")] private static extern bool PostMessage(nint window, uint message, nint wParam, nint lParam);
}
