using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Automation;

namespace Pudding;

internal static class TrayIcons
{
    internal static DockApp UseProductName(DockApp app) =>
        app.Background && WallpaperEngine.IsPlayer(app.ImagePath) ? app with { Name = "Wallpaper Engine" } : app;

    internal static AutomationElement? FindVisibleIcon(DockApp app) => FindIcon(app, requireVisible: true);

    internal static AutomationElement? FindIcon(DockApp app, bool requireVisible)
    {
        try
        {
            nint tray = FindWindowW("Shell_TrayWnd", null);
            if (tray == 0)
                return null;

            var names = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { UseProductName(app).Name };
            string? product = app.ImagePath is { } path && File.Exists(path)
                ? FileVersionInfo.GetVersionInfo(path).ProductName?.Trim()
                : null;
            if (product is { Length: > 0 })
                names.Add(product);
            bool cloudMusic = ShellApps.IsNetEaseCloudMusic(app.ImagePath);
            if (cloudMusic)
                names.Add("网易云音乐");

            var iconCondition = new PropertyCondition(AutomationElement.AutomationIdProperty, "NotifyItemIcon");
            var icons = AutomationElement.FromHandle(tray).FindAll(TreeScope.Descendants, iconCondition);
            AutomationElement? match = null;
            foreach (AutomationElement icon in icons)
            {
                var info = icon.Current;
                // Cloud Music appends playback information to its notification icon name.
                bool matches = names.Contains(info.Name) || (cloudMusic && names.Any(name =>
                    info.Name.Length > name.Length && info.Name.StartsWith(name, StringComparison.OrdinalIgnoreCase) &&
                    char.IsWhiteSpace(info.Name[name.Length])));
                if ((requireVisible && info.IsOffscreen) || !info.IsEnabled || !matches)
                    continue;
                if (match is not null)
                    return null;
                match = icon;
            }
            return match;
        }
        catch (Exception error) when (error is ElementNotAvailableException or COMException or InvalidOperationException or UnauthorizedAccessException or IOException)
        {
            return null;
        }
    }

    internal static bool Invoke(AutomationElement icon)
    {
        try
        {
            if (icon.TryGetCurrentPattern(InvokePattern.Pattern, out object pattern) && pattern is InvokePattern action)
            {
                action.Invoke();
                return true;
            }
        }
        catch (Exception error) when (error is ElementNotAvailableException or COMException or InvalidOperationException or UnauthorizedAccessException) { }
        return false;
    }

    internal static AutomationElement? FindInputModeButton()
    {
        try
        {
            nint tray = FindWindowW("Shell_TrayWnd", null);
            if (tray == 0)
                return null;

            nint bridge = FindWindowExW(tray, 0, "Windows.UI.Composition.DesktopWindowContentBridge", null);
            if (bridge != 0)
            {
                var iconCondition = new PropertyCondition(AutomationElement.AutomationIdProperty, "SystemTrayIcon");
                var icons = AutomationElement.FromHandle(bridge).FindAll(TreeScope.Descendants, iconCondition);
                AutomationElement? match = null;
                foreach (AutomationElement icon in icons)
                {
                    var current = icon.Current;
                    if (!current.IsEnabled || !IsModeButtonName(current.Name))
                        continue;
                    if (match is not null)
                        return null;
                    match = icon;
                }
                if (match is not null)
                    return match;
            }

            nint notificationArea = FindWindowExW(tray, 0, "TrayNotifyWnd", null);
            nint indicator = notificationArea == 0 ? 0 : FindWindowExW(notificationArea, 0, "TrayInputIndicatorWClass", null);
            nint button = indicator == 0 ? 0 : FindWindowExW(indicator, 0, "IMEModeButton", null);
            return button != 0 && IsWindowVisible(button) ? AutomationElement.FromHandle(button) : null;
        }
        catch (Exception error) when (error is ElementNotAvailableException or COMException or InvalidOperationException or UnauthorizedAccessException)
        {
            return null;
        }
    }

    private static bool IsModeButtonName(string name) =>
        name.Equals("输入法选项", StringComparison.Ordinal) ||
        name.Equals("IME options", StringComparison.OrdinalIgnoreCase) ||
        (name.StartsWith("托盘输入指示器", StringComparison.Ordinal) && name.Contains("右键", StringComparison.Ordinal)) ||
        (name.StartsWith("Tray input indicator", StringComparison.OrdinalIgnoreCase) &&
            (name.Contains("right-click", StringComparison.OrdinalIgnoreCase) || name.Contains("right click", StringComparison.OrdinalIgnoreCase)));

    internal static async Task<bool> OpenContextMenuAsync(AutomationElement icon)
    {
        try
        {
            if (icon.Current.IsOffscreen || !icon.Current.IsKeyboardFocusable)
                return false;
            icon.SetFocus();
            for (int attempt = 0; attempt < 4; attempt++)
            {
                if (AutomationElement.FocusedElement is { } focused && Automation.Compare(icon, focused))
                    return NativeWindows.SendContextMenuShortcut();
                await Task.Delay(25);
            }
        }
        catch (Exception error) when (error is ElementNotAvailableException or COMException or InvalidOperationException or UnauthorizedAccessException) { }
        return false;
    }

    internal static async Task<bool> OpenExitMenuAsync(AutomationElement icon, DockApp app, IReadOnlySet<uint> processIds)
    {
        var previous = NativeWindows.VisibleAppWindows(processIds);
        if (!await OpenContextMenuAsync(icon))
            return false;

        var exitNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
        {
            "退出", "退出应用", "退出程序", "Quit", "Exit", $"退出 {app.Name}", $"退出{app.Name}",
            $"Quit {app.Name}", $"Exit {app.Name}"
        };
        var menuItemCondition = new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.MenuItem);
        for (int attempt = 0; attempt < 5; attempt++)
        {
            await Task.Delay(60);
            try
            {
                var commands = new List<InvokePattern>();
                foreach (nint handle in NativeWindows.VisibleAppWindows(processIds).Except(previous))
                {
                    var menu = AutomationElement.FromHandle(handle);
                    if (menu is null || !processIds.Contains((uint)menu.Current.ProcessId) ||
                        (menu.Current.ControlType != ControlType.Menu && menu.Current.ClassName != "#32768"))
                        continue;
                    foreach (AutomationElement item in menu.FindAll(TreeScope.Descendants, menuItemCondition))
                    {
                        var info = item.Current;
                        if (info.IsEnabled && !info.IsOffscreen && processIds.Contains((uint)info.ProcessId) &&
                            exitNames.Contains(info.Name.Split('\t')[0].Replace("&", "").Trim()) &&
                            item.TryGetCurrentPattern(InvokePattern.Pattern, out object pattern) && pattern is InvokePattern command)
                            commands.Add(command);
                    }
                }
                if (commands.Count == 1)
                {
                    commands[0].Invoke();
                    return true;
                }
            }
            catch (Exception error) when (error is ElementNotAvailableException or COMException or InvalidOperationException or UnauthorizedAccessException) { }
        }
        return false;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern nint FindWindowW(string className, string? windowName);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern nint FindWindowExW(nint parent, nint childAfter, string className, string? windowName);

    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(nint window);
}
