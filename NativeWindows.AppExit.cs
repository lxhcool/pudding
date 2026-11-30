using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace Pudding;

internal static partial class NativeWindows
{
    private const uint Synchronize = 0x00100000;
    private const uint ProcessTerminate = 0x0001;
    private const uint Th32csSnapProcess = 0x00000002;
    private const uint WaitTimeout = 258;
    private static readonly string WindowsDirectory =
        Path.TrimEndingDirectorySeparator(Environment.GetFolderPath(Environment.SpecialFolder.Windows)) + Path.DirectorySeparatorChar;

    internal static bool CanExitAppImage(string? image) =>
        !string.IsNullOrEmpty(image) && Path.IsPathFullyQualified(image) &&
        string.Equals(Path.GetExtension(image), ".exe", StringComparison.OrdinalIgnoreCase) &&
        !image.StartsWith(WindowsDirectory, StringComparison.OrdinalIgnoreCase) &&
        !string.Equals(Path.GetFileName(image), "msedgewebview2.exe", StringComparison.OrdinalIgnoreCase);

    internal static bool HasRunningAppImage(string image)
    {
        foreach (uint pid in AppProcessIds(image))
        {
            using var process = OpenAppExitProcess(pid, image);
            if (process is not null && IsAppProcessRunning(process))
                return true;
        }
        return false;
    }

    internal static uint[] AppProcessIds(string image)
    {
        var processes = Process.GetProcessesByName(Path.GetFileNameWithoutExtension(image));
        try
        {
            return processes.Select(process => (uint)process.Id).ToArray();
        }
        finally
        {
            foreach (var process in processes)
                process.Dispose();
        }
    }

    internal static Dictionary<uint, string> PackagedAppProcessImages(string appId)
    {
        var matches = new Dictionary<uint, string>();
        if (!appId.Contains('!') || !ProcessIdToSessionId((uint)Environment.ProcessId, out uint currentSession))
            return matches;

        var identifier = new StringBuilder(512);
        var processes = Process.GetProcesses();
        try
        {
            foreach (var candidate in processes)
            {
                uint pid = (uint)candidate.Id;
                if (pid == Environment.ProcessId || !ProcessIdToSessionId(pid, out uint session) || session != currentSession)
                    continue;

                using var process = OpenProcess(QueryLimitedInformation | Synchronize, false, pid);
                uint length = (uint)identifier.Capacity;
                if (!process.IsInvalid && GetApplicationUserModelId(process, ref length, identifier) == 0 &&
                    ShellApps.SameId(identifier.ToString(), appId) && IsAppProcessRunning(process) &&
                    ReadProcessImagePath(process) is { } image && CanExitAppImage(image))
                    matches.Add(pid, image);
            }
        }
        finally
        {
            foreach (var candidate in processes)
                candidate.Dispose();
        }
        return matches;
    }

    internal static SafeProcessHandle? OpenAppExitProcess(uint pid, string image) =>
        OpenVerifiedAppProcess(pid, image, QueryLimitedInformation | Synchronize);

    internal static bool TerminateAppProcess(uint pid, string image)
    {
        using var handle = OpenVerifiedAppProcess(pid, image, QueryLimitedInformation | Synchronize | ProcessTerminate);
        return handle is not null && TerminateProcess(handle, 0);
    }

    private static SafeProcessHandle? OpenVerifiedAppProcess(uint pid, string image, uint access)
    {
        if (!CanExitAppImage(image) || pid == Environment.ProcessId ||
            !ProcessIdToSessionId((uint)Environment.ProcessId, out uint currentSession) ||
            !ProcessIdToSessionId(pid, out uint session) || session != currentSession)
            return null;

        var handle = OpenProcess(access, false, pid);
        if (!handle.IsInvalid && string.Equals(ReadProcessImagePath(handle), image, StringComparison.OrdinalIgnoreCase) &&
            IsProcessCritical(handle, out bool critical) && !critical)
            return handle;

        handle.Dispose();
        return null;
    }

    internal static uint[] RootProcessIds(IReadOnlySet<uint> processIds)
    {
        if (processIds.Count <= 1)
            return processIds.ToArray();

        var parents = ProcessParents();
        var roots = processIds.Where(pid => !parents.TryGetValue(pid, out uint parent) || parent == pid || !processIds.Contains(parent)).ToArray();
        return roots.Length > 0 ? roots : processIds.ToArray();
    }

    // Include helpers from the same installation only when they descend from a
    // verified application process. Unrelated programs and system services are excluded.
    internal static Dictionary<uint, string> AppProcessImages(IEnumerable<string> images, IReadOnlyDictionary<uint, string>? knownProcesses = null)
    {
        var result = new Dictionary<uint, string>();
        foreach (string image in images.Distinct(StringComparer.OrdinalIgnoreCase).Where(CanExitAppImage))
            foreach (uint pid in AppProcessIds(image))
                if (IsAppProcessImage(pid, image))
                    result.TryAdd(pid, image);

        if (knownProcesses is not null)
            foreach (var pair in knownProcesses)
                if (IsAppProcessImage(pair.Key, pair.Value))
                    result.TryAdd(pair.Key, pair.Value);

        var parents = ProcessParents();
        var pending = new Queue<uint>(result.Keys);
        while (pending.TryDequeue(out uint parent))
        {
            string? directory = Path.GetDirectoryName(result[parent]);
            if (directory is null)
                continue;
            string prefix = Path.TrimEndingDirectorySeparator(directory) + Path.DirectorySeparatorChar;
            foreach (uint child in parents.Where(pair => pair.Value == parent).Select(pair => pair.Key))
            {
                if (result.ContainsKey(child))
                    continue;
                using var process = OpenProcess(QueryLimitedInformation, false, child);
                string? image = process.IsInvalid ? null : ReadProcessImagePath(process);
                if (image is null || !image.StartsWith(prefix, StringComparison.OrdinalIgnoreCase) ||
                    !CanExitAppImage(image) || !IsAppProcessImage(child, image) || !IsProcessChild(parent, process))
                    continue;
                result.Add(child, image);
                pending.Enqueue(child);
            }
        }
        return result;
    }

    private static bool IsProcessChild(uint parent, SafeProcessHandle child)
    {
        using var process = OpenProcess(QueryLimitedInformation, false, parent);
        return !process.IsInvalid && GetProcessTimes(process, out long parentStarted, out _, out _, out _) &&
            GetProcessTimes(child, out long childStarted, out _, out _, out _) && parentStarted <= childStarted;
    }

    private static Dictionary<uint, uint> ProcessParents()
    {
        var parents = new Dictionary<uint, uint>();
        nint snapshot = CreateToolhelp32Snapshot(Th32csSnapProcess, 0);
        if (snapshot == -1)
            return parents;
        try
        {
            var entry = new ProcessEntry32 { Size = (uint)Marshal.SizeOf<ProcessEntry32>() };
            if (Process32FirstW(snapshot, ref entry))
            {
                do
                {
                    parents[entry.ProcessId] = entry.ParentProcessId;
                }
                while (Process32NextW(snapshot, ref entry));
            }
        }
        finally
        {
            CloseHandle(snapshot);
        }
        return parents;
    }

    internal static bool IsAppProcessRunning(SafeProcessHandle process) => WaitForSingleObject(process, 0) == WaitTimeout;

    internal static uint FindProcessByWindowClass(IReadOnlySet<uint> processIds, string className)
    {
        var owners = new HashSet<uint>();
        EnumWindows((window, _) =>
        {
            GetWindowThreadProcessId(window, out uint pid);
            if (processIds.Contains(pid) && ReadWindowClass(window) == className)
                owners.Add(pid);
            return true;
        }, 0);
        return owners.Count == 1 ? owners.Single() : 0;
    }

    internal static string ReadWindowClass(nint window)
    {
        var name = new StringBuilder(256);
        GetClassNameW(window, name, name.Capacity);
        return name.ToString();
    }

    // Owned windows include save dialogs that are deliberately excluded from the Dock window list.
    internal static HashSet<nint> VisibleAppWindows(IReadOnlySet<uint> processIds, IReadOnlyDictionary<nint, uint>? frameOwners = null)
    {
        var windows = new HashSet<nint>();
        EnumWindows((window, _) =>
        {
            GetWindowThreadProcessId(window, out uint pid);
            if (!processIds.Contains(pid) && (frameOwners is null ||
                !frameOwners.TryGetValue(window, out uint owner) || owner != pid))
                return true;

            if (IsWindowVisible(window) && GetWindowRect(window, out var rect) && rect.Width > 0 && rect.Height > 0 &&
                (DwmGetWindowAttribute(window, 14, out uint cloaked, sizeof(uint)) != 0 || cloaked == 0))
                windows.Add(window);
            return true;
        }, 0);
        return windows;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ProcessEntry32
    {
        public uint Size;
        public uint Usage;
        public uint ProcessId;
        public nuint DefaultHeapId;
        public uint ModuleId;
        public uint Threads;
        public uint ParentProcessId;
        public int BasePriority;
        public uint Flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string ExeFile;
    }

    [DllImport("kernel32.dll")]
    private static extern bool ProcessIdToSessionId(uint processId, out uint sessionId);

    [DllImport("kernel32.dll")]
    private static extern bool IsProcessCritical(SafeProcessHandle process, out bool critical);

    [DllImport("kernel32.dll")]
    private static extern uint WaitForSingleObject(SafeProcessHandle handle, uint milliseconds);

    [DllImport("kernel32.dll")]
    private static extern bool TerminateProcess(SafeProcessHandle process, uint exitCode);

    [DllImport("kernel32.dll")]
    private static extern nint CreateToolhelp32Snapshot(uint flags, uint processId);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern bool Process32FirstW(nint snapshot, ref ProcessEntry32 entry);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern bool Process32NextW(nint snapshot, ref ProcessEntry32 entry);

    [DllImport("kernel32.dll")]
    private static extern bool CloseHandle(nint handle);

    [DllImport("kernel32.dll")]
    private static extern bool GetProcessTimes(SafeProcessHandle process, out long created, out long exited,
        out long kernel, out long user);
}
