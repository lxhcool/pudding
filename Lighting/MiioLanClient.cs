using System.Buffers.Binary;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace Pudding.Lighting;

// Native implementation of the public miIO UDP packet format.
// Protocol reference: rytilahti/python-miio (MIT), miio/protocol.py.
internal sealed class MiioLanClient : IDisposable
{
    private sealed record Credentials(string DeviceId, string Address, string Token);
    private sealed class Connection(Credentials credentials) : IDisposable
    {
        internal readonly Credentials Credentials = credentials;
        internal readonly SemaphoreSlim Gate = new(1, 1);
        internal UdpClient? Socket;
        internal uint Stamp;
        internal long StampAt, HandshakeAt;
        internal DateTime RetryAfter;
        internal double? Milliseconds;
        public void Dispose() => Socket?.Dispose();
    }
    private readonly ConcurrentDictionary<string, Connection> _connections = new();
    private readonly string _path = Path.Combine(LightingAccountStore.DirectoryPath, "lan.dat");
    private int _requestId = Random.Shared.Next(100, 8000);
    internal MiioLanClient()
    {
        try
        {
            if (!File.Exists(_path)) return;
            var saved = JsonSerializer.Deserialize<Credentials[]>(LightingAccountStore.Protect(File.ReadAllBytes(_path), false));
            foreach (var item in saved ?? []) Register(item.DeviceId, item.Address, item.Token, false);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException or System.ComponentModel.Win32Exception) { }
    }
    internal bool HasHints => _connections.Count > 0;
    internal bool HasHint(string id) => _connections.ContainsKey(id);
    internal bool Ready(string id) => _connections.TryGetValue(id, out var c) && c.Milliseconds.HasValue && c.RetryAfter <= DateTime.UtcNow;
    internal double? Latency(string id) => _connections.TryGetValue(id, out var c) ? c.Milliseconds : null;
    internal void Register(string id, string address, string token, bool save = true)
    {
        if (!uint.TryParse(id, out _) || !IPAddress.TryParse(address, out var ip) || !IsPrivate(ip) || token.Length != 32 || !token.All(Uri.IsHexDigit) || token.All(c => c == '0') || token.All(c => c is 'f' or 'F')) return;
        if (_connections.TryGetValue(id, out var current))
        {
            if (current.Credentials.Address == address && current.Credentials.Token == token) return;
            current.Dispose();
        }
        _connections[id] = new(new(id, address, token));
        if (!save) return;
        try
        {
            Directory.CreateDirectory(LightingAccountStore.DirectoryPath);
            byte[] data = JsonSerializer.SerializeToUtf8Bytes(_connections.Values.Select(c => c.Credentials).ToArray());
            File.WriteAllBytes(_path, LightingAccountStore.Protect(data, true));
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or System.ComponentModel.Win32Exception) { }
    }
    internal async Task<JsonElement?> TrySendAsync(string id, string method, object parameters, CancellationToken token)
    {
        if (!_connections.TryGetValue(id, out var connection) || connection.RetryAfter > DateTime.UtcNow) return null;
        await connection.Gate.WaitAsync(token);
        try
        {
            if (connection.RetryAfter > DateTime.UtcNow) return null;
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
            timeout.CancelAfter(TimeSpan.FromMilliseconds(850));
            uint deviceId = uint.Parse(id);
            var watch = Stopwatch.StartNew();
            if (connection.Socket is null)
            {
                IPAddress address = IPAddress.Parse(connection.Credentials.Address);
                connection.Socket = new UdpClient(new IPEndPoint(FindLocalAddress(address), 0));
                connection.Socket.Connect(address, 54321);
            }
            var socket = connection.Socket;
            if (connection.HandshakeAt == 0 || Stopwatch.GetElapsedTime(connection.HandshakeAt) > TimeSpan.FromMinutes(2))
            {
                byte[] hello = Enumerable.Repeat((byte)255, 32).ToArray();
                hello[0] = 0x21; hello[1] = 0x31; hello[2] = 0; hello[3] = 32;
                await socket.SendAsync(hello, timeout.Token);
                while (true)
                {
                    byte[] reply = (await socket.ReceiveAsync(timeout.Token)).Buffer;
                    if (reply.Length != 32 || reply[0] != 0x21 || reply[1] != 0x31) continue;
                    if (BinaryPrimitives.ReadUInt32BigEndian(reply.AsSpan(8)) != deviceId) throw new InvalidDataException("Local device identity did not match.");
                    connection.Stamp = BinaryPrimitives.ReadUInt32BigEndian(reply.AsSpan(12));
                    connection.StampAt = connection.HandshakeAt = Stopwatch.GetTimestamp();
                    break;
                }
            }
            int requestId = Interlocked.Increment(ref _requestId);
            uint stamp = connection.Stamp + (uint)Stopwatch.GetElapsedTime(connection.StampAt).TotalSeconds + 1;
            byte[] deviceToken = Convert.FromHexString(connection.Credentials.Token);
            byte[] packet = Encode(deviceId, stamp, JsonSerializer.Serialize(new { id = requestId, method, @params = parameters }), deviceToken);
            await socket.SendAsync(packet, timeout.Token);
            while (true)
            {
                byte[] reply = (await socket.ReceiveAsync(timeout.Token)).Buffer;
                if (reply.Length <= 32) continue;
                var root = Decode(reply, deviceId, deviceToken);
                if (!root.TryGetProperty("id", out var replyId) || replyId.GetInt32() != requestId) continue;
                if (root.TryGetProperty("error", out _)) throw new InvalidDataException("Local command was not accepted.");
                if (!root.TryGetProperty("result", out var result)) throw new InvalidDataException("Missing local command result.");
                connection.Stamp = BinaryPrimitives.ReadUInt32BigEndian(reply.AsSpan(12));
                connection.StampAt = Stopwatch.GetTimestamp();
                connection.Milliseconds = watch.Elapsed.TotalMilliseconds;
                return result.Clone();
            }
        }
        catch (Exception e) when (e is SocketException or IOException or CryptographicException or JsonException or OperationCanceledException or InvalidOperationException)
        {
            if (token.IsCancellationRequested) throw;
            connection.RetryAfter = DateTime.UtcNow.AddSeconds(10);
            connection.Milliseconds = null;
            connection.Socket?.Dispose(); connection.Socket = null; connection.HandshakeAt = 0;
            return null;
        }
        finally { connection.Gate.Release(); }
    }
    internal static byte[] Encode(uint id, uint stamp, string json, byte[] token)
    {
        using var aes = Aes.Create();
        aes.Key = MD5.HashData(token); aes.IV = MD5.HashData([.. aes.Key, .. token]);
        byte[] encrypted = aes.EncryptCbc(Encoding.UTF8.GetBytes(json + "\0"), aes.IV, PaddingMode.PKCS7);
        byte[] packet = new byte[32 + encrypted.Length];
        packet[0] = 0x21; packet[1] = 0x31;
        BinaryPrimitives.WriteUInt16BigEndian(packet.AsSpan(2), checked((ushort)packet.Length));
        BinaryPrimitives.WriteUInt32BigEndian(packet.AsSpan(8), id);
        BinaryPrimitives.WriteUInt32BigEndian(packet.AsSpan(12), stamp);
        encrypted.CopyTo(packet, 32);
        MD5.HashData([.. packet.AsSpan(0, 16), .. token, .. encrypted]).CopyTo(packet, 16);
        return packet;
    }
    internal static JsonElement Decode(byte[] packet, uint id, byte[] token)
    {
        if (packet.Length <= 32 || packet[0] != 0x21 || packet[1] != 0x31 || BinaryPrimitives.ReadUInt16BigEndian(packet.AsSpan(2)) != packet.Length || BinaryPrimitives.ReadUInt32BigEndian(packet.AsSpan(8)) != id)
            throw new InvalidDataException("Invalid local packet identity or length.");
        byte[] expected = MD5.HashData([.. packet.AsSpan(0, 16), .. token, .. packet.AsSpan(32)]);
        if (!CryptographicOperations.FixedTimeEquals(expected, packet.AsSpan(16, 16))) throw new CryptographicException("Invalid local packet checksum.");
        using var aes = Aes.Create();
        aes.Key = MD5.HashData(token); aes.IV = MD5.HashData([.. aes.Key, .. token]);
        byte[] plain = aes.DecryptCbc(packet.AsSpan(32), aes.IV, PaddingMode.PKCS7);
        using var document = JsonDocument.Parse(Encoding.UTF8.GetString(plain).TrimEnd('\0'));
        return document.RootElement.Clone();
    }
    private static bool IsPrivate(IPAddress address)
    {
        byte[] b = address.GetAddressBytes();
        return b.Length == 4 && (b[0] == 10 || b[0] == 172 && b[1] is >= 16 and <= 31 || b[0] == 192 && b[1] == 168 || b[0] == 169 && b[1] == 254);
    }
    private static IPAddress FindLocalAddress(IPAddress target)
    {
        var wanted = target.GetAddressBytes();
        foreach (var adapter in NetworkInterface.GetAllNetworkInterfaces().Where(n => n.OperationalStatus == OperationalStatus.Up))
            foreach (var local in adapter.GetIPProperties().UnicastAddresses.Where(a => a.Address.AddressFamily == AddressFamily.InterNetwork))
            {
                byte[] address = local.Address.GetAddressBytes(), mask = local.IPv4Mask.GetAddressBytes();
                if (Enumerable.Range(0, 4).All(i => (address[i] & mask[i]) == (wanted[i] & mask[i]))) return local.Address;
            }
        return IPAddress.Any;
    }
    public void Dispose() { foreach (var item in _connections.Values) item.Dispose(); }
}
