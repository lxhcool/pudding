using System.IO;
using System.Security;
using Microsoft.Win32;

namespace Pudding;

internal static class WindowsNightLight
{
    private const string StateKey = @"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
    private static readonly byte[] Envelope = [0x43, 0x42, 1, 0, 0x0A, 2, 1, 0, 0x2A, 6];
    private static readonly byte[] PayloadField = [0x2A, 0x2B, 0x0E];
    private static readonly byte[] PayloadHeader = [0x43, 0x42, 1, 0];
    private static readonly byte[] EnabledField = [0x10, 0];
    private static readonly byte[] CauseField = [0xD0, 10];
    private static readonly byte[] ChangedAtField = [0xC6, 20];
    private static readonly byte[] UsableField = [0xC2, 30];
    private static readonly byte[] EnvelopeEnd = [0, 0, 0];

    internal static bool? Read()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(StateKey);
            return key?.GetValue("Data") is byte[] data && TryDecode(data, out var state) && state.Usable != false
                ? state.Enabled : null;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or SecurityException) { return null; }
    }

    internal static bool SetEnabled(bool enabled)
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(StateKey, writable: true);
            if (key?.GetValue("Data") is not byte[] data || !TryDecode(data, out var state) || state.Usable == false)
                return false;
            if (state.Enabled == enabled)
                return true;

            key.SetValue("Data", EncodeToggle(state, enabled, DateTimeOffset.UtcNow), RegistryValueKind.Binary);
            return Read() == enabled;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or SecurityException) { return false; }
    }

    internal readonly record struct State(bool Enabled, bool? Usable, ulong Timestamp, ulong ChangedAt);

    // Accept only the observed CloudStore state schema. Settings such as the schedule use a separate value.
    internal static bool TryDecode(ReadOnlySpan<byte> data, out State state)
    {
        state = default;
        if (!Take(ref data, Envelope) || !ReadNumber(ref data, out ulong timestamp) ||
            timestamp > (ulong)long.MaxValue - 2 || !Take(ref data, PayloadField) ||
            !ReadNumber(ref data, out ulong length) || data.Length < EnvelopeEnd.Length ||
            length != (ulong)(data.Length - EnvelopeEnd.Length) || !data.EndsWith(EnvelopeEnd))
            return false;

        var payload = data[..(int)length];
        if (!Take(ref payload, PayloadHeader))
            return false;
        bool enabled = Take(ref payload, EnabledField);
        if (Take(ref payload, CauseField) && (!ReadNumber(ref payload, out ulong cause) || cause is not (0 or 2)))
            return false;
        ulong changedAt = 0;
        if (Take(ref payload, ChangedAtField) && !ReadNumber(ref payload, out changedAt))
            return false;
        bool? usable = null;
        if (Take(ref payload, UsableField))
        {
            if (payload.IsEmpty || payload[0] > 1)
                return false;
            usable = payload[0] == 1;
            payload = payload[1..];
        }
        if (payload.Length != 1 || payload[0] != 0)
            return false;

        state = new State(enabled, usable, timestamp, changedAt);
        return true;
    }

    internal static byte[] EncodeToggle(State state, bool enabled, DateTimeOffset now)
    {
        using var body = new MemoryStream();
        using var fields = new BinaryWriter(body);
        fields.Write(PayloadHeader);
        if (enabled)
            fields.Write(EnabledField);
        fields.Write(CauseField);
        fields.Write((byte)2); // Bond-encoded manual transition, signed value 1.
        fields.Write(ChangedAtField);
        fields.Write7BitEncodedInt64(now.ToFileTime());
        if (state.Usable is { } usable)
        {
            fields.Write(UsableField);
            fields.Write(usable);
        }
        fields.Write((byte)0);

        using var record = new MemoryStream();
        using var writer = new BinaryWriter(record);
        writer.Write(Envelope);
        writer.Write7BitEncodedInt64(Math.Max(now.ToUnixTimeSeconds(), (long)state.Timestamp + 2));
        writer.Write(PayloadField);
        writer.Write7BitEncodedInt64(body.Length);
        writer.Write(body.GetBuffer(), 0, (int)body.Length);
        writer.Write(EnvelopeEnd);
        return record.ToArray();
    }

    private static bool Take(ref ReadOnlySpan<byte> data, ReadOnlySpan<byte> prefix)
    {
        if (!data.StartsWith(prefix))
            return false;
        data = data[prefix.Length..];
        return true;
    }

    private static bool ReadNumber(ref ReadOnlySpan<byte> data, out ulong number)
    {
        number = 0;
        for (int shift = 0; shift <= 63 && !data.IsEmpty; shift += 7)
        {
            byte current = data[0];
            data = data[1..];
            if (shift == 63 && current > 1)
                return false;
            number |= (ulong)(current & 0x7F) << shift;
            if (current < 0x80)
                return true;
        }
        return false;
    }
}
