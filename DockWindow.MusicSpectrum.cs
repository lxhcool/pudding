using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;

namespace Pudding;

public partial class DockWindow
{
    private readonly DispatcherTimer _waveTimer = new(DispatcherPriority.Render) { Interval = TimeSpan.FromMilliseconds(33) };
    private ProcessAudioSpectrum? _audioSpectrum;
    private bool _wavePlacementQueued;

    private void InitializeMusicSpectrum()
    {
        _waveTimer.Tick += (_, _) =>
        {
            if (IsVisible && _audioSpectrum is { } spectrum)
            {
                Span<float> bands = stackalloc float[MusicSpectrum.BandCount];
                spectrum.CopyBandsTo(bands);
                MusicWave.Update(bands);
                RefreshMusicPlaybackGlyph();
            }
        };
    }

    private void QueueMusicSpectrumPlacement()
    {
        if (_wavePlacementQueued || MusicWave.Visibility != Visibility.Visible)
            return;

        _wavePlacementQueued = true;
        Dispatcher.InvokeAsync(() =>
        {
            _wavePlacementQueued = false;
            if (_closing || MusicWave.Visibility != Visibility.Visible || !MusicInfo.IsVisible || !MusicNext.IsVisible)
                return;

            double left = MusicInfo.TranslatePoint(new Point(0, 0), Surface).X;
            double right = MusicNext.TranslatePoint(new Point(MusicNext.ActualWidth, 0), Surface).X;
            double width = Math.Max(96, Math.Round(right - left));
            if (Math.Abs(MusicWave.Width - width) > 0.5)
                MusicWave.Width = width;
            double scale = VisualTreeHelper.GetDpi(Surface).DpiScaleY;
            double edge = Math.Round(Canvas.GetTop(Backdrop) * scale) / scale;
            double waveHeight = Math.Round(MusicWave.Height * scale) / scale;
            Canvas.SetLeft(MusicWave, left);
            Canvas.SetTop(MusicWave, edge - waveHeight);
        }, DispatcherPriority.Loaded);
    }

    private void SyncMusicSpectrum()
    {
        uint processId = !_closing && IsVisible && OperatingSystem.IsWindowsVersionAtLeast(10, 0, 20348)
            ? _musicTrack?.ProcessId ?? 0 : 0;
        if ((_audioSpectrum?.ProcessId ?? 0) == processId)
            return;

        _waveTimer.Stop();
        _audioSpectrum?.Dispose();
        _audioSpectrum = null;
        MusicWave.Clear();
        MusicWave.Visibility = processId != 0 ? Visibility.Visible : Visibility.Collapsed;
        if (processId != 0)
        {
            _audioSpectrum = new ProcessAudioSpectrum(processId);
            _waveTimer.Start();
            QueueMusicSpectrumPlacement();
        }
    }
}
