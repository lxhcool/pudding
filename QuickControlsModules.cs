using System.Windows;
using System.Windows.Controls;

namespace Pudding;

internal partial class QuickControlsPanel
{
    private readonly Dictionary<QuickControlModules, FrameworkElement> _moduleViews = new();
    private QuickControlModules _modules = QuickControlModules.All;
    private Func<QuickControlModules, bool>? _saveModules;
    private bool _changingNightLight;

    private void InitializeModules()
    {
        AddModule(QuickControlModules.Wifi, WifiModule, "Wi-Fi");
        AddModule(QuickControlModules.Bluetooth, BluetoothModule, "蓝牙");
        AddModule(QuickControlModules.Lighting, LightingModule, "灯光");
        AddModule(QuickControlModules.NightLight, NightLightModule, "夜间模式");
        AddModule(QuickControlModules.Audio, AudioModule, "音量与声音输出");
        ApplyModuleVisibility();
    }

    private void AddModule(QuickControlModules module, FrameworkElement view, string name)
    {
        _moduleViews.Add(module, view);
        var option = new CheckBox { Content = name, Tag = module, Style = (Style)FindResource("ModuleOption") };
        option.Click += ChangeModuleVisibility;
        ModuleOptions.Children.Add(option);
    }

    internal void ConfigureModules(QuickControlModules modules, Func<QuickControlModules, bool> save)
    {
        _modules = modules;
        _saveModules = save;
        ApplyModuleVisibility();
    }

    private void ApplyModuleVisibility()
    {
        foreach (var (module, view) in _moduleViews)
            view.Visibility = _modules.HasFlag(module) ? Visibility.Visible : Visibility.Collapsed;
        var radios = _modules & (QuickControlModules.Wifi | QuickControlModules.Bluetooth);
        ModuleTiles.Visibility = radios != 0 ? Visibility.Visible : Visibility.Collapsed;
        VolumeDivider.Visibility = _modules.HasFlag(QuickControlModules.Audio) && (_modules & ~QuickControlModules.Audio) != 0
            ? Visibility.Visible : Visibility.Collapsed;
        EmptyModules.Visibility = _modules == QuickControlModules.None ? Visibility.Visible : Visibility.Collapsed;
        foreach (CheckBox option in ModuleOptions.Children)
            option.IsChecked = option.Tag is QuickControlModules module && _modules.HasFlag(module);
    }

    private void ChangeModuleVisibility(object sender, RoutedEventArgs args)
    {
        if (sender is not CheckBox { Tag: QuickControlModules module } option)
            return;
        var modules = option.IsChecked == true ? _modules | module : _modules & ~module;
        if (_saveModules?.Invoke(modules) == true)
        {
            _modules = modules;
            SetStatus(null);
        }
        else
            SetStatus("无法保存模块设置，请重试。");
        ApplyModuleVisibility();
    }

    private void EditModules(object sender, RoutedEventArgs args)
    {
        ShowPage(QuickControlPage.EditModules);
        if (ModuleOptions.Children.Count > 0)
            ModuleOptions.Children[0].Focus();
    }

    private void FinishEditing(object sender, RoutedEventArgs args)
    {
        ShowPage(QuickControlPage.Overview);
        EditModulesButton.Focus();
        _ = RefreshAsync();
    }

    private void RefreshNightLight()
    {
        if (_changingNightLight)
            return;
        var enabled = WindowsNightLight.Read();
        NightLightSwitch.IsChecked = enabled is true;
        NightLightSwitch.IsEnabled = enabled.HasValue;
        NightLightStatus.Text = enabled switch { true => "已开启", false => "已关闭", null => "当前不可用" };
    }

    private async void ToggleNightLight(object sender, RoutedEventArgs args)
    {
        if (!_active || _changingNightLight)
            return;
        bool on = NightLightSwitch.IsChecked == true;
        _changingNightLight = true;
        NightLightSwitch.IsChecked = !on;
        NightLightSwitch.IsEnabled = false;
        NightLightStatus.Text = "正在切换…";
        SetStatus(null);
        try
        {
            if (!await Task.Run(() => WindowsNightLight.SetEnabled(on)))
                SetStatus("Windows 未能切换夜间模式。");
        }
        finally
        {
            _changingNightLight = false;
            RefreshNightLight();
        }
    }
}
