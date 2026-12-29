[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [ValidatePattern('^\d+\.\d+\.\d+$')] [string] $Version
)

$ErrorActionPreference = 'Stop'
$project = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
$publish = Join-Path $project "bin\publish\Pudding-Rust-$Version"
$archive = Join-Path $project "bin\Pudding-Rust-$Version-win-x64.zip"
[void](New-Item -ItemType Directory -Path $publish -Force)

if (-not ('PuddingExecutableResources' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;

public static class PuddingExecutableResources {
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern IntPtr BeginUpdateResource(string file, bool removeExisting);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern bool UpdateResource(IntPtr update, IntPtr type, IntPtr name, ushort language, byte[] data, uint size);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern bool EndUpdateResource(IntPtr update, bool discard);

    private static void Add(IntPtr update, int type, int id, ushort language, byte[] bytes) {
        if (!UpdateResource(update, new IntPtr(type), new IntPtr(id), language, bytes, (uint)bytes.Length))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    private static void Align(BinaryWriter writer) {
        while ((writer.BaseStream.Position & 3) != 0) writer.Write((byte)0);
    }

    private static byte[] Block(string key, ushort length, ushort type, byte[] value, params byte[][] children) {
        using (var stream = new MemoryStream())
        using (var writer = new BinaryWriter(stream)) {
            writer.Write((ushort)0);
            writer.Write(length);
            writer.Write(type);
            writer.Write(Encoding.Unicode.GetBytes(key + "\0"));
            Align(writer);
            writer.Write(value);
            foreach (var child in children) { Align(writer); writer.Write(child); }
            var size = checked((ushort)stream.Length);
            stream.Position = 0;
            writer.Write(size);
            return stream.ToArray();
        }
    }

    private static byte[] VersionBytes(string version) {
        var parsed = new Version(version);
        uint high = ((uint)parsed.Major << 16) | (uint)parsed.Minor;
        uint low = (uint)parsed.Build << 16;
        var fields = new Dictionary<string, string> {
            {"CompanyName", "Pudding"},
            {"FileDescription", "Pudding Desktop Dock"}, {"FileVersion", version},
            {"InternalName", "Pudding"}, {"LegalCopyright", "Copyright (C) Pudding Contributors"},
            {"OriginalFilename", "Pudding.exe"},
            {"ProductName", "Pudding"}, {"ProductVersion", version}
        };
        var strings = new List<byte[]>();
        foreach (var field in fields)
            strings.Add(Block(field.Key, checked((ushort)(field.Value.Length + 1)), 1,
                              Encoding.Unicode.GetBytes(field.Value + "\0")));
        var list = Block("040904B0", 0, 1, new byte[0], strings.ToArray());
        var stringsInfo = Block("StringFileInfo", 0, 1, new byte[0], list);
        var translation = Block("Translation", 4, 0, new byte[] {9, 4, 176, 4});
        var vars = Block("VarFileInfo", 0, 1, new byte[0], translation);
        using (var payload = new MemoryStream())
        using (var writer = new BinaryWriter(payload)) {
            foreach (uint field in new uint[] {0xFEEF04BD, 0x10000, high, low, high, low, 0x3F, 0, 0x40004, 1, 0, 0, 0})
                writer.Write(field);
            return Block("VS_VERSION_INFO", 52, 0, payload.ToArray(), stringsInfo, vars);
        }
    }

    private static void Icon(IntPtr update, byte[] icon) {
        using (var src = new BinaryReader(new MemoryStream(icon)))
        using (var directory = new MemoryStream())
        using (var dst = new BinaryWriter(directory)) {
            if (src.ReadUInt16() != 0 || src.ReadUInt16() != 1) throw new InvalidDataException("Invalid ICO header.");
            ushort count = src.ReadUInt16();
            if (count == 0 || icon.Length < 6 + count * 16) throw new InvalidDataException("Invalid ICO directory.");
            dst.Write((ushort)0); dst.Write((ushort)1); dst.Write(count);
            for (int id = 1; id <= count; id++) {
                var metadata = src.ReadBytes(12);
                int length = BitConverter.ToInt32(metadata, 8);
                int offset = src.ReadInt32();
                if (length < 1 || offset < 0 || length > icon.Length - offset) throw new InvalidDataException("Invalid icon size.");
                var image = new byte[length];
                Array.Copy(icon, offset, image, 0, length);
                Add(update, 3, id, 0, image);  // RT_ICON
                dst.Write(metadata);
                dst.Write((ushort)id);
            }
            Add(update, 14, 1, 0, directory.ToArray()); // RT_GROUP_ICON
        }
    }

    public static void Stamp(string file, string icon, string version) {
        IntPtr update = BeginUpdateResource(file, false);
        if (update == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error());
        bool committed = false;
        try {
            Icon(update, File.ReadAllBytes(icon));
            Add(update, 16, 1, 0x0409, VersionBytes(version));
            var manifest = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>" +
                "<assembly xmlns=\"urn:schemas-microsoft-com:asm.v1\" manifestVersion=\"1.0\">" +
                "<trustInfo xmlns=\"urn:schemas-microsoft-com:asm.v3\"><security><requestedPrivileges>" +
                "<requestedExecutionLevel level=\"asInvoker\" uiAccess=\"false\"/>" +
                "</requestedPrivileges></security></trustInfo>" +
                "<compatibility xmlns=\"urn:schemas-microsoft-com:compatibility.v1\"><application>" +
                "<supportedOS Id=\"{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}\"/></application></compatibility>" +
                "<dependency><dependentAssembly><assemblyIdentity type=\"win32\" name=\"Microsoft.Windows.Common-Controls\" " +
                "version=\"6.0.0.0\" processorArchitecture=\"*\" publicKeyToken=\"6595b64144ccf1df\" language=\"*\"/></dependentAssembly></dependency>" +
                "<application xmlns=\"urn:schemas-microsoft-com:asm.v3\"><windowsSettings>" +
                "<dpiAwareness xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">PerMonitorV2</dpiAwareness>" +
                "<longPathAware xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">true</longPathAware>" +
                "</windowsSettings></application></assembly>";
            Add(update, 24, 1, 0, Encoding.UTF8.GetBytes(manifest));
            if (!EndUpdateResource(update, false))
                throw new Win32Exception(Marshal.GetLastWin32Error());
            committed = true;
        } finally {
            if (!committed) EndUpdateResource(update, true);
        }
    }
}
'@
}

$exe = Join-Path $publish 'Pudding.exe'
$staged = Join-Path $publish ('Pudding-' + [guid]::NewGuid().ToString('N') + '.exe')
try {
    Copy-Item -LiteralPath $binaryPath -Destination $staged
    if ([Diagnostics.FileVersionInfo]::GetVersionInfo($staged).ProductVersion -ne $Version) {
        [PuddingExecutableResources]::Stamp($staged, (Join-Path $project 'assets\Pudding.ico'), $Version)
    }
    if ([Diagnostics.FileVersionInfo]::GetVersionInfo($staged).ProductVersion -ne $Version) {
        throw 'The packaged executable has incorrect version metadata.'
    }
    Move-Item -LiteralPath $staged -Destination $exe -Force
} finally {
    if (Test-Path -LiteralPath $staged) { Remove-Item -LiteralPath $staged }
}

$style = Join-Path $publish 'dock-style.json'
Copy-Item -LiteralPath (Join-Path $project 'dock-style.json') -Destination $style -Force
$helpers = foreach ($name in 'Install.cmd','Setup.ps1','Install-NativeDesktop.ps1','Uninstall-Pudding.ps1') {
    $copy = Join-Path $publish $name
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination $copy -Force
    $copy
}
Compress-Archive -LiteralPath (@($exe, $style) + $helpers) -DestinationPath $archive -Force
[pscustomobject]@{
    Version = $Version
    Executable = $exe
    Archive = $archive
    Sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
}
