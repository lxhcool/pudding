using System.IO;

namespace Pudding;

internal static class AppExitPolicy
{
    internal static bool IsWeChat(string? image)
    {
        if (image is null)
            return false;
        string file = Path.GetFileName(image);
        string directory = Path.GetFileName(Path.GetDirectoryName(image)) ?? "";
        return (file.Equals("Weixin.exe", StringComparison.OrdinalIgnoreCase) ||
                file.Equals("WeChat.exe", StringComparison.OrdinalIgnoreCase)) &&
            (directory.Equals("Weixin", StringComparison.OrdinalIgnoreCase) ||
             directory.Equals("WeChat", StringComparison.OrdinalIgnoreCase));
    }

    internal static bool HasCooperativeTrayExit(string? image) =>
        ShellApps.IsNetEaseCloudMusic(image) || IsWeChat(image) || WallpaperEngine.IsPlayer(image);

    internal static uint PrimaryProcess(string? image, IReadOnlySet<uint> pids, IReadOnlyList<OpenWindow> windows)
    {
        if (ShellApps.IsNetEaseCloudMusic(image))
        {
            uint player = NativeWindows.FindNetEasePlayer()?.ProcessId ?? 0;
            if (pids.Contains(player))
                return player;
        }

        if (IsWeChat(image))
            foreach (string name in new[] { "WeixinMainWndForPC", "WeChatMainWndForPC" })
            {
                uint pid = NativeWindows.FindProcessByWindowClass(pids, name);
                if (pid != 0)
                    return pid;
            }

        if (pids.Count == 1)
            return pids.Single();
        var candidates = windows.Where(window => pids.Contains(window.ProcessId) &&
            ShellApps.SameId(window.ImagePath, image)).Select(window => window.ProcessId).Distinct().Take(2).ToArray();
        if (candidates.Length == 1)
            return candidates[0];
        var roots = NativeWindows.RootProcessIds(pids);
        return roots.Length == 1 ? roots[0] : 0;
    }
}
