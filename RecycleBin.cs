using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Pudding;

internal readonly record struct RecycleBinStatus(long Items, long Bytes)
{
    internal bool IsEmpty => Items <= 0;
}

internal static class RecycleBin
{
    private const uint SiidRecycler = 31;
    private const uint SiidRecyclerFull = 32;
    private const uint ShgsiIcon = 0x000000100;
    private const uint ShgsiLargeIcon = 0x000000000;
    private const uint FoDelete = 3;
    private const ushort FofAllowUndo = 0x0040;
    private const ushort FofNoConfirmation = 0x0010;

    private static ImageSource? _emptyIcon;
    private static ImageSource? _fullIcon;

    internal static RecycleBinStatus Query()
    {
        var info = new ShQueryRbInfo { Size = Marshal.SizeOf<ShQueryRbInfo>() };
        if (SHQueryRecycleBinW(null, ref info) != 0)
            return default;
        return new RecycleBinStatus(Math.Max(0, info.NumItems), Math.Max(0, info.SizeInBytes));
    }

    internal static ImageSource? Icon(bool full)
    {
        ref ImageSource? cache = ref (full ? ref _fullIcon : ref _emptyIcon);
        if (cache is not null)
            return cache;

        var info = new ShStockIconInfo { Size = (uint)Marshal.SizeOf<ShStockIconInfo>() };
        if (SHGetStockIconInfo(full ? SiidRecyclerFull : SiidRecycler, ShgsiIcon | ShgsiLargeIcon, ref info) != 0 ||
            info.Icon == 0)
            return null;

        try
        {
            var source = Imaging.CreateBitmapSourceFromHIcon(info.Icon, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
            source.Freeze();
            cache = source;
            return source;
        }
        finally
        {
            DestroyIcon(info.Icon);
        }
    }

    internal static bool Open() => DesktopShell.Launch("explorer.exe", "shell:RecycleBinFolder");

    internal static bool Empty(nint ownerWindow)
    {
        int hr = SHEmptyRecycleBinW(ownerWindow, null, 0);
        return hr == 0;
    }

    internal static bool MoveToRecycleBin(nint ownerWindow, IEnumerable<string> paths)
    {
        var items = paths.Where(path => !string.IsNullOrWhiteSpace(path)).ToArray();
        if (items.Length == 0)
            return false;

        string doubleNullTerminated = string.Join('\0', items) + "\0\0";
        var op = new ShFileOpStruct
        {
            Hwnd = ownerWindow,
            Func = FoDelete,
            From = doubleNullTerminated,
            Flags = (ushort)(FofAllowUndo | FofNoConfirmation)
        };
        return SHFileOperationW(ref op) == 0 && !op.AnyOperationsAborted;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ShQueryRbInfo
    {
        internal int Size;
        internal long SizeInBytes;
        internal long NumItems;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ShStockIconInfo
    {
        internal uint Size;
        internal nint Icon;
        internal int SysImageIndex;
        internal int IconIndex;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)]
        internal string Path;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ShFileOpStruct
    {
        internal nint Hwnd;
        internal uint Func;
        [MarshalAs(UnmanagedType.LPWStr)]
        internal string From;
        [MarshalAs(UnmanagedType.LPWStr)]
        internal string? To;
        internal ushort Flags;
        [MarshalAs(UnmanagedType.Bool)]
        internal bool AnyOperationsAborted;
        internal nint NameMappings;
        [MarshalAs(UnmanagedType.LPWStr)]
        internal string? ProgressTitle;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHQueryRecycleBinW(string? rootPath, ref ShQueryRbInfo info);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHGetStockIconInfo(uint siid, uint flags, ref ShStockIconInfo info);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHEmptyRecycleBinW(nint hwnd, string? rootPath, uint flags);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHFileOperationW(ref ShFileOpStruct fileOp);

    [DllImport("user32.dll")]
    private static extern bool DestroyIcon(nint icon);
}
