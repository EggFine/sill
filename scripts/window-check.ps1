# Launch Sill read-only. Capture only its own client area, never the desktop.
param([string] $Program = 'target/dist/sill.exe', [string] $Output = 'windows')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class SillWindow {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
}
'@
$directory = New-Item -ItemType Directory -Force -Path $Output
foreach ($page in 'folders','changes','desktop','taskbar','appearance','mouse') {
    foreach ($language in 'zh-CN','en') {
        foreach ($theme in 'light','dark') {
            $arguments = @("--page=$page", "--lang=$language", "--$theme")
            if ($page -in 'desktop','taskbar','appearance','mouse') {
                $arguments = @("--page=personalization", "--group=$page", "--lang=$language", "--$theme")
            }
            $app = Start-Process -FilePath $Program -ArgumentList $arguments -PassThru
            try {
                for ($i = 0; $i -lt 60 -and !$app.HasExited -and !$app.MainWindowHandle; $i++) {
                    Start-Sleep -Milliseconds 250
                    $app.Refresh()
                }
                if (!$app.MainWindowHandle) { throw "No Sill window for $arguments" }
                Start-Sleep -Seconds 1
                $rect = [SillWindow+Rect]::new()
                if (![SillWindow]::GetClientRect($app.MainWindowHandle, [ref]$rect)) {
                    throw "Cannot read Sill window bounds"
                }
                $image = [Drawing.Bitmap]::new($rect.Right, $rect.Bottom, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
                try {
                    $graphics = [Drawing.Graphics]::FromImage($image)
                    $dc = $graphics.GetHdc()
                    try {
                        if (![SillWindow]::PrintWindow($app.MainWindowHandle, $dc, 3)) {
                            throw "Could not capture $arguments"
                        }
                    } finally {
                        $graphics.ReleaseHdc($dc)
                        $graphics.Dispose()
                    }
                    $image.Save((Join-Path $directory.FullName "$page-$language-$theme.png"), [Drawing.Imaging.ImageFormat]::Png)
                } finally {
                    $image.Dispose()
                }
            } finally {
                if (!$app.HasExited) {
                    $null = $app.CloseMainWindow()
                    if (!$app.WaitForExit(3000)) { $app.Kill() }
                }
                $app.Dispose()
            }
        }
    }
}
