# Read-only companion for one verified Sill build. Never requests elevation.
# The only output file is the explicitly requested new baseline.
[CmdletBinding(DefaultParameterSetName = 'Inspect')]
param(
    [ValidatePattern('^[^\\/:*?"<>|\r\n]+\.exe$')][string]$Application,
    [Parameter(Mandatory, ParameterSetName='Save')][string]$Save,
    [Parameter(Mandatory, ParameterSetName='Compare')][string]$Compare
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$cli = (Get-Item -LiteralPath (Join-Path $PSScriptRoot 'sill-cli.exe')).FullName
$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'SHA256SUMS.txt')
$record = @($manifest | Where-Object { $_ -match '^[a-f0-9]{64}  sill-cli\.exe$' })
if ($record.Count -ne 1) { throw 'Expected one CLI digest in SHA256SUMS.txt.' }
$expected = $record[0].Substring(0,64)
if ((Get-FileHash -Algorithm SHA256 -LiteralPath $cli).Hash -ne $expected) {
    throw 'The CLI does not match SHA256SUMS.txt.'
}
function Get-SillOutput([string[]]$Arguments) {
    $rows = @(& $cli @Arguments 2>&1)
    if ($LASTEXITCODE -ne 0) { throw "Read-only query failed for $($Arguments[0])" }
    return $rows
}
function Get-LabelDigest([string]$Value) {
    $algorithm = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = [Text.Encoding]::UTF8.GetBytes($Value)
        return [BitConverter]::ToString($algorithm.ComputeHash($bytes)).Replace('-', '')
    } finally {
        $algorithm.Dispose()
    }
}

$displayRows = @(Get-SillOutput @('layouts','list'))
$work = @($displayRows | Where-Object { $_ -match '^display \d+ ' })
if (!$work.Count) { throw 'No active work area was returned.' }
$recovery = @(Get-SillOutput @('layouts','rescue'))
if (!$recovery.Count -or $recovery[0] -notmatch '^moves=(\d+) skipped=\d+$') {
    throw 'Cannot read the off-screen window count.'
}
$offscreen = [int]$Matches[1]
$info = [ordered]@{
    CliSha256 = $expected
    DisplayCount = $work.Count
    WorkAreas = Get-LabelDigest ($work -join '|')
    OffscreenCount = $offscreen
}
if ($Application) {
    $pattern = '^window \d+ ' + [regex]::Escape($Application) + ' \S+ (Rect \{ x: -?\d+, y: -?\d+, w: \d+, h: \d+ \})$'
    $rects = @(foreach ($line in $displayRows) {
        if ($line -match $pattern) { $Matches[1] }
    })
    if (!$rects.Count -and $PSCmdlet.ParameterSetName -ne 'Compare') {
        throw 'No eligible window of the specified application is visible to Sill.'
    }
    $info['SelectedAppDigest'] = Get-LabelDigest $Application.ToLowerInvariant()
    $info['WindowCount'] = $rects.Count
    $info['WindowRects'] = (@($rects | Sort-Object) -join '|')
}

$audio = @()
try {
    $audio = @(Get-SillOutput @('audio'))
} catch {
    Write-Warning 'Audio endpoint query unavailable.'
}
$devices = @(foreach ($row in $audio) {
    if ($row -match '^output +([0-9a-f]{64}) +') { $Matches[1] }
})
$defaults = @(foreach ($row in $audio) {
    if ($row -match '^output +([0-9a-f]{64}) +.* \(media\)$') { $Matches[1] }
})
$info['AudioOutputs'] = if ($audio.Count) { $devices.Count } else { 'unavailable' }
$info['MediaDigest'] = 'unavailable'
$info['MasterPercent'] = 'unavailable'
if ($defaults.Count -eq 1) {
    $media = $defaults[0]
    $info['MediaDigest'] = Get-LabelDigest $media
    foreach ($row in $audio) {
        if ($row -match "^volume +$media +(\d+)% +Master$") {
            $info['MasterPercent'] = [int]$Matches[1]
        }
    }
}
if ($info['MasterPercent'] -eq 'unavailable') {
    Write-Warning 'Default media or master volume not measured. Audio acceptance is incomplete.'
}

[pscustomobject]$info | Format-List
if ($PSCmdlet.ParameterSetName -eq 'Save') {
    $info | ConvertTo-Json | Out-File -LiteralPath $Save -Encoding utf8 -NoClobber
    Write-Host 'Device baseline saved locally. Do not share this file.'
} elseif ($PSCmdlet.ParameterSetName -eq 'Compare') {
    $baseline = Get-Content -LiteralPath $Compare -Raw -Encoding utf8 | ConvertFrom-Json
    $fields = @($baseline.PSObject.Properties.Name)
    if ($fields.Count -ne $info.Count) { throw 'Please use the same application filter for both checks.' }
    $delta = @(foreach ($key in $info.Keys) {
        if ($key -notin $fields -or [string]$baseline.$key -cne [string]$info[$key]) { $key }
    })
    if ($delta.Count) { throw ("Changed or missing fields: " + ($delta -join ', ')) }
    Write-Host 'Recorded device fields match. Compare the physical displays and sound separately.'
}
