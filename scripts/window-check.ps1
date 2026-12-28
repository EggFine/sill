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
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
}
'@
# PowerShell treats even [IntPtr]::Zero as true. On a cold start the first
# visible window may also be transient. Refresh the process after first paint
# and check the handle still belongs to this instance before capturing it.
function Wait-SillWindow($App, $Arguments) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $previous = [IntPtr]::Zero
    $rect = [SillWindow+Rect]::new()
    [uint32] $owner = 0
    while ($timer.Elapsed.TotalSeconds -lt 20) {
        $App.Refresh()
        if ($App.HasExited) { throw "Sill exited with $($App.ExitCode) before capture: $Arguments" }
        $handle = $App.MainWindowHandle
        if ($handle -ne [IntPtr]::Zero -and
            [SillWindow]::GetWindowThreadProcessId($handle, [ref]$owner) -ne 0 -and
            $owner -eq $App.Id -and
            [SillWindow]::GetClientRect($handle, [ref]$rect) -and
            $rect.Right -gt 0 -and $rect.Bottom -gt 0) {
            if ($handle -eq $previous) {
                return [pscustomobject]@{ Handle = $handle; Width = $rect.Right; Height = $rect.Bottom }
            }
            $previous = $handle
            Start-Sleep -Seconds 1
        } else {
            $previous = [IntPtr]::Zero
            Start-Sleep -Milliseconds 200
        }
    }
    throw "No stable Sill window within 20 seconds: $Arguments"
}

$directory = New-Item -ItemType Directory -Force -Path $Output
foreach ($page in 'folders','recovery','batch','clipboard','studio','changes','automation','quick','scenes','about','context_menu','open_warning','files','layouts','audio','home','advanced','views','extensions','search-content','tips','startup','quiet','profiles','desktop','taskbar','appearance','mouse') {
    foreach ($language in 'zh-CN','en') {
        foreach ($theme in 'light','dark') {
            $arguments = @("--page=$page", "--lang=$language", "--$theme")
            if ($page -in 'desktop','taskbar','appearance','mouse') {
                $arguments = @("--page=personalization", "--group=$page", "--lang=$language", "--$theme")
            }
            if ($page -in 'views','extensions') {
                $arguments = @("--page=advanced", "--group=$page", "--lang=$language", "--$theme")
            }
            if ($page -in 'search-content','tips') {
                $arguments = @("--page=quiet", "--group=$page", "--lang=$language", "--$theme")
            }
            $clock = [Diagnostics.Stopwatch]::StartNew()
            $app = Start-Process -FilePath $Program -ArgumentList $arguments -PassThru
            try {
                Write-Host "Opening $page $language $theme"
                $window = Wait-SillWindow $app $arguments
                # Includes the one-second stability interval above. This is
                # process private memory at capture time, not idle usage.
                $app.Refresh()
                Write-Host ("Stable {0} {1} {2} elapsedMs={3} privateKiB={4}" -f $page, $language, $theme, $clock.ElapsedMilliseconds, [math]::Round($app.PrivateMemorySize64 / 1KB))
                $image = [Drawing.Bitmap]::new($window.Width, $window.Height, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
                try {
                    $graphics = [Drawing.Graphics]::FromImage($image)
                    $dc = $graphics.GetHdc()
                    try {
                        if (![SillWindow]::PrintWindow($window.Handle, $dc, 3)) {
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
