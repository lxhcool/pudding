using System.Security.Cryptography;

namespace Pudding.Lighting;

internal static class MiioLanChecks
{
    internal static IReadOnlyList<string> Run()
    {
        // Independently generated with Python hashlib + PyCryptodome AES-CBC.
        byte[] token = Enumerable.Range(0, 16).Select(n => (byte)n).ToArray();
        const string json = """{"id":7,"method":"get_properties","params":[{"did":"12345678","siid":2,"piid":2}]}""";
        const string fixture = "213100800000000000bc614e6553f100904af8908e96a442af7ca98e5757a86cb8657c7e35ad4bba388b5df0fd395909d41a1d3ab6f3bacfc75c2804e7a05c7933ccb076367af4cb5c141f0ca54429d2a05dc21fac69c5d750fc2b715b7aa4769ca2246251b09676ded14154152980153b13102432816a1363556a3d2d61d641";
        byte[] packet = MiioLanClient.Encode(12345678, 1700000000, json, token);
        if (!packet.SequenceEqual(Convert.FromHexString(fixture)) || MiioLanClient.Decode(packet, 12345678, token).GetProperty("id").GetInt32() != 7)
            throw new InvalidOperationException("Native miIO packet encoding did not match the independent vector.");
        bool rejected = false;
        packet[^1] ^= 1;
        try { MiioLanClient.Decode(packet, 12345678, token); } catch (CryptographicException) { rejected = true; }
        if (!rejected) throw new InvalidOperationException("An altered local packet was accepted.");
        rejected = false;
        try { MiioLanClient.Decode(Convert.FromHexString(fixture), 12345679, token); } catch (System.IO.InvalidDataException) { rejected = true; }
        if (!rejected) throw new InvalidOperationException("A local packet for another device was accepted.");
        return ["Native miIO AES and packet checksums match an independent reference vector", "Local replies reject modified packets and mismatched device identities"];
    }
}
