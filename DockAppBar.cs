using System.Runtime.InteropServices;
using ScreenRect = Pudding.NativeWindows.ScreenRect;

namespace Pudding;

internal sealed class DockAppBar(nint window) : IDisposable
{
    private const uint BottomEdge = 3;

    internal static readonly uint NotificationMessage = RegisterWindowMessageW("Pudding.Dock.AppBar");
    internal static readonly uint TaskbarCreatedMessage = RegisterWindowMessageW("TaskbarCreated");

    private bool _registered;
    private (ScreenRect Screen, int Height)? _request;
    private ScreenRect? _position;

    internal ScreenRect? Reserve(ScreenRect screen, int height)
    {
        if (!_registered)
        {
            var registration = Data();
            registration.CallbackMessage = NotificationMessage;
            _registered = NotificationMessage != 0 && SHAppBarMessage(Message.New, ref registration) != 0;
            if (!_registered)
                return null;
        }

        if (_request is { } request && request.Height == height && request.Screen.Equals(screen))
            return _position;

        var position = Data();
        position.Edge = BottomEdge;
        position.Rect = screen;
        position.Rect.Top = screen.Bottom - height;
        SHAppBarMessage(Message.QueryPosition, ref position);

        // The shell negotiates the available edge, including taskbar auto-hide.
        position.Rect.Top = position.Rect.Bottom - height;
        _request = (screen, height);
        if (_position is not { } existing || !existing.Equals(position.Rect))
        {
            SHAppBarMessage(Message.SetPosition, ref position);
            _position = position.Rect;
        }

        return _position;
    }

    internal void Invalidate() => _request = null;

    internal void ExplorerRestarted()
    {
        _registered = false;
        _position = null;
        Invalidate();
    }

    internal void NotifyActivation(bool active)
    {
        if (!_registered)
            return;

        var data = Data();
        data.Parameter = active ? 1 : 0;
        SHAppBarMessage(Message.Activate, ref data);
    }

    internal void NotifyPositionChanged()
    {
        if (!_registered)
            return;

        var data = Data();
        SHAppBarMessage(Message.WindowPositionChanged, ref data);
    }

    public void Dispose()
    {
        if (_registered)
        {
            var data = Data();
            _registered = false;
            SHAppBarMessage(Message.Remove, ref data);
        }
    }

    private AppBarData Data() => new()
    {
        Size = (uint)Marshal.SizeOf<AppBarData>(),
        Window = window
    };

    private enum Message : uint
    {
        New,
        Remove,
        QueryPosition,
        SetPosition,
        Activate = 6,
        WindowPositionChanged = 9
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct AppBarData
    {
        public uint Size;
        public nint Window;
        public uint CallbackMessage, Edge;
        public ScreenRect Rect;
        public nint Parameter;
    }

    [DllImport("shell32.dll")]
    private static extern nuint SHAppBarMessage(Message message, ref AppBarData data);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern uint RegisterWindowMessageW(string name);
}
