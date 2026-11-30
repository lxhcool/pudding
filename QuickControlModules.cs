namespace Pudding;

[Flags]
internal enum QuickControlModules
{
    None = 0,
    Wifi = 1 << 0,
    Bluetooth = 1 << 1,
    NightLight = 1 << 3,
    Audio = 1 << 6,
    Lighting = 1 << 7,
    All = Wifi | Bluetooth | NightLight | Audio | Lighting
}
