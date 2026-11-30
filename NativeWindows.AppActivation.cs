using System.Diagnostics;
using System.IO;
using System.Text;

namespace Pudding;

internal static partial class NativeWindows
{
    internal static HashSet<string> RunningBackgroundAppIds(IEnumerable<DockApp> apps)
    {
        var candidates = apps.ToArray();
        var byImage = candidates.Where(app => !string.IsNullOrEmpty(app.ImagePath))
            .ToLookup(app => app.ImagePath!, StringComparer.OrdinalIgnoreCase);
        var imageNames = byImage.Select(image => Path.GetFileNameWithoutExtension(image.Key)).ToHashSet(StringComparer.OrdinalIgnoreCase);
        var packagedIds = candidates.Where(app => app.Id.Contains('!')).Select(app => app.Id).ToHashSet(StringComparer.OrdinalIgnoreCase);
        var running = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        if ((imageNames.Count == 0 && packagedIds.Count == 0) ||
            !ProcessIdToSessionId((uint)Environment.ProcessId, out uint session))
            return running;

        GetWindowThreadProcessId(GetShellWindow(), out uint shellProcess);
        var appId = new StringBuilder(512);
        var processes = Process.GetProcesses();
        try
        {
            foreach (var candidate in processes)
            {
                uint pid = (uint)candidate.Id;
                bool matchingName = imageNames.Contains(candidate.ProcessName);
                if (pid == Environment.ProcessId || pid == shellProcess || (!matchingName && packagedIds.Count == 0) ||
                    !ProcessIdToSessionId(pid, out uint candidateSession) || candidateSession != session)
                    continue;

                using var process = OpenProcess(QueryLimitedInformation | Synchronize, false, pid);
                if (process.IsInvalid || !IsAppProcessRunning(process))
                    continue;

                if (matchingName && ReadProcessImagePath(process) is { } path)
                    foreach (var app in byImage[path])
                        running.Add(app.Id);

                uint length = (uint)appId.Capacity;
                if (packagedIds.Count > 0 && GetApplicationUserModelId(process, ref length, appId) == 0 &&
                    packagedIds.TryGetValue(appId.ToString(), out string? id))
                    running.Add(id);
            }
        }
        finally
        {
            foreach (var candidate in processes)
                candidate.Dispose();
        }
        return running;
    }

    // A tray application can retain its main window after clearing WS_VISIBLE.
    // Find that window by executable identity, without exposing message/helper windows.
    internal static OpenWindow? FindHiddenAppWindow(string? image)
    {
        if (string.IsNullOrEmpty(image))
            return null;

        var processes = AppProcessIds(image).Where(pid => IsAppProcessImage(pid, image)).ToHashSet();
        var candidates = new List<OpenWindow>();
        EnumWindows((window, _) =>
        {
            GetWindowThreadProcessId(window, out uint pid);
            if (!processes.Contains(pid) || IsWindowVisible(window) ||
                (GetWindowLongW(window, ExStyle) & ExToolWindow) != 0 || GetWindow(window, 4) != 0 ||
                !GetWindowRect(window, out var rect) || rect.Width <= 0 || rect.Height <= 0 ||
                (DwmGetWindowAttribute(window, 14, out uint cloaked, sizeof(uint)) == 0 && cloaked != 0))
                return true;

            // Main windows have a caption or explicitly opt into the taskbar.
            if ((GetWindowLongW(window, -16) & 0x00C00000) != 0x00C00000 &&
                (GetWindowLongW(window, ExStyle) & ExAppWindow) == 0)
                return true;
            var title = new StringBuilder(1024);
            if (GetWindowTextW(window, title, title.Capacity) != 0)
                candidates.Add(new(window, title.ToString(), null, image, pid));
            return true;
        }, 0);
        var taskbarWindows = candidates.Where(window => (GetWindowLongW(window.Handle, ExStyle) & ExAppWindow) != 0).ToArray();
        return taskbarWindows.Length == 1 ? taskbarWindows[0] :
            candidates.Count == 1 ? candidates[0] : null;
    }

    internal static bool IsAppProcessImage(uint pid, string image)
    {
        using var process = OpenProcess(QueryLimitedInformation, false, pid);
        return !process.IsInvalid && pid != Environment.ProcessId &&
            ProcessIdToSessionId((uint)Environment.ProcessId, out uint currentSession) &&
            ProcessIdToSessionId(pid, out uint session) && session == currentSession &&
            string.Equals(ReadProcessImagePath(process), image, StringComparison.OrdinalIgnoreCase);
    }
}
