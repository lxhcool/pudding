using System.Runtime.InteropServices;

namespace Pudding;

internal static partial class SystemAudio
{
    private static readonly AudioProperty ContainerId = new(new Guid("8C7ED206-3F8A-4827-B3AB-AE9E1FAEFC6C"), 2);

    internal static bool RequestBluetoothReconnect(Guid container)
    {
        if (container == Guid.Empty)
            return false;

        var enumerator = (IMMDeviceEnumerator)new MultimediaDeviceEnumerator();
        try
        {
            enumerator.EnumAudioEndpoints(0, 0x9, out var devices); // Render, active or unplugged.
            try
            {
                devices.GetCount(out uint count);
                for (uint i = 0; i < count; i++)
                {
                    devices.Item(i, out var endpoint);
                    try
                    {
                        if (ReadContainer(endpoint) == container && RequestReconnect(enumerator, endpoint))
                            return true;
                    }
                    catch (COMException) { /* This endpoint may have been removed. */ }
                    finally { Marshal.ReleaseComObject(endpoint); }
                }
                return false;
            }
            finally { Marshal.ReleaseComObject(devices); }
        }
        finally { Marshal.ReleaseComObject(enumerator); }
    }

    private static Guid ReadContainer(IMMDevice endpoint)
    {
        endpoint.OpenPropertyStore(0, out var properties);
        try
        {
            properties.GetValue(in ContainerId, out var value);
            try { return value.Type == 72 && value.Pointer != 0 ? Marshal.PtrToStructure<Guid>(value.Pointer) : Guid.Empty; }
            finally { PropVariantClear(ref value); }
        }
        finally { Marshal.ReleaseComObject(properties); }
    }

    private static bool RequestReconnect(IMMDeviceEnumerator enumerator, IMMDevice endpoint)
    {
        Guid topologyId = typeof(IAudioTopology).GUID;
        endpoint.Activate(in topologyId, 23, 0, out var topologyObject);
        try
        {
            ((IAudioTopology)topologyObject).GetConnector(0, out var connector);
            try
            {
                connector.GetDeviceIdConnectedTo(out string id);
                enumerator.GetDevice(id, out var adapter);
                try
                {
                    Guid ksId = typeof(IKsControl).GUID;
                    adapter.Activate(in ksId, 23, 0, out var control);
                    try
                    {
                        var request = new KsProperty(new Guid("7FA06C40-B8F6-4C7E-8556-E8C33A12E54D"), 0, 1);
                        return ((IKsControl)control).Property(in request, 24, 0, 0, out _) >= 0;
                    }
                    finally { Marshal.ReleaseComObject(control); }
                }
                finally { Marshal.ReleaseComObject(adapter); }
            }
            finally { Marshal.ReleaseComObject(connector); }
        }
        finally { Marshal.ReleaseComObject(topologyObject); }
    }

    [StructLayout(LayoutKind.Sequential)]
    private readonly record struct AudioProperty(Guid Format, uint Id);

    [StructLayout(LayoutKind.Explicit, Size = 24)]
    private struct PropertyValue
    {
        [FieldOffset(0)] internal ushort Type;
        [FieldOffset(8)] internal nint Pointer;
    }

    [StructLayout(LayoutKind.Sequential)]
    private readonly record struct KsProperty(Guid Set, uint Id, uint Flags);

    [ComImport, Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioDevices
    {
        void GetCount(out uint count);
        void Item(uint index, out IMMDevice device);
    }

    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioProperties
    {
        void GetCount();
        void GetAt();
        void GetValue(in AudioProperty key, out PropertyValue value);
    }

    [ComImport, Guid("2A07407E-6497-4A18-9787-32F79BD0D98F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioTopology
    {
        void GetConnectorCount();
        void GetConnector(uint index, out IConnector connector);
    }

    [ComImport, Guid("9C2C4058-23F5-41DE-877A-DF3AF236A09E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IConnector
    {
        void GetType();
        void GetDataFlow();
        void ConnectTo();
        void Disconnect();
        void IsConnected();
        void GetConnectedTo();
        void GetConnectorIdConnectedTo();
        void GetDeviceIdConnectedTo([MarshalAs(UnmanagedType.LPWStr)] out string id);
    }

    [ComImport, Guid("28F54685-06FD-11D2-B27A-00A0C9223196"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IKsControl
    {
        [PreserveSig] int Property(in KsProperty property, uint length, nint result, uint resultLength, out uint written);
    }

    [DllImport("ole32.dll")] private static extern int PropVariantClear(ref PropertyValue value);
}
