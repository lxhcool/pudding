using System.Windows.Controls;
using System.Windows.Media;

namespace Pudding;

public partial class DockWindow
{
    private const double EntranceDurationMs = 280;
    private readonly TranslateTransform _entranceOffset = new();
    private TimeSpan? _entranceStarted;
    private double _entranceDistance;

    private void StartEntrance()
    {
        // Slide the content within the positioned host. The AppBar reservation
        // and both native windows stay put as the icons and glass rise together.
        _entranceDistance = Height - Canvas.GetTop(Backdrop);
        _entranceOffset.Y = _entranceDistance;
        Surface.IsHitTestVisible = false;
        CompositionTarget.Rendering += AnimateEntrance;
    }

    private void AnimateEntrance(object? sender, EventArgs e)
    {
        if (e is not RenderingEventArgs frame)
            return;

        _entranceStarted ??= frame.RenderingTime;
        double remaining = 1 - (frame.RenderingTime - _entranceStarted.Value).TotalMilliseconds / EntranceDurationMs;
        if (remaining <= 0)
            StopEntrance();
        else
            _entranceOffset.Y = _entranceDistance * remaining * remaining * remaining;

        UpdateBackdrop();
    }

    private void StopEntrance()
    {
        CompositionTarget.Rendering -= AnimateEntrance;
        _entranceStarted = null;
        _entranceOffset.Y = 0;
        Surface.IsHitTestVisible = true;
    }
}
