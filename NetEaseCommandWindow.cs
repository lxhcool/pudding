using System.Runtime.InteropServices;

namespace Pudding;

internal sealed class NetEaseCommandWindow(nint window, uint processId)
{
    private const int ExtendedStyle = -20;
    private const int Layered = 0x00080000, NoActivate = 0x08000000, Transparent = 0x00000020;
    private const uint UseAlpha = 2;
    private const uint KeepSizePositionAndFocus = 0x0213;
    private readonly nint _foreground = NativeWindows.GetForegroundWindow();
    private readonly nint _above = GetWindow(window, 3); // GW_HWNDPREV
    private readonly bool _visible = IsWindowVisible(window);
    private readonly bool _minimized = IsIconic(window);
    private int _originalStyle;
    private uint _colorKey, _layerFlags;
    private byte _alpha;
    private bool _masked;

    private bool IsSameWindow => GetWindowThreadProcessId(window, out uint owner) != 0 && owner == processId;
    private bool PlayerHasFocus => GetWindowThreadProcessId(NativeWindows.GetForegroundWindow(), out uint owner) != 0 && owner == processId;

    internal bool Begin()
    {
        if (!IsSameWindow)
            return false;
        if (_foreground == window && _visible && !_minimized)
            return true;
        _originalStyle = GetWindowLongW(window, ExtendedStyle);
        if ((_originalStyle & Layered) != 0 && !GetLayeredWindowAttributes(window, out _colorKey, out _alpha, out _layerFlags))
            return false;

        int style = _originalStyle | Layered | NoActivate | Transparent;
        SetWindowLongW(window, ExtendedStyle, style);
        if (GetWindowLongW(window, ExtendedStyle) == style && SetLayeredWindowAttributes(window, 0, 0, UseAlpha))
            return _masked = true;

        SetWindowLongW(window, ExtendedStyle, _originalStyle);
        return false;
    }

    internal void PreservePresentation()
    {
        if (!_masked || !IsSameWindow)
            return;
        if (!_visible && IsWindowVisible(window))
            ShowWindowAsync(window, 0);
        else if (_minimized && !IsIconic(window))
            ShowWindowAsync(window, PlayerHasFocus ? 6 : 7);
        if (PlayerHasFocus && IsWindowVisible(_foreground) &&
            GetWindowThreadProcessId(_foreground, out uint owner) != 0 && owner != processId)
            SetForegroundWindow(_foreground);
    }

    internal async Task RestoreAsync()
    {
        if (!_masked || !IsSameWindow)
            return;
        try
        {
            // Keep the window transparent until its queued visibility and stacking changes have applied.
            if (_visible && !_minimized && PlayerHasFocus)
            {
                ShowWindowAsync(window, 0);
                for (int i = 0; i < 15 && IsSameWindow && IsWindowVisible(window); i++)
                    await Task.Delay(15).ConfigureAwait(false);
                if (IsSameWindow)
                    ShowWindowAsync(window, 4);
            }
            int settled = 0;
            for (int i = 0; i < 20 && IsSameWindow; i++)
            {
                PreservePresentation();
                settled = IsWindowVisible(window) == _visible && (!_visible || IsIconic(window) == _minimized) && !PlayerHasFocus
                    ? settled + 1 : 0;
                if (settled >= 2)
                    break;
                await Task.Delay(15).ConfigureAwait(false);
            }
            if (_visible && !_minimized && IsSameWindow)
            {
                nint above = IsWindowVisible(_above) ? _above : _foreground;
                if (above != window && IsWindowVisible(above))
                    SetWindowPos(window, above, 0, 0, 0, 0, KeepSizePositionAndFocus);
            }
        }
        finally
        {
            if (IsSameWindow)
            {
                if ((_originalStyle & Layered) != 0)
                    SetLayeredWindowAttributes(window, _colorKey, _alpha, _layerFlags);
                SetWindowLongW(window, ExtendedStyle, _originalStyle);
            }
        }
    }

    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(nint window, out uint processId);
    [DllImport("user32.dll")] private static extern nint GetWindow(nint window, uint command);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(nint window);
    [DllImport("user32.dll")] private static extern bool IsIconic(nint window);
    [DllImport("user32.dll")] private static extern int GetWindowLongW(nint window, int index);
    [DllImport("user32.dll")] private static extern int SetWindowLongW(nint window, int index, int style);
    [DllImport("user32.dll")] private static extern bool GetLayeredWindowAttributes(nint window, out uint key, out byte alpha, out uint flags);
    [DllImport("user32.dll")] private static extern bool SetLayeredWindowAttributes(nint window, uint key, byte alpha, uint flags);
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(nint window);
    [DllImport("user32.dll")] private static extern bool ShowWindowAsync(nint window, int command);
    [DllImport("user32.dll")] private static extern bool SetWindowPos(nint window, nint after, int x, int y, int width, int height, uint flags);
}
