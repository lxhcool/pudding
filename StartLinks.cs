using System.IO;
using System.Windows;
using System.Windows.Controls;

namespace Pudding;

internal static class StartLinks
{
    internal static bool OpenTaskManager() => NativeWindows.SendTaskManagerShortcut();

    internal static void Populate(ContextMenu menu, Action<string, string> showError)
    {
        var itemStyle = (Style)menu.FindResource("StartMenuItem");
        var separatorStyle = (Style)menu.FindResource("StartMenuSeparator");

        menu.Items.Add(Link("安装的应用", "ms-settings:appsfeatures"));
        menu.Items.Add(Link("电源选项", "ms-settings:powersleep"));
        menu.Items.Add(SystemLink("事件查看器", "eventvwr.msc"));
        menu.Items.Add(Link("系统", "ms-settings:about"));
        menu.Items.Add(SystemLink("设备管理器", "devmgmt.msc"));
        menu.Items.Add(Link("网络连接", "ms-settings:network-status"));
        menu.Items.Add(SystemLink("磁盘管理", "diskmgmt.msc"));
        menu.Items.Add(SystemLink("计算机管理", "compmgmt.msc"));
        menu.Items.Add(Link("终端", "wt.exe"));
        menu.Items.Add(Link("终端管理员", "wt.exe", verb: "runas"));

        menu.Items.Add(new Separator { Style = separatorStyle });
        menu.Items.Add(Command("任务管理器", OpenTaskManager));
        menu.Items.Add(Link("设置", "ms-settings:"));
        menu.Items.Add(Link("文件资源管理器",
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "explorer.exe")));
        menu.Items.Add(Command("搜索", () => NativeWindows.SendWindowsShortcut('S')));
        menu.Items.Add(Command("运行", () => NativeWindows.SendWindowsShortcut('R')));

        menu.Items.Add(new Separator { Style = separatorStyle });
        var power = new MenuItem { Header = "关机或注销", Style = itemStyle };
        power.Items.Add(SystemLink("注销", "shutdown.exe", "/l"));
        power.Items.Add(Command("睡眠", NativeWindows.RequestSleep));
        power.Items.Add(SystemLink("关机", "shutdown.exe", "/s /t 0"));
        power.Items.Add(SystemLink("重启", "shutdown.exe", "/r /t 0"));
        DockMenu.UseSubmenuBackdrop(power);
        menu.Items.Add(power);
        menu.Items.Add(Command("桌面", () => NativeWindows.SendWindowsShortcut('D')));

        MenuItem SystemLink(string title, string file, string arguments = "") =>
            Link(title, Path.Combine(Environment.SystemDirectory, file), arguments);

        MenuItem Link(string title, string file, string arguments = "", string verb = "") =>
            Command(title, () => DesktopShell.Launch(file, arguments, verb, null, out bool cancelled) || cancelled);

        MenuItem Command(string title, Func<bool> execute)
        {
            var item = new MenuItem { Header = title, Style = itemStyle };
            item.Click += (_, _) =>
            {
                if (!execute())
                    showError("无法执行此操作", title);
            };
            return item;
        }
    }

}
