using System.Numerics;
using System.Runtime.InteropServices;
using System.Windows.Interop;
using Windows.System;
using Windows.UI.Composition;
using Windows.UI.Composition.Desktop;
using WinRT;
using Colors = System.Windows.Media.Colors;

namespace Pudding;

internal sealed class DockBackdrop : IDisposable
{
    private readonly HwndSource _window;
    private readonly Compositor _compositor;
    private readonly DesktopWindowTarget _target;
    private readonly ContainerVisual _root;
    private readonly CompositionRoundedRectangleGeometry _outline;
    private readonly CompositionColorBrush _tint;
    private static DispatcherQueueController? _dispatcherQueue;
    private (int Width, int Height, int Radius) _shape;
    private Vector3 _offset;
    private (nint Above, int X, int Y, int Width, int Height)? _placement;
    private (int X, int Y, int Width, int Height)? _windowRegion;

    private DockBackdrop(HwndSource window, Compositor compositor, DesktopWindowTarget target)
    {
        _window = window;
        _compositor = compositor;
        _target = target;
        _root = _compositor.CreateContainerVisual();
        _outline = _compositor.CreateRoundedRectangleGeometry();
        _root.Clip = _compositor.CreateGeometricClip(_outline);

        var backdrop = _compositor.CreateSpriteVisual();
        backdrop.RelativeSizeAdjustment = Vector2.One;
        backdrop.Brush = _compositor.CreateHostBackdropBrush();
        _root.Children.InsertAtBottom(backdrop);

        var tint = _compositor.CreateSpriteVisual();
        tint.RelativeSizeAdjustment = Vector2.One;
        _tint = _compositor.CreateColorBrush();
        tint.Brush = _tint;
        _root.Children.InsertAtTop(tint);
        _target.Root = _root;
    }

    internal static DockBackdrop? TryCreate()
    {
        if (!OperatingSystem.IsWindowsVersionAtLeast(10, 0, 22621))
            return null;

        const int popup = unchecked((int)0x80000000);
        const int transparentToolWindow = 0x080000A0;
        var window = new HwndSource(new HwndSourceParameters("Pudding backdrop", 1, 1)
        {
            WindowStyle = popup,
            ExtendedWindowStyle = transparentToolWindow,
            HwndSourceHook = BackgroundWindowMessage
        });

        Compositor? compositor = null;
        DesktopWindowTarget? target = null;
        try
        {
            EnsureDispatcherQueue();
            var margins = new Margins(-1, -1, -1, -1);
            if (DwmExtendFrameIntoClientArea(window.Handle, in margins) < 0 ||
                !SetAttribute(window.Handle, 17, 1)) // DWMWA_USE_HOSTBACKDROPBRUSH
            {
                window.Dispose();
                return null;
            }
            SetAttribute(window.Handle, 33, 1); // The visual is clipped to the Dock's radius.
            SetAttribute(window.Handle, 34, 0xFFFFFFFE); // No DWM border.
            window.CompositionTarget.BackgroundColor = Colors.Transparent;
            compositor = new Compositor();
            target = CreateTarget(compositor, window.Handle);
            return new DockBackdrop(window, compositor, target);
        }
        catch (COMException)
        {
            target?.Dispose();
            compositor?.Dispose();
            window.Dispose();
            return null;
        }
    }

    internal void SetTint(byte alpha, byte red, byte green, byte blue) =>
        _tint.Color = new Windows.UI.Color { A = alpha, R = red, G = green, B = blue };

    internal void SetOpacity(float opacity)
    {
        float clamped = Math.Clamp(opacity, 0f, 1f);
        if (Math.Abs(_root.Opacity - clamped) > 0.001f)
            _root.Opacity = clamped;
    }

    internal void Place(nint above, int x, int y, int width, int height, int radius, NativeWindows.ScreenRect? windowBounds = null)
    {
        if (width <= 0 || height <= 0)
        {
            Hide();
            return;
        }

        var shape = (width, height, radius);
        if (_shape != shape)
        {
            _root.Size = new Vector2(width, height);
            _outline.Size = _root.Size;
            _outline.CornerRadius = new Vector2(Math.Min(radius, Math.Min(width, height) / 2f));
            _shape = shape;
        }

        var bounds = windowBounds ?? new NativeWindows.ScreenRect { Left = x, Top = y, Right = x + width, Bottom = y + height };
        var offsetX = x - bounds.Left;
        var offsetY = y - bounds.Top;
        var offset = new Vector3(offsetX, offsetY, 0);
        if (_offset != offset)
        {
            _root.Offset = offset;
            _offset = offset;
        }
        if (windowBounds.HasValue && !ClipToGlass(offsetX, offsetY, width, height))
        {
            Hide();
            return;
        }
        var placement = (above, bounds.Left, bounds.Top, bounds.Width, bounds.Height);
        if (_placement != placement)
        {
            const uint showWithoutActivating = 0x0050;
            if (SetWindowPos(_window.Handle, above, bounds.Left, bounds.Top, bounds.Width, bounds.Height, showWithoutActivating))
                _placement = placement;
        }
    }

    private bool ClipToGlass(int x, int y, int width, int height)
    {
        var bounds = (x, y, width, height);
        if (_windowRegion == bounds)
            return true;

        // The HWND stays stable during resize. Its unused area must let clicks
        // reach windows in other processes, which HTTRANSPARENT can't do.
        var region = CreateRectRgn(x, y, x + width, y + height);
        if (region == 0)
            return false;

        if (SetWindowRgn(_window.Handle, region, true) == 0)
        {
            DeleteObject(region);
            return false;
        }

        _windowRegion = bounds;
        return true;
    }

    internal void Hide()
    {
        if (_placement is null)
            return;

        const uint hideWithoutMovingOrActivating = 0x0097;
        SetWindowPos(_window.Handle, 0, 0, 0, 0, 0, hideWithoutMovingOrActivating);
        _placement = null;
    }

    public void Dispose()
    {
        _target.Root = null;
        _target.Dispose();
        _window.Dispose();
        _compositor.Dispose();
    }

    private static nint BackgroundWindowMessage(nint window, int message, nint wParam, nint lParam, ref bool handled)
    {
        if (message != 0x0084)
            return 0;

        handled = true;
        return -1; // HTTRANSPARENT
    }

    private static bool SetAttribute(nint window, uint attribute, uint value) =>
        DwmSetWindowAttribute(window, attribute, in value, sizeof(uint)) >= 0;

    private static void EnsureDispatcherQueue()
    {
        if (_dispatcherQueue is not null || DispatcherQueue.GetForCurrentThread() is not null)
            return;

        var options = new QueueOptions(Marshal.SizeOf<QueueOptions>(), 2, 2); // Current STA thread.
        Marshal.ThrowExceptionForHR(CreateDispatcherQueueController(options, out nint abi));
        try
        {
            _dispatcherQueue = MarshalInspectable<DispatcherQueueController>.FromAbi(abi);
        }
        finally
        {
            Marshal.Release(abi);
        }
    }

    private static DesktopWindowTarget CreateTarget(Compositor compositor, nint window)
    {
        var interop = compositor.As<ICompositorDesktopInterop>();
        interop.CreateDesktopWindowTarget(window, true, out nint abi);
        try
        {
            return MarshalInspectable<DesktopWindowTarget>.FromAbi(abi);
        }
        finally
        {
            Marshal.Release(abi);
        }
    }

    [ComImport, Guid("29E691FA-4567-4DCA-B319-D0F207EB6807"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface ICompositorDesktopInterop
    {
        void CreateDesktopWindowTarget(nint window, [MarshalAs(UnmanagedType.Bool)] bool topmost, out nint target);
    }

    [StructLayout(LayoutKind.Sequential)]
    private readonly record struct QueueOptions(int Size, int ThreadType, int ApartmentType);

    [StructLayout(LayoutKind.Sequential)]
    private readonly record struct Margins(int Left, int Right, int Top, int Bottom);

    [DllImport("dwmapi.dll")]
    private static extern int DwmExtendFrameIntoClientArea(nint window, in Margins margins);

    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(nint window, uint attribute, in uint value, uint size);

    [DllImport("coremessaging.dll")]
    private static extern int CreateDispatcherQueueController(QueueOptions options, out nint dispatcherQueueController);

    [DllImport("user32.dll")]
    private static extern bool SetWindowPos(nint window, nint after, int x, int y, int width, int height, uint flags);

    [DllImport("user32.dll")]
    private static extern int SetWindowRgn(nint window, nint region, [MarshalAs(UnmanagedType.Bool)] bool redraw);

    [DllImport("gdi32.dll")]
    private static extern nint CreateRectRgn(int left, int top, int right, int bottom);

    [DllImport("gdi32.dll")]
    private static extern bool DeleteObject(nint handle);
}
