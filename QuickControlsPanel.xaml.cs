using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Threading;
using Windows.Devices.Radios;
using Windows.Networking.Connectivity;

namespace Pudding;

internal partial class QuickControlsPanel : UserControl
{
    private readonly DispatcherTimer _poll;
    private IReadOnlyList<Radio> _radios = [];
    private RadioAccessStatus? _radioAccess;
    private bool _active;
    private bool _refreshingRadios;
    private bool _radioReadFailed;
    private bool _hasRadioSnapshot;
    private RadioKind? _changingRadio;
    private bool _readingVolume;
    internal event Action? StateChanged;
    internal SystemVolume? CurrentVolume { get; private set; }
    private string? CurrentWifi { get; set; }

    private bool IsRadioOn(RadioKind kind) => _radios.Any(radio => radio.Kind == kind && radio.State == RadioState.On);

    public QuickControlsPanel()
    {
        InitializeComponent();
        WifiGlyph.Data = DockMenuIcons.Wifi;
        BluetoothGlyph.Data = DockMenuIcons.Bluetooth;
        VolumeGlyph.Data = DockMenuIcons.Volume;
        InitializeModules();
        _poll = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromSeconds(1.5) };
        _poll.Tick += async (_, _) => await RefreshAsync();
    }

    internal void Begin(QuickControlPage page)
    {
        _active = true;
        if (_radioAccess != RadioAccessStatus.Allowed)
            _radioAccess = null;
        _poll.Start();
        ShowPage(page);
        _ = RefreshAsync();
    }

    internal void End()
    {
        _active = false;
        _poll.Stop();
        ResetDetails();
    }

    private async Task RefreshAsync()
    {
        if (!VolumeSlider.IsMouseCaptureWithin)
            RefreshVolume();
        if (_active && _page == QuickControlPage.Overview && NightLightModule.Visibility == Visibility.Visible)
            RefreshNightLight();
        if (_active && _page == QuickControlPage.Overview && LightingModule.Visibility == Visibility.Visible)
            _ = RefreshLightingOnOpenAsync();

        if (!_active || (_page != QuickControlPage.Overview && VisibleRadio is null) || _refreshingRadios || _changingRadio is not null)
            return;
        _refreshingRadios = true;
        try
        {
            var radios = await Radio.GetRadiosAsync();
            if (_changingRadio is null)
            {
                _radios = radios;
                _radioReadFailed = false;
            }
        }
        catch (Exception error) when (IsDeviceError(error))
        {
            if (_changingRadio is null)
            {
                _radios = [];
                _radioReadFailed = true;
            }
        }
        finally
        {
            _hasRadioSnapshot = true;
            _refreshingRadios = false;
        }
        RefreshRadios();
    }

    private void RefreshVolume()
    {
        var volume = SystemAudio.Read();
        CurrentVolume = volume;
        _readingVolume = true;
        try
        {
            VolumeSlider.IsEnabled = MuteButton.IsEnabled = volume.HasValue;
            if (volume is not { } current)
            {
                VolumeReadout.Text = "—";
                VolumeReadout.ToolTip = "无可用输出设备";
                return;
            }

            VolumeSlider.Value = Math.Round(current.Level * 100);
            VolumeReadout.Text = $"{VolumeSlider.Value:0}%";
            VolumeReadout.ToolTip = current.Muted ? "已静音" : null;
            VolumeGlyph.Data = current.Muted ? DockMenuIcons.Muted : DockMenuIcons.Volume;
            string action = current.Muted ? "取消静音" : "静音";
            MuteButton.ToolTip = action;
            AutomationProperties.SetName(MuteButton, action);
        }
        finally
        {
            _readingVolume = false;
            StateChanged?.Invoke();
        }
    }

    private void ChangeVolume(object sender, RoutedPropertyChangedEventArgs<double> args)
    {
        if (!_active || _readingVolume || !VolumeSlider.IsEnabled)
            return;

        if (SystemAudio.SetVolume((float)(args.NewValue / 100)))
        {
            SetStatus(null);
            VolumeReadout.Text = $"{args.NewValue:0}%";
            if (CurrentVolume is { } current)
                CurrentVolume = current with { Level = (float)(args.NewValue / 100) };
            StateChanged?.Invoke();
        }
        else
        {
            SetStatus("无法调整音量，请检查当前输出设备。");
            RefreshVolume();
        }
    }

    private void ToggleMute(object sender, RoutedEventArgs args)
    {
        if (!_active)
            return;
        SetStatus(SystemAudio.ToggleMute() ? null : "无法切换静音，请检查当前输出设备。");
        RefreshVolume();
    }

    private RadioKind? VisibleRadio => RadioFor(_page);

    private static RadioKind? RadioFor(QuickControlPage page) => page switch
    {
        QuickControlPage.Wifi => RadioKind.WiFi,
        QuickControlPage.Bluetooth => RadioKind.Bluetooth,
        _ => null
    };

    private async void ToggleOverviewRadio(object sender, RoutedEventArgs args)
    {
        if (sender is ToggleButton { Tag: QuickControlPage page } toggle && RadioFor(page) is { } radio)
            await ToggleRadioAsync(radio, toggle.IsChecked == true);
    }

    private async void ToggleDetailsRadio(object sender, RoutedEventArgs args)
    {
        if (VisibleRadio is not { } radio)
            return;
        int visit = _detailVisit;
        await ToggleRadioAsync(radio, DetailsRadioSwitch.IsChecked == true);
        if (_active && visit == _detailVisit)
            await LoadDetailsAsync();
    }

    private async Task ToggleRadioAsync(RadioKind kind, bool on)
    {
        if (!_active || _changingRadio is not null)
            return;

        var radios = _radios.Where(radio => radio.Kind == kind && IsControllable(radio)).ToArray();
        if (radios.Length == 0)
        {
            RefreshRadios();
            return;
        }

        string name = kind == RadioKind.WiFi ? "Wi-Fi" : "蓝牙";
        var target = on ? RadioState.On : RadioState.Off;
        _changingRadio = kind;
        SetStatus(null);
        RefreshRadios();

        try
        {
            _radioAccess ??= await Radio.RequestAccessAsync();
            if (_radioAccess != RadioAccessStatus.Allowed)
            {
                SetStatus($"Windows 未允许 Pudding 更改{name}状态。");
                return;
            }

            foreach (var radio in radios)
            {
                if (radio.State == target)
                    continue;
                if (await radio.SetStateAsync(target) != RadioAccessStatus.Allowed)
                {
                    _radioAccess = null;
                    SetStatus($"Windows 或设备限制了{name}开关。");
                    return;
                }
            }

            for (int attempt = 0; attempt < 12 && radios.Any(radio => radio.State != target); attempt++)
                await Task.Delay(125);
            if (radios.Any(radio => radio.State != target))
                SetStatus($"尚未确认{name}状态变化。");
        }
        catch (Exception error) when (IsDeviceError(error))
        {
            SetStatus($"无法切换{name}，请检查设备状态。");
        }
        finally
        {
            _changingRadio = null;
            RefreshRadios();
        }
    }

    private void RefreshRadios()
    {
        CurrentWifi = IsRadioOn(RadioKind.WiFi) ? ConnectedWifiName() : null;
        if (_active && _page == QuickControlPage.Overview)
        {
            WifiGlyph.Opacity = UpdateRadio(RadioKind.WiFi, WifiSwitch, WifiStatus) ? 1 : 0.6;
            BluetoothGlyph.Opacity = UpdateRadio(RadioKind.Bluetooth, BluetoothSwitch, BluetoothStatus) ? 1 : 0.6;
        }
        if (_active && VisibleRadio is { } radio)
        {
            UpdateRadio(radio, DetailsRadioSwitch, DetailsRadioStatus);
            AutomationProperties.SetName(DetailsRadioSwitch, radio == RadioKind.WiFi ? "Wi-Fi 开关" : "蓝牙开关");
            UpdateDetailAction();
        }
        StateChanged?.Invoke();
    }

    private bool UpdateRadio(RadioKind kind, ToggleButton toggle, TextBlock status)
    {
        var radios = _radios.Where(radio => radio.Kind == kind).ToArray();
        bool on = radios.Any(radio => radio.State == RadioState.On);
        bool available = radios.Any(IsControllable);
        toggle.IsChecked = on;
        toggle.IsEnabled = available && _changingRadio is null && _activeAction == 0;

        status.Text = (_changingRadio == kind, on, available, radios.Length) switch
        {
            (true, _, _, _) => "正在切换…",
            (_, true, _, _) when kind == RadioKind.WiFi => CurrentWifi ?? "已开启",
            (_, true, _, _) => "已开启",
            (_, _, true, _) => "已关闭",
            (_, _, _, 0) when !_hasRadioSnapshot => "正在读取…",
            (_, _, _, 0) when _radioReadFailed => "无法读取设备状态",
            (_, _, _, 0) => "未检测到适配器",
            _ => "设备当前不可用"
        };
        return on;
    }

    private static bool IsControllable(Radio radio) => radio.State is RadioState.On or RadioState.Off;

    private static string? ConnectedWifiName()
    {
        try
        {
            return NetworkInformation.GetConnectionProfiles().FirstOrDefault(profile =>
                profile.IsWlanConnectionProfile && profile.GetNetworkConnectivityLevel() != NetworkConnectivityLevel.None)?.ProfileName;
        }
        catch (Exception error) when (IsDeviceError(error))
        {
            return null;
        }
    }

    private void SetStatus(string? text)
    {
        if (!_active)
            return;
        StatusMessage.Text = text;
        StatusMessage.Visibility = text is null ? Visibility.Collapsed : Visibility.Visible;
    }

    private static bool IsDeviceError(Exception error) => error is COMException or UnauthorizedAccessException or InvalidOperationException;
}
