using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;

namespace Pudding;

internal enum PopupRevealDirection
{
    Up,
    Right
}

internal sealed class DockMenu : ContextMenu
{
    private readonly MenuBackdrop _backdrop;

    internal DockMenu(SolidColorBrush? tint = null)
    {
        _backdrop = new MenuBackdrop(tint, PopupRevealDirection.Up);
        Opened += (_, _) =>
        {
            ApplyTemplate();
            if (Template?.FindName("MenuSurface", this) is Border surface)
                _backdrop.Open(surface);
        };
        Closed += (_, _) => _backdrop.Close();
    }

    internal void CloseAnimated(bool immediate = false)
    {
        if (!IsOpen)
            return;
        if (immediate)
        {
            IsOpen = false;
            return;
        }
        _backdrop.BeginClose(() => IsOpen = false);
    }

    internal static void UseSubmenuBackdrop(MenuItem item)
    {
        var backdrop = new MenuBackdrop(direction: PopupRevealDirection.Right);
        item.SubmenuOpened += (_, _) =>
        {
            if (item.Template?.FindName("SubmenuSurface", item) is Border surface)
                backdrop.Open(surface);
        };
        item.SubmenuClosed += (_, _) => backdrop.Close();
    }
}

internal sealed class MenuBackdrop(SolidColorBrush? tint = null, PopupRevealDirection direction = PopupRevealDirection.Up)
{
    internal const double OpenDurationMs = 190;
    internal const double CloseDurationMs = 135;
    internal const double OpenOffsetUp = 10;
    internal const double OpenOffsetRight = 8;
    internal const double CloseOffsetUp = 8;
    internal const double CloseOffsetRight = 6;
    internal const double OpenStartScale = 0.96;
    internal const double CloseEndScale = 0.965;
    private static readonly Brush HitSurface = MakeHitSurface();
    private Border? _surface;
    private DockBackdrop? _glass;
    private ScaleTransform? _motionScale;
    private TranslateTransform? _motionTranslate;
    private TimeSpan? _motionStarted;
    private Action? _onClosed;
    private double _fromScale = 1;
    private double _fromOffset;
    private double _fromOpacity = 1;
    private bool _animating;
    private bool _closing;
    private bool _opened;

    internal bool IsAnimating => _animating;
    internal bool IsClosing => _closing;

    internal static double EaseOutCubic(double t)
    {
        double u = 1 - Math.Clamp(t, 0, 1);
        return 1 - u * u * u;
    }

    internal static double EaseOutQuad(double t)
    {
        double u = 1 - Math.Clamp(t, 0, 1);
        return 1 - u * u;
    }

    internal void Open(Border surface)
    {
        if (_opened)
            Close();

        _opened = true;
        _closing = false;
        _onClosed = null;
        _surface = surface;
        surface.ClearValue(UIElement.IsHitTestVisibleProperty);
        _glass = DockBackdrop.TryCreate();
        if (_glass is not null)
        {
            ApplyTint();
            if (tint is not null)
                tint.Changed += OnTintChanged;
        }
        surface.LayoutUpdated += OnSurfaceLayout;
        StartOpen(surface);
        surface.Dispatcher.InvokeAsync(PlaceGlass, DispatcherPriority.Render);
    }

    internal void BeginClose(Action onClosed)
    {
        if (!_opened || _surface is not { } surface || !SystemParameters.ClientAreaAnimation)
        {
            Close();
            onClosed();
            return;
        }

        if (_closing)
        {
            _onClosed = onClosed;
            return;
        }

        _fromScale = _motionScale?.ScaleX ?? 1;
        _fromOffset = direction == PopupRevealDirection.Right
            ? _motionTranslate?.X ?? 0
            : _motionTranslate?.Y ?? 0;
        _fromOpacity = surface.Opacity;

        StopMotionLoop();
        _closing = true;
        _onClosed = onClosed;
        surface.IsHitTestVisible = false;
        EnsureMotionTransform(surface, _fromScale, _fromOffset);
        _motionStarted = null;
        _animating = true;
        CompositionTarget.Rendering += OnMotionFrame;
    }

    private void StartOpen(Border surface)
    {
        if (!SystemParameters.ClientAreaAnimation)
        {
            surface.ClearValue(UIElement.OpacityProperty);
            _glass?.SetOpacity(1f);
            return;
        }

        double startOffset = direction == PopupRevealDirection.Right ? -OpenOffsetRight : OpenOffsetUp;
        EnsureMotionTransform(surface, OpenStartScale, startOffset);
        surface.Opacity = 0;
        _glass?.SetOpacity(0f);
        _motionStarted = null;
        _animating = true;
        CompositionTarget.Rendering += OnMotionFrame;
    }

    private void EnsureMotionTransform(Border surface, double scale, double offset)
    {
        surface.RenderTransformOrigin = direction == PopupRevealDirection.Right
            ? new Point(0, 0.5)
            : new Point(0.5, 1);
        _motionScale = new ScaleTransform(scale, scale);
        _motionTranslate = direction == PopupRevealDirection.Right
            ? new TranslateTransform(offset, 0)
            : new TranslateTransform(0, offset);
        var transform = new TransformGroup();
        transform.Children.Add(_motionScale);
        transform.Children.Add(_motionTranslate);
        surface.RenderTransform = transform;
    }

    private void OnMotionFrame(object? sender, EventArgs e)
    {
        if (!_animating || _surface is not { } surface || e is not RenderingEventArgs frame)
            return;

        _motionStarted ??= frame.RenderingTime;
        double duration = _closing ? CloseDurationMs : OpenDurationMs;
        double progress = Math.Clamp((frame.RenderingTime - _motionStarted.Value).TotalMilliseconds / duration, 0, 1);
        if (progress >= 1)
        {
            if (_closing)
            {
                var callback = _onClosed;
                Close();
                callback?.Invoke();
            }
            else
            {
                FinishMotion();
                PlaceGlass();
            }
            return;
        }

        if (_closing)
        {
            double eased = EaseOutQuad(progress);
            double scale = _fromScale + (CloseEndScale - _fromScale) * eased;
            double targetOffset = direction == PopupRevealDirection.Right ? -CloseOffsetRight : CloseOffsetUp;
            double offset = _fromOffset + (targetOffset - _fromOffset) * eased;
            double opacity = _fromOpacity * (1 - eased);
            ApplyMotion(surface, scale, offset, opacity);
        }
        else
        {
            double eased = EaseOutCubic(progress);
            double scale = OpenStartScale + (1 - OpenStartScale) * eased;
            double startOffset = direction == PopupRevealDirection.Right ? -OpenOffsetRight : OpenOffsetUp;
            double offset = startOffset * (1 - eased);
            double opacity = EaseOutCubic(Math.Min(1, progress / 0.72));
            ApplyMotion(surface, scale, offset, opacity);
        }
        PlaceGlass();
    }

    private void ApplyMotion(Border surface, double scale, double offset, double opacity)
    {
        if (_motionScale is not null)
        {
            _motionScale.ScaleX = scale;
            _motionScale.ScaleY = scale;
        }
        if (_motionTranslate is not null)
        {
            if (direction == PopupRevealDirection.Right)
                _motionTranslate.X = offset;
            else
                _motionTranslate.Y = offset;
        }
        surface.Opacity = opacity;
        _glass?.SetOpacity((float)opacity);
    }

    private void StopMotionLoop()
    {
        if (_animating)
        {
            CompositionTarget.Rendering -= OnMotionFrame;
            _animating = false;
        }
        _motionStarted = null;
    }

    private void FinishMotion()
    {
        StopMotionLoop();
        _closing = false;
        _onClosed = null;
        _motionScale = null;
        _motionTranslate = null;
        if (_surface is { } surface)
        {
            surface.ClearValue(UIElement.RenderTransformProperty);
            surface.ClearValue(UIElement.RenderTransformOriginProperty);
            surface.ClearValue(UIElement.OpacityProperty);
            surface.ClearValue(UIElement.IsHitTestVisibleProperty);
        }
        _glass?.SetOpacity(1f);
    }

    private void OnSurfaceLayout(object? sender, EventArgs e) => PlaceGlass();
    private void OnTintChanged(object? sender, EventArgs e) => ApplyTint();

    private void ApplyTint()
    {
        var color = tint?.Color ?? PuddingTheme.MenuGlassTint();
        _glass?.SetTint(color.A, color.R, color.G, color.B);
    }

    private void PlaceGlass()
    {
        if (_glass is null || _surface is not { IsVisible: true, ActualWidth: > 0, ActualHeight: > 0 } surface ||
            PresentationSource.FromVisual(surface) is not HwndSource { IsDisposed: false } popup)
            return;

        Point a = surface.PointToScreen(new Point());
        Point b = surface.PointToScreen(new Point(surface.ActualWidth, surface.ActualHeight));
        int left = (int)Math.Round(a.X);
        int top = (int)Math.Round(a.Y);
        int right = (int)Math.Round(b.X);
        int bottom = (int)Math.Round(b.Y);
        NativeWindows.ScreenRect? bounds = NativeWindows.GetWindowRect(popup.Handle, out var rect) ? rect : null;
        if (bounds is { } clip)
        {
            left = Math.Clamp(left, clip.Left, clip.Right);
            right = Math.Clamp(right, clip.Left, clip.Right);
            top = Math.Clamp(top, clip.Top, clip.Bottom);
            bottom = Math.Clamp(bottom, clip.Top, clip.Bottom);
        }
        int radius = (int)Math.Round(surface.CornerRadius.TopLeft * VisualTreeHelper.GetDpi(surface).DpiScaleX);
        _glass.Place(popup.Handle, left, top, right - left, bottom - top, radius, bounds);
        if (!ReferenceEquals(surface.Background, HitSurface))
            surface.SetCurrentValue(Border.BackgroundProperty, HitSurface);
    }

    internal void Close()
    {
        FinishMotion();
        _opened = false;
        if (_glass is not null && tint is not null)
            tint.Changed -= OnTintChanged;
        if (_surface is not null)
        {
            _surface.LayoutUpdated -= OnSurfaceLayout;
            _surface.ClearValue(Border.BackgroundProperty);
            _surface = null;
        }
        _glass?.Dispose();
        _glass = null;
    }

    private static Brush MakeHitSurface()
    {
        var brush = new SolidColorBrush(Color.FromArgb(1, 35, 30, 35));
        brush.Freeze();
        return brush;
    }
}
