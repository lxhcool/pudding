using System.ComponentModel;
using System.Diagnostics;
using System.IO;

namespace Pudding;

internal static class WallpaperEngine
{
    private static readonly string[] Executables = ["wallpaper64", "wallpaper32"];

    internal static bool IsPlayer(string? path) => path is not null &&
        string.Equals(Path.GetFileName(Path.GetDirectoryName(path)), "wallpaper_engine", StringComparison.OrdinalIgnoreCase) &&
        Executables.Contains(Path.GetFileNameWithoutExtension(path), StringComparer.OrdinalIgnoreCase) &&
        string.Equals(Path.GetExtension(path), ".exe", StringComparison.OrdinalIgnoreCase);

    internal static bool SameInstallation(DockApp player, string? image)
    {
        if (!IsPlayer(player.ImagePath) || image is null)
            return false;
        string root = Path.GetDirectoryName(player.ImagePath!)!;
        return string.Equals(image, Path.Combine(root, "bin", "wallpaperui.exe"), StringComparison.OrdinalIgnoreCase) ||
            IsPlayer(image) && string.Equals(root, Path.GetDirectoryName(image), StringComparison.OrdinalIgnoreCase);
    }

    internal static DockApp? FindRunning()
    {
        using var current = Process.GetCurrentProcess();
        int currentSession = current.SessionId;
        foreach (string name in Executables)
        {
            var processes = Process.GetProcessesByName(name);
            try
            {
                foreach (var process in processes)
                {
                    try
                    {
                        if (process.SessionId == currentSession && process.MainModule?.FileName is { } path && IsPlayer(path))
                            return new DockApp(path, "Wallpaper Engine", path, path, Background: true);
                    }
                    catch (Exception error) when (error is Win32Exception or InvalidOperationException or NotSupportedException) { }
                }
            }
            finally
            {
                foreach (var process in processes)
                    process.Dispose();
            }
        }
        return null;
    }

    internal static bool OpenBrowser(DockApp app)
    {
        if (!IsPlayer(app.ImagePath))
            return false;
        string root = Path.GetDirectoryName(app.ImagePath!)!;
        string browser = Path.Combine(root, "bin", "wallpaperui.exe");
        return File.Exists(browser) && Start(browser, root);
    }

    internal static bool Control(DockApp app, string command) => IsPlayer(app.ImagePath) &&
        NativeWindows.HasRunningAppImage(app.ImagePath!) && Start(app.ImagePath!, Path.GetDirectoryName(app.ImagePath!)!, command);

    private static bool Start(string filename, string directory, string? command = null) =>
        DesktopShell.Launch(filename, command is null ? "" : "-control " + command, workingDirectory: directory);
}
