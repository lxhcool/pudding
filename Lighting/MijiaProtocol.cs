using System.Buffers.Binary;
using System.IO;
using System.IO.Compression;
using System.Security.Cryptography;
using System.Text;

namespace Pudding.Lighting;

// Xiaomi's cloud wire format; signing follows the public miIO/MIoT protocol.
internal static class MijiaProtocol
{
    internal static string Nonce()
    {
        byte[] bytes = RandomNumberGenerator.GetBytes(12);
        BinaryPrimitives.WriteInt32BigEndian(bytes.AsSpan(8), (int)(DateTimeOffset.UtcNow.ToUnixTimeSeconds() / 60));
        return Convert.ToBase64String(bytes);
    }
    internal static byte[] SignedNonce(string secret, string nonce) =>
        SHA256.HashData([.. Convert.FromBase64String(secret), .. Convert.FromBase64String(nonce)]);

    private static string Signature(string path, byte[] key, IEnumerable<KeyValuePair<string, string>> values) =>
        Convert.ToBase64String(SHA1.HashData(Encoding.UTF8.GetBytes(string.Join("&", new[] { "POST", path }
            .Concat(values.Select(p => p.Key + "=" + p.Value)).Append(Convert.ToBase64String(key))))));

    internal static Dictionary<string, string> Encode(string path, string data, string secret, string nonce)
    {
        byte[] key = SignedNonce(secret, nonce);
        var plain = new Dictionary<string, string> { ["data"] = data };
        plain["rc4_hash__"] = Signature(path, key, plain);
        var encoded = plain.ToDictionary(p => p.Key, p => Convert.ToBase64String(Rc4(key, Encoding.UTF8.GetBytes(p.Value))));
        encoded["signature"] = Signature(path, key, encoded);
        encoded["ssecurity"] = secret;
        encoded["_nonce"] = nonce;
        return encoded;
    }
    internal static string Decode(string payload, string secret, string nonce)
    {
        byte[] bytes = Rc4(SignedNonce(secret, nonce), Convert.FromBase64String(payload));
        if (bytes.Length >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b)
        {
            using var input = new MemoryStream(bytes);
            using var gzip = new GZipStream(input, CompressionMode.Decompress);
            using var reader = new StreamReader(gzip, Encoding.UTF8);
            return reader.ReadToEnd();
        }
        return Encoding.UTF8.GetString(bytes);
    }
    private static byte[] Rc4(byte[] key, byte[] input)
    {
        var state = Enumerable.Range(0, 256).Select(n => (byte)n).ToArray();
        int j = 0;
        for (int n = 0; n < 256; n++)
        { j = (j + state[n] + key[n % key.Length]) & 255; (state[n], state[j]) = (state[j], state[n]); }
        byte[] result = new byte[input.Length];
        int i = 0; j = 0;
        for (int n = 0; n < 1024 + input.Length; n++)
        {
            i = (i + 1) & 255; j = (j + state[i]) & 255;
            (state[i], state[j]) = (state[j], state[i]);
            byte value = state[(state[i] + state[j]) & 255];
            if (n >= 1024) result[n - 1024] = (byte)(input[n - 1024] ^ value);
        }
        return result;
    }
}
