using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using Microsoft.Win32.SafeHandles;

namespace Pudding;

internal readonly record struct LyricPosition(long SongId, long Milliseconds);

internal sealed class NetEaseLyricClock : IDisposable
{
    // Each x64 layout is enabled only for its exact cloudmusic.dll build.
    private static readonly Layout Layout42 = new(
        "557D7706DEDC8556A8BD279D4DFE2BC05B80AD729A8749CACCD9E29916935493", 0x21A74D8, 0x2214778, 0x2213A70);
    private static readonly Layout Layout44 = new(
        "F147C31D98608282AE15AC4D866C68F6F0214326646F533B56C99C437778CB35", 0x2196268, 0x2203398, 0x2202690);
    private static readonly int[] SongIdPointerOffsets = [0, 0x10, 0, 0x10, 0x68];
    private const uint ReadAccess = 0x1010; // PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ
    private readonly object _sync = new();
    private readonly byte[] _buffer = new byte[16];
    private SafeProcessHandle? _handle;
    private Layout? _layout;
    private nint _module;
    private uint _pid;
    private long _nextAttach;
    private bool _disposed;

    internal LyricPosition? Read(uint pid)
    {
        lock (_sync)
        {
            if (_disposed || !Attach(pid) || _layout is not { } layout)
                return null;

            long track = ReadSongId(layout.SongId);
            double position = ReadSeconds(layout.Position);
            double duration = ReadSeconds(layout.Duration);
            if (track == 0 || !double.IsFinite(position) || !double.IsFinite(duration) || position < 0 ||
                duration is <= 0 or > 86400 || position > duration + 0.25 || ReadSongId(layout.SongId) != track)
                return null;
            return new LyricPosition(track, (long)Math.Round(position * 1000));
        }
    }

    private bool Attach(uint pid)
    {
        if (pid != _pid)
        {
            _handle?.Dispose();
            _handle = null;
            _layout = null;
            _pid = pid;
            _nextAttach = 0;
        }
        if (_handle is not null)
            return true;
        if (pid == 0 || Environment.TickCount64 < _nextAttach || !NativeWindows.IsNetEaseProcessRunning(pid))
            return false;

        _nextAttach = Environment.TickCount64 + 5000;
        try
        {
            using var process = Process.GetProcessById((int)pid);
            var layout = process.MainModule?.FileVersionInfo.ProductVersion switch
            {
                "3.1.42.205594" => Layout42,
                "3.1.44.205670" => Layout44,
                _ => null
            };
            if (layout is null)
            {
                _nextAttach = long.MaxValue;
                return false;
            }

            foreach (ProcessModule module in process.Modules)
            {
                if (!string.Equals(module.ModuleName, "cloudmusic.dll", StringComparison.OrdinalIgnoreCase) ||
                    module.ModuleMemorySize < layout.Duration + sizeof(double))
                    continue;

                using var file = File.OpenRead(module.FileName);
                if (Convert.ToHexString(SHA256.HashData(file)) != layout.Hash)
                {
                    _nextAttach = long.MaxValue;
                    return false;
                }

                var handle = OpenProcess(ReadAccess, false, pid);
                if (handle.IsInvalid)
                {
                    handle.Dispose();
                    return false;
                }
                _module = module.BaseAddress;
                _layout = layout;
                _handle = handle;
                return true;
            }
        }
        catch (Exception error) when (error is Win32Exception or IOException or UnauthorizedAccessException or ArgumentException or InvalidOperationException) { }
        return false;
    }

    private long ReadSongId(int songIdOffset)
    {
        nint address = _module + songIdOffset;
        foreach (int offset in SongIdPointerOffsets)
        {
            if (!ReadBytes(address + offset, sizeof(long)))
                return 0;
            address = (nint)BitConverter.ToInt64(_buffer);
        }
        if (!ReadBytes(address, _buffer.Length))
            return 0;

        long id = 0;
        int digits = 0;
        while (digits < _buffer.Length && _buffer[digits] is >= (byte)'0' and <= (byte)'9')
            id = id * 10 + _buffer[digits++] - '0';
        return digits is >= 1 and < 16 ? id : 0;
    }

    private sealed record Layout(string Hash, int Position, int Duration, int SongId);

    private double ReadSeconds(int offset) => ReadBytes(_module + offset, sizeof(double)) ? BitConverter.ToDouble(_buffer) : double.NaN;

    private bool ReadBytes(nint address, int count) => address > 0x10000 && _handle is not null &&
        ReadProcessMemory(_handle, address, _buffer, (nuint)count, out nuint read) && read == (nuint)count;

    public void Dispose()
    {
        lock (_sync)
        {
            _disposed = true;
            _handle?.Dispose();
            _handle = null;
        }
    }

    [DllImport("kernel32.dll")]
    private static extern SafeProcessHandle OpenProcess(uint access, bool inherit, uint pid);

    [DllImport("kernel32.dll")]
    private static extern bool ReadProcessMemory(SafeProcessHandle process, nint address, [Out] byte[] buffer, nuint count, out nuint read);
}
