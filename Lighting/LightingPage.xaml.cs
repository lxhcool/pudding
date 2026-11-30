using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;

namespace Pudding.Lighting;

internal partial class LightingPage : UserControl, IDisposable
{
    private readonly DispatcherTimer _pollTimer;

    public LightingPage()
    {
        InitializeComponent();
        Control.StateChanged += ShowStatePreview;
        Control.PreviewChanged += ShowPreview;
        _pollTimer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromSeconds(4) };
        _pollTimer.Tick += async (_, _) =>
        {
            if (IsVisible)
                await Control.PollStateAsync();
        };
    }

    private async void PageLoaded(object sender, RoutedEventArgs e)
    {
        await Control.RefreshAsync();
        _pollTimer.Start();
        await Control.PollStateAsync();
    }

    private void PageUnloaded(object sender, RoutedEventArgs e) => _pollTimer.Stop();

    private void ShowStatePreview(LightSnapshot? snapshot)
    {
        if (!Control.HasActiveDraft)
            ShowPreview(snapshot);
    }

    private async void RefreshClicked(object sender, RoutedEventArgs e)
    {
        RefreshButton.IsEnabled = false;
        try { await Control.RefreshAsync(true); }
        finally { RefreshButton.IsEnabled = true; }
    }

    private void ShowPreview(LightSnapshot? snapshot)
    {
        if (snapshot is null)
        {
            PreviewName.Text = "等待连接";
            PreviewState.Text = "连接后显示灯光状态";
            PreviewStateBadge.Text = "未连接";
            PreviewStateBadge.Foreground = (Brush)FindResource("ShellMuted");
            PreviewStateDot.Fill = (Brush)FindResource("ShellMuted");
            PreviewStatePill.Background = new SolidColorBrush(Color.FromRgb(0x25, 0x25, 0x2C));
            PreviewBrightness.Text = "—";
            PreviewDetail.Text = "—";
            PreviewColorDot.Visibility = Visibility.Collapsed;
            ApplyDormantOrb();
            return;
        }

        bool readable = snapshot.Power.HasValue;
        bool on = snapshot.Power == true;
        bool rgb = snapshot.Number("current-color-mode") == 1;
        int kelvin = snapshot.Number("color-temperature") ?? 3600;
        int brightness = snapshot.Number("brightness") ?? 50;
        Color activeColor = rgb && snapshot.Number("color") is int packed
            ? LightingColor.FromRgb(packed)
            : KelvinToColor(kelvin);

        if (on)
        {
            double ratio = Math.Clamp(brightness / 100.0, 0.15, 1.0);
            OrbHighlight.Color = Mix(activeColor, Colors.White, 0.45);
            OrbMid.Color = activeColor;
            OrbEdge.Color = ScaleColor(activeColor, 0.42);
            OrbRimTop.Color = Color.FromArgb(145, OrbHighlight.Color.R, OrbHighlight.Color.G, OrbHighlight.Color.B);
            OrbRing.Stroke = new SolidColorBrush(Color.FromArgb((byte)(40 + 70 * ratio), activeColor.R, activeColor.G, activeColor.B));

            GlowCore.Color = activeColor;
            GlowMid.Color = Color.FromArgb(85, activeColor.R, activeColor.G, activeColor.B);
            Glow.Opacity = 0.25 + 0.50 * ratio;

            PoolColor.Color = activeColor;
            FloorPool.Opacity = 0.14 + 0.34 * ratio;

            OrbPercent.Text = $"{brightness}%";
            double luma = (0.299 * activeColor.R + 0.587 * activeColor.G + 0.114 * activeColor.B) / 255.0;
            OrbPercent.Foreground = new SolidColorBrush(luma > 0.62 ? Color.FromArgb(220, 22, 24, 28) : Color.FromArgb(245, 255, 255, 255));
        }
        else
        {
            ApplyDormantOrb();
        }

        PreviewName.Text = snapshot.Device.Model == "xiaomi.light.bed3" ? "米家床头灯 3" : snapshot.Device.Name;
        string path = Control.ConnectionLabel(snapshot.Device.Id);
        PreviewState.Text = !readable ? "暂时无法读取状态" : $"{path} · 每 4 秒自动同步";

        var successBrush = (Brush)FindResource("ShellSuccess");
        var successSoft = (Brush)FindResource("ShellSuccessSoft");
        var mutedBrush = (Brush)FindResource("ShellMuted");
        var offSoft = new SolidColorBrush(Color.FromRgb(0x25, 0x25, 0x2C));

        PreviewStateBadge.Text = !readable ? "离线" : on ? "已开启" : "已关闭";
        PreviewStateBadge.Foreground = on ? successBrush : mutedBrush;
        PreviewStateDot.Fill = on ? successBrush : mutedBrush;
        PreviewStatePill.Background = on ? successSoft : offSoft;

        PreviewBrightness.Text = snapshot.Number("brightness") is int b ? $"{b}%" : "—";
        PreviewDetail.Text = rgb ? $"#{LightingColor.ToRgb(activeColor):X6}" : $"{kelvin} K";
        PreviewColorDot.Fill = new SolidColorBrush(activeColor);
        PreviewColorDot.Visibility = Visibility.Visible;
    }

    private void ApplyDormantOrb()
    {
        OrbHighlight.Color = Color.FromRgb(0x3F, 0x42, 0x4C);
        OrbMid.Color = Color.FromRgb(0x26, 0x28, 0x30);
        OrbEdge.Color = Color.FromRgb(0x16, 0x17, 0x1C);
        OrbRimTop.Color = Color.FromArgb(50, 255, 255, 255);
        OrbRing.Stroke = new SolidColorBrush(Color.FromArgb(24, 255, 255, 255));
        Glow.Opacity = 0.0;
        FloorPool.Opacity = 0.0;
        OrbPercent.Text = "OFF";
        OrbPercent.Foreground = new SolidColorBrush(Color.FromRgb(0x7E, 0x82, 0x90));
    }

    private static Color Mix(Color a, Color b, double amount) => Color.FromRgb(
        (byte)(a.R + (b.R - a.R) * amount),
        (byte)(a.G + (b.G - a.G) * amount),
        (byte)(a.B + (b.B - a.B) * amount));

    private static Color ScaleColor(Color c, double factor) => Color.FromRgb(
        (byte)(c.R * factor), (byte)(c.G * factor), (byte)(c.B * factor));

    private static Color KelvinToColor(int kelvin)
    {
        double k = Math.Clamp(kelvin, 1800, 6500);
        double t = (k - 1800) / (6500 - 1800);
        if (t < 0.5)
        {
            double u = t * 2;
            return Color.FromRgb(255, (byte)(184 + u * 54), (byte)(106 + u * 102));
        }
        else
        {
            double u = (t - 0.5) * 2;
            return Color.FromRgb((byte)(255 - u * 44), (byte)(238 - u * 10), (byte)(208 + u * 47));
        }
    }

    public void Dispose()
    {
        _pollTimer.Stop();
        Control.StateChanged -= ShowStatePreview;
        Control.PreviewChanged -= ShowPreview;
        Control.Dispose();
    }
}
