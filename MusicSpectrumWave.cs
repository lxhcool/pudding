using System.Windows;
using System.Windows.Media;

namespace Pudding;

internal sealed class MusicSpectrumWave : FrameworkElement
{
    private static readonly int[] BandEdges = [0, 2, 4, MusicSpectrum.BandCount];
    private static readonly Brush ProfileFill = CreateFill();
    private readonly double[] _levels = new double[BandEdges.Length - 1];
    private readonly double[] _renderedLevels = new double[BandEdges.Length - 1];
    private readonly StreamGeometry _shape = new();
    private bool _hasEnergy;

    internal void Update(ReadOnlySpan<float> bands)
    {
        bool changed = false;
        _hasEnergy = false;
        int bandLen = bands.Length;
        for (int i = 0; i < _levels.Length; i++)
        {
            int start = Math.Min(BandEdges[i], bandLen);
            int end = Math.Min(BandEdges[i + 1], bandLen);
            double target = 0;
            if (end > start)
            {
                double power = 0;
                foreach (float band in bands[start..end])
                    power += band * band;
                target = Math.Sqrt(power / (end - start));
            }
            double previous = _levels[i];
            double next = previous + (target - previous) * (target > previous ? 0.34 : 0.16);
            if (Math.Abs(target - next) < 0.005)
                next = target;
            _levels[i] = next;
            double rendered = next > 0.022 ? Math.Round(Math.Pow(next, 1.42) * 64) / 64 : 0;
            changed |= rendered != _renderedLevels[i];
            _renderedLevels[i] = rendered;
            _hasEnergy |= rendered > 0;
        }
        if (changed)
            UpdateShape();
    }

    internal void Clear()
    {
        Array.Clear(_levels);
        Array.Clear(_renderedLevels);
        _hasEnergy = false;
        _shape.Clear();
    }

    protected override void OnRender(DrawingContext drawing)
    {
        base.OnRender(drawing);
        UpdateShape();
        drawing.DrawGeometry(ProfileFill, null, _shape);
    }

    private void UpdateShape()
    {
        if (!_hasEnergy || ActualWidth < 1 || ActualHeight < 1)
        {
            _shape.Clear();
            return;
        }
        double baseline = ActualHeight;
        double width = ActualWidth;
        double bass = baseline * _renderedLevels[0] * 0.94;
        double middle = baseline * _renderedLevels[1] * 0.84;
        double treble = baseline * _renderedLevels[2] * 0.74;
        ReadOnlySpan<Point> points =
        [
            new(0, baseline),
            new(width * 0.20, baseline - bass),
            new(width * 0.38, baseline - Math.Min(bass, middle) * 0.25),
            new(width * 0.52, baseline - middle),
            new(width * 0.68, baseline - Math.Min(middle, treble) * 0.25),
            new(width * 0.82, baseline - treble),
            new(width, baseline)
        ];

        using var curve = _shape.Open();
        curve.BeginFigure(points[0], true, true);
        for (int i = 0; i < points.Length - 1; i++)
        {
            Point from = points[i];
            Point to = points[i + 1];
            double tangent = (to.X - from.X) * 0.42;
            curve.BezierTo(new Point(from.X + tangent, from.Y), new Point(to.X - tangent, to.Y), to, true, true);
        }
    }

    private static Brush CreateFill()
    {
        var brush = new LinearGradientBrush(Color.FromArgb(152, 219, 191, 242),
            Color.FromArgb(36, 174, 149, 206), new Point(0.5, 0), new Point(0.5, 1));
        brush.Freeze();
        return brush;
    }
}
