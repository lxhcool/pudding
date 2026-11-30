using System.Text;
using Microsoft.Win32.SafeHandles;

namespace Pudding;

internal sealed record NetEasePlayer(nint Window, uint ProcessId, string Caption, IReadOnlyList<nint> Renderers);

internal static partial class NativeWindows
{
    internal static NetEasePlayer? FindNetEasePlayer()
    {
        nint player = 0;
        uint processId = 0;
        var buffer = new StringBuilder(256);
        EnumWindows((window, _) =>
        {
            buffer.Clear();
            if (GetClassNameW(window, buffer, buffer.Capacity) == 0 || !buffer.Equals("OrpheusBrowserHost".AsSpan()) ||
                GetWindowThreadProcessId(window, out uint pid) == 0)
                return true;
            if (!IsNetEaseProcessRunning(pid))
                return true;
            player = window;
            processId = pid;
            return false;
        }, 0);
        if (player == 0)
            return null;

        buffer.Clear();
        buffer.EnsureCapacity(1024);
        GetWindowTextW(player, buffer, buffer.Capacity);
        string caption = buffer.ToString();
        var renderers = new List<nint>();
        EnumChildWindows(player, (window, _) =>
        {
            buffer.Clear();
            if (GetClassNameW(window, buffer, buffer.Capacity) != 0 && buffer.Equals("Chrome_RenderWidgetHostHWND".AsSpan()))
                renderers.Add(window);
            return true;
        }, 0);
        return new NetEasePlayer(player, processId, caption, renderers);
    }

    internal static bool IsNetEaseProcessRunning(uint pid) => NetEaseExecutable(pid) is not null;

    internal static string? NetEaseExecutable(uint pid)
    {
        if (pid == 0 || !ProcessIdToSessionId((uint)Environment.ProcessId, out uint currentSession) ||
            !ProcessIdToSessionId(pid, out uint playerSession) || playerSession != currentSession)
            return null;
        using SafeProcessHandle process = OpenProcess(QueryLimitedInformation | Synchronize, false, pid);
        if (process.IsInvalid || !IsAppProcessRunning(process))
            return null;
        string? path = ReadProcessImagePath(process);
        return ShellApps.IsNetEaseCloudMusic(path) ? path : null;
    }

    internal static uint FindRunningNetEaseProcessId() => AppProcessIds("cloudmusic.exe").FirstOrDefault(IsNetEaseProcessRunning);
}
