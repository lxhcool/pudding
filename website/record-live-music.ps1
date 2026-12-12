<# 
.SYNOPSIS
  录制当前 Pudding Dock 的音乐频谱区域，更新官网视频、GIF 和静态封面。
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\website\record-live-music.ps1
#>
param(
    [ValidateRange(1, 300)][int]$Seconds = 6,
    [ValidateRange(0, 60)][int]$Countdown = 3,
    [ValidateRange(0, 2000)][int]$BottomHeight = 0
)
$ErrorActionPreference = 'Stop'
$ffmpeg = Join-Path (Split-Path -Parent $PSScriptRoot) 'vendor\py\imageio_ffmpeg\binaries\ffmpeg-win-x86_64-v9.0.2.exe'
if (-not (Test-Path -LiteralPath $ffmpeg)) { $ffmpeg = 'ffmpeg' }
Add-Type -AssemblyName System.Windows.Forms
if (-not ('PuddingDockCapture' -as [type])) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;

public static class PuddingDockCapture {
    [StructLayout(LayoutKind.Sequential)]
    public struct Bounds { public int Left, Top, Right, Bottom; }

    [DllImport("user32", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindow(string className, string title);
    [DllImport("user32")]
    private static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32")]
    public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32")]
    public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32")]
    public static extern bool GetWindowRect(IntPtr hwnd, out Bounds bounds);

    public static IntPtr Dock() {
        IntPtr hwnd = FindWindow(null, "Pudding Dock Glass");
        return IsWindowVisible(hwnd) ? hwnd : IntPtr.Zero;
    }
}
'@
}

Write-Host '请先播放音乐，让 Pudding Dock 的频谱出现在屏幕上。'
if ($Countdown) { Start-Sleep -Seconds $Countdown }
$previousDpi = [PuddingDockCapture]::SetThreadDpiAwarenessContext([IntPtr](-4))
$assets = Join-Path $PSScriptRoot 'assets'
$temp = New-Item -ItemType Directory -Path (Join-Path $assets ('.recording-' + [guid]::NewGuid()))
try {
    $dock = [PuddingDockCapture]::Dock()
    $bounds = New-Object 'PuddingDockCapture+Bounds'
    if ($dock -eq [IntPtr]::Zero -or ![PuddingDockCapture]::GetWindowRect($dock, [ref]$bounds)) {
        throw '请显示桌面的 Pudding Dock 后再次录制。'
    }
    $screen = [Windows.Forms.Screen]::FromHandle($dock).Bounds
    $scale = [PuddingDockCapture]::GetDpiForWindow($dock) / 96.0
    $w = 2 * [int][Math]::Floor([Math]::Min(520 * $scale, $bounds.Right - $bounds.Left) / 2)
    $h = if ($BottomHeight) { $BottomHeight } else { $bounds.Bottom - $bounds.Top + 47 * $scale }
    $h = 2 * [int][Math]::Floor([Math]::Min($h, $screen.Height) / 2)
    $x = [Math]::Min($screen.Right - $w, $bounds.Right + [int](12 * $scale) - $w)
    $y = [Math]::Max($screen.Top, [Math]::Min($screen.Bottom, $bounds.Bottom + [int](2 * $scale)) - $h)

    $clip = Join-Path $temp.FullName 'dock-music-live.mp4'
    $gif = Join-Path $temp.FullName 'dock-music-live.gif'
    $poster = Join-Path $temp.FullName 'dock-music-clean.png'
    & $ffmpeg -loglevel error -f gdigrab -framerate 30 -draw_mouse 0 -offset_x $x -offset_y $y -video_size "${w}x${h}" -i desktop -t $Seconds -an -c:v libx264 -pix_fmt yuv420p -crf 18 -movflags +faststart $clip
    if ($LASTEXITCODE) { throw '录制音乐频谱失败。' }
    & $ffmpeg -loglevel error -i $clip -filter_complex 'fps=25,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:diff_mode=rectangle' -loop 0 $gif
    if ($LASTEXITCODE) { throw 'GIF 编码失败。' }
    & $ffmpeg -loglevel error -ss 0.5 -i $clip -frames:v 1 -update 1 $poster
    if ($LASTEXITCODE) { throw '封面导出失败。' }
    Copy-Item -LiteralPath $clip,$gif,$poster -Destination $assets -Force
} finally {
    $null = [PuddingDockCapture]::SetThreadDpiAwarenessContext($previousDpi)
    foreach ($file in 'dock-music-live.mp4','dock-music-live.gif','dock-music-clean.png') {
        $path = Join-Path $temp.FullName $file
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
    }
    $temp.Delete()
}
