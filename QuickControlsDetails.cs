using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using Windows.Devices.Radios;

namespace Pudding;

internal enum QuickControlPage { Overview, Wifi, Bluetooth, Background, Audio, EditModules, Lighting }

internal partial class QuickControlsPanel
{
    private sealed record DetailRow(string Name, string Summary, object Item, ImageSource? Icon = null);

    private readonly BluetoothDevices _bluetooth = new();
    private QuickControlPage _page;
    private CancellationTokenSource? _detailScan;
    private int _detailVisit;
    private int _activeAction;
    private ShellApps? _backgroundApps;
    private Func<IReadOnlyList<DockApp>>? _pinnedApps;
    private Action<DockApp, bool>? _setPin;

    internal void ConfigureBackgroundApps(ShellApps apps, Func<IReadOnlyList<DockApp>> pins, Action<DockApp, bool> setPin)
    {
        _backgroundApps = apps;
        _pinnedApps = pins;
        _setPin = setPin;
    }

    internal void DisposeBluetooth()
    {
        _poll.Stop();
        _bluetooth.Dispose();
        _lightingControl?.Dispose();
    }

    private async void ShowPage(QuickControlPage page)
    {
        ResetDetails();
        _page = page;
        bool overview = page == QuickControlPage.Overview;
        bool editing = page == QuickControlPage.EditModules;
        bool lighting = page == QuickControlPage.Lighting;
        Overview.Visibility = overview ? Visibility.Visible : Visibility.Collapsed;
        ModuleEditor.Visibility = editing ? Visibility.Visible : Visibility.Collapsed;
        Details.Visibility = overview || editing || lighting ? Visibility.Collapsed : Visibility.Visible;
        LightingDetails.Visibility = lighting ? Visibility.Visible : Visibility.Collapsed;
        Visibility radioVisibility = page is QuickControlPage.Wifi or QuickControlPage.Bluetooth ? Visibility.Visible : Visibility.Collapsed;
        DetailsRadioSwitch.Visibility = DetailsRadioStatus.Visibility = radioVisibility;
        BackButton.Visibility = page == QuickControlPage.Background ? Visibility.Collapsed : Visibility.Visible;
        SetStatus(null);
        RefreshRadios();
        if (overview || editing)
            return;
        if (lighting) { await LightingControl.RefreshAsync(); return; }

        DetailsTitle.Text = page switch
        {
            QuickControlPage.Wifi => "Wi-Fi 网络",
            QuickControlPage.Bluetooth => "蓝牙设备",
            QuickControlPage.Audio => "声音输出",
            _ => "常驻应用"
        };
        await LoadDetailsAsync();
    }

    private void OpenConnectionDetails(object sender, RoutedEventArgs args)
    {
        if (sender is not Button { Tag: QuickControlPage page })
            return;

        ShowPage(page);
        if (page != QuickControlPage.Lighting) BackButton.Focus();
        _ = RefreshAsync();
    }

    private void BackToOverview(object sender, RoutedEventArgs args)
    {
        var tile = _page switch
        {
            QuickControlPage.Wifi => WifiTile,
            QuickControlPage.Bluetooth => BluetoothTile,
            QuickControlPage.Audio => AudioOutputButton,
            QuickControlPage.Lighting => LightingTile,
            _ => EditModulesButton
        };
        ShowPage(QuickControlPage.Overview);
        tile.Focus();
    }

    private void ResetDetails()
    {
        _detailScan?.Cancel();
        _detailScan = null;
        _detailVisit++;
        _lightingControl?.Deactivate();
        NetworkPassword.Clear();
        DetailList.ItemsSource = null;
    }

    private async void RefreshDetails(object sender, RoutedEventArgs args) => await LoadDetailsAsync();

    private async Task LoadDetailsAsync(string? result = null)
    {
        if (_page is QuickControlPage.Overview or QuickControlPage.EditModules or QuickControlPage.Lighting)
            return;

        _detailScan?.Cancel();
        using var scan = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        _detailScan = scan;
        var page = _page;
        DetailList.ItemsSource = null;
        NetworkPassword.Clear();
        SetDetailMessage(result ?? (page is QuickControlPage.Wifi or QuickControlPage.Bluetooth ? "正在搜索…" : "正在读取…"));
        UpdateDetailAction();
        try
        {
            DetailRow[] rows = page switch
            {
                QuickControlPage.Wifi when RadioMayBeOn(RadioKind.WiFi) =>
                    (await Task.Run(() => WifiNetworks.ScanAsync(scan.Token), scan.Token)).Select(WifiRow).ToArray(),
                QuickControlPage.Bluetooth when RadioMayBeOn(RadioKind.Bluetooth) =>
                    (await BluetoothDevices.ScanAsync(scan.Token)).Select(BluetoothRow).ToArray(),
                QuickControlPage.Background => await ReadBackgroundAsync(scan.Token),
                QuickControlPage.Audio => (await Task.Run(SystemAudio.ReadOutputs, scan.Token))
                    .Select(output => new DetailRow(output.Name, output.IsDefault ? "当前输出" : "可用", output)).ToArray(),
                _ => []
            };
            scan.Token.ThrowIfCancellationRequested();
            if (_detailScan != scan)
                return;
            DetailList.ItemsSource = rows;
            SetDetailMessage(result ?? (rows.Length == 0 ? EmptyDetails(page) : null));
        }
        catch (OperationCanceledException) when (scan.IsCancellationRequested)
        {
            if (_detailScan == scan && _active && _page == page)
                SetDetailMessage("搜索已结束，可以刷新重试。");
        }
        catch (UnauthorizedAccessException error)
        {
            if (_detailScan == scan)
                SetDetailMessage(page == QuickControlPage.Wifi ? error.Message : "Windows 未允许读取当前设备或应用。");
        }
        catch (Exception error) when (IsDeviceError(error) || error is Win32Exception)
        {
            if (_detailScan == scan)
                SetDetailMessage("暂时无法读取，请确认设备可用后刷新。");
        }
        finally
        {
            if (_detailScan == scan)
            {
                _detailScan = null;
                UpdateDetailAction();
            }
        }
    }

    private bool RadioMayBeOn(RadioKind kind) => !_radios.Any(radio => radio.Kind == kind) ||
        _radios.Any(radio => radio.Kind == kind && radio.State == RadioState.On);

    private string EmptyDetails(QuickControlPage page) => page switch
    {
        QuickControlPage.Wifi when !RadioMayBeOn(RadioKind.WiFi) => "开启 Wi-Fi 后可选择网络。",
        QuickControlPage.Bluetooth when !RadioMayBeOn(RadioKind.Bluetooth) => "开启蓝牙后可选择设备。",
        QuickControlPage.Wifi => "暂未发现可显示的网络。",
        QuickControlPage.Bluetooth => "暂未发现设备。请让新设备进入配对模式后刷新。",
        QuickControlPage.Audio => "没有检测到可用的声音输出设备。",
        _ => "当前没有检测到常驻应用。"
    };

    private static DetailRow WifiRow(WifiNetwork wifi) => new(wifi.Name,
        wifi.Connected ? "已连接" : wifi.HasProfile ? $"已保存 · 信号 {wifi.Signal}%" :
        !wifi.CanConnect ? "需要已有 Windows 网络配置" : wifi.Secured ? $"需要密码 · 信号 {wifi.Signal}%" : $"开放网络 · 信号 {wifi.Signal}%", wifi);

    private static DetailRow BluetoothRow(BluetoothEntry device) => new(device.Name,
        device.Connected ? "已连接" : device.Paired ? "已配对" : "可配对", device);

    private async Task<DetailRow[]> ReadBackgroundAsync(CancellationToken token)
    {
        if (_backgroundApps is not { } apps)
            return [];
        var running = await Task.Run(apps.BackgroundApps, token);
        token.ThrowIfCancellationRequested();
        var pinned = _pinnedApps?.Invoke().Where(app => app.Background).ToArray() ?? [];
        var pinnedIds = pinned.Select(app => app.Id).ToHashSet(StringComparer.OrdinalIgnoreCase);
        return pinned.Concat(running).DistinctBy(app => app.Id, StringComparer.OrdinalIgnoreCase).Select(app =>
            new DetailRow(app.Name, pinnedIds.Contains(app.Id) ? "已固定到 Dock 右侧" : "在后台运行", app, apps.Icon(app))).ToArray();
    }

    private void DetailSelected(object sender, SelectionChangedEventArgs args)
    {
        NetworkPassword.Clear();
        UpdateDetailAction();
    }

    private void UpdatePasswordHint(object sender, RoutedEventArgs args)
    {
        using var password = NetworkPassword.SecurePassword;
        PasswordHint.Visibility = password.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private void UpdateDetailAction()
    {
        bool busy = _detailScan is not null || _activeAction != 0 || (_changingRadio is { } radio && radio == VisibleRadio);
        object? selected = (DetailList.SelectedItem as DetailRow)?.Item;
        DetailList.IsEnabled = !busy;
        Rescan.IsEnabled = !busy;
        PasswordArea.Visibility = selected is WifiNetwork { CanConnect: true, Connected: false, NeedsPassword: true }
            ? Visibility.Visible : Visibility.Collapsed;
        NetworkPassword.IsEnabled = !busy;
        DetailAction.IsEnabled = !busy && (selected switch
        {
            WifiNetwork wifi => wifi.CanConnect && !wifi.Connected,
            BluetoothEntry device => !device.Connected,
            DockApp => _setPin is not null,
            AudioOutput output => !output.IsDefault,
            _ => false
        });
        DetailAction.Content = selected switch
        {
            BluetoothEntry { Paired: false } => "配对",
            DockApp app when IsPinnedBackground(app) => "取消固定",
            DockApp => "固定到右侧",
            _ when _page == QuickControlPage.Audio => "选择输出",
            _ when _page == QuickControlPage.Background => "固定到右侧",
            _ => "连接"
        };
    }

    private bool IsPinnedBackground(DockApp app) => _pinnedApps?.Invoke().Any(item => item.Background && ShellApps.SameId(item.Id, app.Id)) == true;

    private async void RunDetailAction(object sender, RoutedEventArgs args)
    {
        if (!DetailAction.IsEnabled || DetailList.SelectedItem is not DetailRow row)
            return;

        int visit = _detailVisit;
        _activeAction = visit;
        RefreshRadios();
        UpdateDetailAction();
        SetDetailMessage("正在处理…");
        string result;
        try
        {
            result = row.Item switch
            {
                WifiNetwork wifi => await ConnectWifiAsync(wifi),
                BluetoothEntry device => await _bluetooth.ConnectAsync(device),
                DockApp app => ToggleBackground(app),
                AudioOutput output => await Task.Run(() => SystemAudio.SelectOutput(output.Id)) ? "已切换声音输出。" : "Windows 未能切换声音输出。",
                _ => "无法执行此操作。"
            };
            if (_active && visit == _detailVisit)
                SetDetailMessage(result);
        }
        catch (ArgumentException error)
        {
            if (_active && visit == _detailVisit)
                SetDetailMessage(error.Message);
            return;
        }
        catch (Exception error) when (IsDeviceError(error) || error is Win32Exception or OperationCanceledException)
        {
            if (_active && visit == _detailVisit)
                SetDetailMessage(error is UnauthorizedAccessException && row.Item is WifiNetwork ? error.Message : "操作未完成，请检查设备后重试。");
            return;
        }
        finally
        {
            _activeAction = 0;
            if (_active)
            {
                if (row.Item is AudioOutput)
                    RefreshVolume();
                RefreshRadios();
                UpdateDetailAction();
            }
        }

        if (_active && visit == _detailVisit && (row.Item is not WifiNetwork || result == "已连接。"))
            await LoadDetailsAsync(result);
    }

    private async Task<string> ConnectWifiAsync(WifiNetwork wifi)
    {
        string password = wifi.NeedsPassword ? NetworkPassword.Password : "";
        NetworkPassword.Clear();
        bool success = await Task.Run(() => WifiNetworks.ConnectAsync(wifi, password));
        return success ? "已连接。" : "连接未完成，请检查密码和网络信号后重试。";
    }

    private string ToggleBackground(DockApp app)
    {
        bool pin = !IsPinnedBackground(app);
        _setPin?.Invoke(app, pin);
        return IsPinnedBackground(app) == pin ? (pin ? "已固定到 Dock 右侧。" : "已取消固定。") : "无法保存，请重试。";
    }

    private void SetDetailMessage(string? text)
    {
        DetailMessage.Text = text;
        DetailMessage.Visibility = string.IsNullOrEmpty(text) ? Visibility.Collapsed : Visibility.Visible;
    }
}
