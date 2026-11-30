using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace Pudding;

internal static class RestartManager
{
    // Keep the native operation off the UI thread, and stop waiting when the
    // process exits or the normal shutdown budget expires. A stalled native
    // shutdown must not prevent the caller from checking windows and processes.
    internal static async Task<bool?> RequestProcessExitAsync(uint pid, SafeProcessHandle process)
    {
        if (!GetProcessTimes(process, out FILETIME started, out _, out _, out _))
            return null;

        var request = new ExitRequest();
        // Only the creation time is captured. Background cleanup never borrows
        // the caller's process handle after this method returns.
        var shutdown = Task.Run(() => request.Run(new UniqueProcess { Id = pid, Started = started }));
        var elapsed = Stopwatch.StartNew();
        while (!shutdown.IsCompleted && elapsed.ElapsedMilliseconds < 1500 && NativeWindows.IsAppProcessRunning(process))
            await Task.Delay(50);
        if (shutdown.IsCompleted)
            return await shutdown;

        _ = CancelAndFinishAsync();
        return false;

        async Task CancelAndFinishAsync()
        {
            try
            {
                // Cancellation can race with RmShutdown starting. Retry while the
                // worker owns its session; Run always ends that session itself.
                while (!shutdown.IsCompleted)
                {
                    await Task.Run(request.Cancel);
                    await Task.WhenAny(shutdown, Task.Delay(100));
                }
                await shutdown;
            }
            catch (Exception error) { Debug.WriteLine(error); }
        }
    }

    private sealed class ExitRequest
    {
        private readonly object _gate = new();
        private uint? _session;
        private bool _cancelled;

        internal bool? Run(UniqueProcess process)
        {
            if (RmStartSession(out uint session, 0, new StringBuilder(33)) != 0)
                return null;
            try
            {
                lock (_gate)
                {
                    _session = session;
                    if (_cancelled) return null;
                }
                if (RmRegisterResources(session, 0, 0, 1, [process], 0, 0) != 0)
                    return null;

                uint count = 1;
                var affected = new ProcessInfo[1];
                if (RmGetList(session, out _, ref count, affected, out _) != 0 || count != 1 ||
                    affected[0].Process.Id != process.Id || !affected[0].Process.Started.Equals(process.Started))
                    return null;

                lock (_gate)
                    if (_cancelled) return null;
                const uint normalShutdown = 0;
                return RmShutdown(session, normalShutdown, 0) == 0;
            }
            finally
            {
                lock (_gate)
                {
                    _session = null;
                    RmEndSession(session);
                }
            }
        }

        internal void Cancel()
        {
            lock (_gate)
            {
                _cancelled = true;
                if (_session is { } session) RmCancelCurrentTask(session);
            }
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct UniqueProcess
    {
        public uint Id;
        public FILETIME Started;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ProcessInfo
    {
        public UniqueProcess Process;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Name;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] public string Service;
        public uint Type;
        public uint Status;
        public uint Session;
        [MarshalAs(UnmanagedType.Bool)] public bool Restartable;
    }

    [DllImport("kernel32.dll")]
    private static extern bool GetProcessTimes(SafeProcessHandle process, out FILETIME created, out FILETIME exited,
        out FILETIME kernel, out FILETIME user);

    [DllImport("rstrtmgr.dll", CharSet = CharSet.Unicode)]
    private static extern uint RmStartSession(out uint session, uint flags, StringBuilder key);

    [DllImport("rstrtmgr.dll", CharSet = CharSet.Unicode)]
    private static extern uint RmRegisterResources(uint session, uint fileCount, nint files, uint processCount,
        UniqueProcess[] processes, uint serviceCount, nint services);

    [DllImport("rstrtmgr.dll", CharSet = CharSet.Unicode)]
    private static extern uint RmGetList(uint session, out uint needed, ref uint count, [In, Out] ProcessInfo[] affected,
        out uint rebootReasons);

    [DllImport("rstrtmgr.dll")]
    private static extern uint RmShutdown(uint session, uint flags, nint callback);

    [DllImport("rstrtmgr.dll")]
    private static extern uint RmCancelCurrentTask(uint session);

    [DllImport("rstrtmgr.dll")]
    private static extern uint RmEndSession(uint session);
}
