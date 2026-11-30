using System.Windows;
using System.Windows.Media;
using Pudding.Lighting;

namespace Pudding;

internal partial class QuickControlsPanel
{
    private LightingView? _lightingControl;

    private LightingView LightingControl
    {
        get
        {
            if (_lightingControl is { } control)
                return control;

            control = _lightingControl = new LightingView();
            control.StateChanged += UpdateLightingSummary;
            LightingHost.Content = control;
            UpdateLightingSummary(control.Snapshot);
            return control;
        }
    }

    private void UpdateLightingSummary(LightSnapshot? snapshot)
    {
        LightingSwitch.IsChecked = snapshot?.Power == true;
        LightingSwitch.IsEnabled = snapshot?.CanWrite("on") == true && snapshot.Power.HasValue && _lightingControl is { IsBusy: false };
        LightingStatus.Text = snapshot switch
        {
            null => "连接米家灯具",
            { Power: null } => "灯具暂时离线",
            { Power: false } => "已关闭",
            _ => snapshot.Number("brightness") is int brightness ? $"{brightness}% · {snapshot.Device.Name}" : "已开启"
        };
        LightingGlyph.Stroke = snapshot is { Power: true } && snapshot.Number("current-color-mode") == 1 && snapshot.Number("color") is int rgb
            ? new SolidColorBrush(LightingColor.FromRgb(rgb)) : (Brush)FindResource("DockStatusIndicatorBrush");
    }
    private async void ToggleOverviewLighting(object sender, RoutedEventArgs args)
    {
        bool on = LightingSwitch.IsChecked == true;
        LightingSwitch.IsChecked = !on;
        LightingSwitch.IsEnabled = false;
        await LightingControl.ToggleAsync(on);
        UpdateLightingSummary(LightingControl.Snapshot);
    }
    private async void RefreshLighting(object sender, RoutedEventArgs args) => await LightingControl.RefreshAsync(true);
    private async Task RefreshLightingOnOpenAsync()
    {
        await LightingControl.RefreshAsync();
        await LightingControl.PollStateAsync();
    }
}
