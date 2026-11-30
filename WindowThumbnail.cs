using System.Runtime.InteropServices;

namespace Pudding;

internal sealed class WindowThumbnail : IDisposable
{
    private nint _handle;
    private readonly ThumbnailSize _sourceSize;
    private NativeWindows.ScreenRect? _destination;
    private byte _opacity = 255;

    private WindowThumbnail(nint handle, ThumbnailSize sourceSize) => (_handle, _sourceSize) = (handle, sourceSize);

    internal static WindowThumbnail? Register(nint destination, OpenWindow window)
    {
        if (!NativeWindows.IsSameWindow(window) || DwmRegisterThumbnail(destination, window.Handle, out nint handle) < 0)
            return null;

        if (DwmQueryThumbnailSourceSize(handle, out var size) >= 0 && size.Width > 0 && size.Height > 0)
            return new WindowThumbnail(handle, size);

        DwmUnregisterThumbnail(handle);
        return null;
    }

    internal bool Place(NativeWindows.ScreenRect slot, byte opacity = 255)
    {
        if (_handle == 0 || slot.Width <= 0 || slot.Height <= 0)
            return false;
        if (_destination is { } previous && previous.Equals(slot) && _opacity == opacity)
            return true;

        double scale = Math.Min((double)slot.Width / _sourceSize.Width, (double)slot.Height / _sourceSize.Height);
        int width = Math.Max(1, (int)Math.Round(_sourceSize.Width * scale));
        int height = Math.Max(1, (int)Math.Round(_sourceSize.Height * scale));
        int x = slot.Left + (slot.Width - width) / 2;
        int y = slot.Top + (slot.Height - height) / 2;
        var properties = new ThumbnailProperties
        {
            Flags = 0x0001 | 0x0004 | 0x0008, // Destination rectangle, opacity, and visibility.
            Destination = new NativeWindows.ScreenRect { Left = x, Top = y, Right = x + width, Bottom = y + height },
            Opacity = opacity,
            Visible = 1
        };
        if (DwmUpdateThumbnailProperties(_handle, in properties) < 0)
            return false;

        _destination = slot;
        _opacity = opacity;
        return true;
    }

    public void Dispose()
    {
        if (_handle == 0)
            return;
        DwmUnregisterThumbnail(_handle);
        _handle = 0;
    }

    [StructLayout(LayoutKind.Sequential)]
    private readonly record struct ThumbnailSize(int Width, int Height);

    [StructLayout(LayoutKind.Sequential)]
    private struct ThumbnailProperties
    {
        internal uint Flags;
        internal NativeWindows.ScreenRect Destination, Source;
        internal byte Opacity;
        internal int Visible, SourceClientAreaOnly;
    }

    [DllImport("dwmapi.dll")]
    private static extern int DwmRegisterThumbnail(nint destination, nint source, out nint thumbnail);

    [DllImport("dwmapi.dll")]
    private static extern int DwmQueryThumbnailSourceSize(nint thumbnail, out ThumbnailSize size);

    [DllImport("dwmapi.dll")]
    private static extern int DwmUpdateThumbnailProperties(nint thumbnail, in ThumbnailProperties properties);

    [DllImport("dwmapi.dll")]
    private static extern int DwmUnregisterThumbnail(nint thumbnail);
}
