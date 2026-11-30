using Microsoft.Win32.SafeHandles;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
using System.Xml.Linq;

namespace Pudding;

internal sealed record WifiNetwork(Guid Interface, byte[] Ssid, string Name, string Profile, int Signal,
    bool Connected, bool Connectable, bool Secured, int Authentication, int Cipher)
{
    internal bool HasProfile => Profile.Length > 0;
    internal bool NeedsPassword => Secured && !HasProfile;
    internal bool CanConnect => Connectable && (HasProfile || (!Secured && Authentication == 1 && Cipher == 0) ||
        (Secured && (Authentication, Cipher) is (4, 2 or 4) or (7, 2 or 4) or (9, 4)));
}

internal static class WifiNetworks
{
    private const uint AccessDenied = 5;
    private const int Infrastructure = 1;
    private const uint ScanComplete = 7;
    private const uint ScanFailed = 8;
    private const uint ConnectionComplete = 10;
    private const uint AutoConfigNotifications = 8;

    internal static async Task<IReadOnlyList<WifiNetwork>> ScanAsync(CancellationToken token)
    {
        using var client = Open();
        var interfaces = Interfaces(client);
        foreach (Guid adapter in interfaces)
        {
            // Register first so a fast scan cannot finish before we begin listening.
            await WaitForNotification(client, adapter, ScanComplete, ScanFailed,
                () => Check(WlanScan(client, in adapter, 0, 0, 0)), TimeSpan.FromSeconds(5), token);
        }
        return interfaces.SelectMany(adapter => Networks(client, adapter))
            .GroupBy(network => (Convert.ToHexString(network.Ssid), network.Authentication, network.Secured))
            .Select(group => group.OrderByDescending(n => n.Connected).ThenByDescending(n => n.HasProfile)
                .ThenByDescending(n => n.Connectable).ThenByDescending(n => n.Signal).First())
            .OrderByDescending(n => n.Connected).ThenByDescending(n => n.Signal).ThenBy(n => n.Name).ToArray();
    }

    internal static async Task<bool> ConnectAsync(WifiNetwork network, string password)
    {
        string profile = network.HasProfile ? network.Profile : MakeProfile(network, password);
        using var client = Open();
        var adapter = network.Interface;
        var parameters = new ConnectionParameters { Mode = network.HasProfile ? 0 : 1, Profile = profile, BssType = Infrastructure };
        return await WaitForNotification(client, adapter, ConnectionComplete, ConnectionComplete,
            () => Check(WlanConnect(client, in adapter, in parameters, 0)), TimeSpan.FromSeconds(24), CancellationToken.None,
            profileName: network.HasProfile ? network.Profile : ProfileName(network));
    }

    private static async Task<bool> WaitForNotification(WlanHandle client, Guid adapter, uint success, uint failure,
        Action start, TimeSpan timeout, CancellationToken token, string? profileName = null)
    {
        var completion = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        Notification callback = (ref NotificationData data, nint _) =>
        {
            if (data.Interface != adapter || data.Source != AutoConfigNotifications || (data.Code != success && data.Code != failure))
                return;
            if (profileName is not null)
            {
                if (data.Payload == 0 || data.Size < Marshal.SizeOf<ConnectionNotification>())
                    return;
                var connection = Marshal.PtrToStructure<ConnectionNotification>(data.Payload);
                if (!string.Equals(connection.Profile, profileName, StringComparison.Ordinal))
                    return;
                completion.TrySetResult(connection.Reason == 0);
            }
            else
            {
                completion.TrySetResult(data.Code == success);
            }
        };
        client.Callback = callback;
        Check(WlanRegisterNotification(client, AutoConfigNotifications, false, callback, 0, 0, out _));
        try
        {
            token.ThrowIfCancellationRequested();
            start();
            return await completion.Task.WaitAsync(timeout, token);
        }
        catch (TimeoutException)
        {
            return false;
        }
        finally
        {
            WlanRegisterNotification(client, 0, false, null, 0, 0, out _);
        }
    }

    internal static string MakeProfile(WifiNetwork network, string password)
    {
        if (!network.CanConnect || network.HasProfile)
            throw new InvalidOperationException("此网络需要 Windows 中已有的连接配置。");

        var (authentication, encryption) = (network.Authentication, network.Cipher) switch
        {
            (1, 0) => ("open", "none"),
            (4, 2) => ("WPAPSK", "TKIP"),
            (4, 4) => ("WPAPSK", "AES"),
            (7, 2) => ("WPA2PSK", "TKIP"),
            (7, 4) => ("WPA2PSK", "AES"),
            (9, 4) => ("WPA3SAE", "AES"),
            _ => throw new InvalidOperationException("此网络的安全类型需要已有连接配置。")
        };

        bool rawKey = network.Authentication != 9 && password.Length == 64 && password.All(Uri.IsHexDigit);
        if (network.Secured && !rawKey && (password.Length is < 8 or > 63 || password.Any(c => c < ' ' || c > '~')))
            throw new ArgumentException("请输入 8 到 63 位可打印字符的 Wi-Fi 密码。", nameof(password));

        XNamespace ns = "http://www.microsoft.com/networking/WLAN/profile/v1";
        var profile = new XElement(ns + "WLANProfile", new XElement(ns + "name", ProfileName(network)),
            new XElement(ns + "SSIDConfig", new XElement(ns + "SSID", new XElement(ns + "hex", Convert.ToHexString(network.Ssid)))),
            new XElement(ns + "connectionType", "ESS"), new XElement(ns + "connectionMode", "manual"),
            new XElement(ns + "MSM", new XElement(ns + "security",
                new XElement(ns + "authEncryption", new XElement(ns + "authentication", authentication),
                    new XElement(ns + "encryption", encryption), new XElement(ns + "useOneX", "false")),
                network.Secured ? new XElement(ns + "sharedKey", new XElement(ns + "keyType", rawKey ? "networkKey" : "passPhrase"),
                    new XElement(ns + "protected", "false"), new XElement(ns + "keyMaterial", password)) : null)));
        return profile.ToString(SaveOptions.DisableFormatting);
    }

    private static string ProfileName(WifiNetwork network) => string.IsNullOrWhiteSpace(network.Name) || network.Name.Any(char.IsControl)
        ? Convert.ToHexString(network.Ssid) : network.Name;

    private static Guid[] Interfaces(WlanHandle client)
    {
        Check(WlanEnumInterfaces(client, 0, out nint buffer));
        try
        {
            int count = Marshal.ReadInt32(buffer);
            int size = Marshal.SizeOf<InterfaceInfo>();
            var adapters = new Guid[count];
            for (int i = 0; i < count; i++)
                adapters[i] = Marshal.PtrToStructure<InterfaceInfo>(buffer + 8 + i * size).Id;
            return adapters;
        }
        finally { WlanFreeMemory(buffer); }
    }

    private static List<WifiNetwork> Networks(WlanHandle client, Guid adapter)
    {
        Check(WlanGetAvailableNetworkList(client, in adapter, 0, 0, out nint buffer));
        try
        {
            int count = Marshal.ReadInt32(buffer);
            int size = Marshal.SizeOf<AvailableNetwork>();
            var networks = new List<WifiNetwork>(count);
            for (int i = 0; i < count; i++)
            {
                var item = Marshal.PtrToStructure<AvailableNetwork>(buffer + 8 + i * size);
                if (item.BssType != Infrastructure || item.Ssid.Length is 0 or > 32)
                    continue;
                byte[] ssid = item.Ssid.Bytes[..(int)item.Ssid.Length];
                string name = Encoding.UTF8.GetString(ssid);
                networks.Add(new WifiNetwork(adapter, ssid, name, item.Profile, (int)item.Signal, (item.Flags & 1) != 0,
                    item.Connectable, item.Secured, item.Authentication, item.Cipher));
            }
            return networks;
        }
        finally { WlanFreeMemory(buffer); }
    }

    private static WlanHandle Open()
    {
        Check(WlanOpenHandle(2, 0, out _, out WlanHandle handle));
        return handle;
    }

    private static void Check(uint error)
    {
        if (error == AccessDenied)
            throw new UnauthorizedAccessException("Windows 未允许读取 Wi-Fi。扫描附近网络需要位置权限。");
        if (error != 0)
            throw new Win32Exception((int)error);
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct InterfaceInfo
    {
        internal Guid Id;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] internal string Description;
        internal int State;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Ssid
    {
        internal uint Length;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 32)] internal byte[] Bytes;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct AvailableNetwork
    {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] internal string Profile;
        internal Ssid Ssid;
        internal int BssType;
        internal uint BssidCount;
        [MarshalAs(UnmanagedType.Bool)] internal bool Connectable;
        internal uint NotConnectableReason, PhyCount;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 8)] internal int[] PhyTypes;
        [MarshalAs(UnmanagedType.Bool)] internal bool MorePhyTypes;
        internal uint Signal;
        [MarshalAs(UnmanagedType.Bool)] internal bool Secured;
        internal int Authentication, Cipher;
        internal uint Flags, Reserved;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ConnectionParameters
    {
        internal int Mode;
        internal string Profile;
        internal nint Ssid, Bssids;
        internal int BssType;
        internal uint Flags;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct NotificationData
    {
        internal uint Source, Code;
        internal Guid Interface;
        internal uint Size;
        internal nint Payload;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ConnectionNotification
    {
        internal int Mode;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] internal string Profile;
        internal Ssid Ssid;
        internal int BssType;
        [MarshalAs(UnmanagedType.Bool)] internal bool Secured;
        internal uint Reason;
    }

    [UnmanagedFunctionPointer(CallingConvention.Winapi)]
    private delegate void Notification(ref NotificationData data, nint context);

    private sealed class WlanHandle() : SafeHandleZeroOrMinusOneIsInvalid(true)
    {
        internal Notification? Callback { get; set; }

        protected override bool ReleaseHandle()
        {
            bool released = WlanCloseHandle(handle, 0) == 0;
            GC.KeepAlive(Callback);
            return released;
        }
    }

    [DllImport("wlanapi.dll")] private static extern uint WlanOpenHandle(uint version, nint reserved, out uint actualVersion, out WlanHandle client);
    [DllImport("wlanapi.dll")] private static extern uint WlanCloseHandle(nint client, nint reserved);
    [DllImport("wlanapi.dll")] private static extern uint WlanEnumInterfaces(WlanHandle client, nint reserved, out nint interfaces);
    [DllImport("wlanapi.dll")] private static extern void WlanFreeMemory(nint buffer);
    [DllImport("wlanapi.dll")] private static extern uint WlanScan(WlanHandle client, in Guid adapter, nint ssid, nint information, nint reserved);
    [DllImport("wlanapi.dll")] private static extern uint WlanGetAvailableNetworkList(WlanHandle client, in Guid adapter, uint flags, nint reserved, out nint networks);
    [DllImport("wlanapi.dll")] private static extern uint WlanConnect(WlanHandle client, in Guid adapter, in ConnectionParameters parameters, nint reserved);
    [DllImport("wlanapi.dll")] private static extern uint WlanRegisterNotification(WlanHandle client, uint source,
        [MarshalAs(UnmanagedType.Bool)] bool ignoreDuplicates, Notification? callback, nint context, nint reserved, out uint previousSource);
}
