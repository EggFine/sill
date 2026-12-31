# Read-only Windows 11 acceptance check. Run next to the extracted executables.
# -Save creates a new baseline. -Compare checks a later session against it.
[CmdletBinding(DefaultParameterSetName = 'Inspect')]
param(
    [Parameter(ParameterSetName = 'Save', Mandatory)][string] $Save,
    [Parameter(ParameterSetName = 'Compare', Mandatory)][string] $Compare
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Read-Preference([string] $Path, [string] $Name) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($Path)
    if ($null -eq $key) { return 'missing' }
    try {
        $value = $key.GetValue($Name, $null, 'DoNotExpandEnvironmentNames')
        if ($null -eq $value) { return 'missing' }
        $type = $key.GetValueKind($Name)
        if ($type -notin 'DWord', 'String' -or [string]$value -notmatch '^-?\d+$') {
            throw "Unexpected data for $Name"
        }
        return "$type/$value"
    } finally {
        $key.Dispose()
    }
}

function Read-Settings {
    $explorer = 'Software\Microsoft\Windows\CurrentVersion\Explorer'
    $desktop = "$explorer\HideDesktopIcons\NewStartPanel"
    $colors = 'Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    $mouse = 'Control Panel\Mouse'
    [ordered]@{
        'desktop-pc'   = Read-Preference $desktop '{20D04FE0-3AEA-1069-A2D8-08002B30309D}'
        'recycle-bin'  = Read-Preference $desktop '{645FF040-5081-101B-9F08-00AA002F954E}'
        'user-files'   = Read-Preference $desktop '{59031A47-3F72-44A7-89C5-5595FE6B30EE}'
        'network'      = Read-Preference $desktop '{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}'
        'control-panel' = Read-Preference $desktop '{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}'
        'alignment'    = Read-Preference "$explorer\Advanced" 'TaskbarAl'
        'search'       = Read-Preference 'Software\Microsoft\Windows\CurrentVersion\Search' 'SearchboxTaskbarMode'
        'widgets'      = Read-Preference "$explorer\Advanced" 'TaskbarDa'
        'task-view'    = Read-Preference "$explorer\Advanced" 'ShowTaskViewButton'
        'system-theme' = Read-Preference $colors 'SystemUsesLightTheme'
        'apps-theme'   = Read-Preference $colors 'AppsUseLightTheme'
        'transparency' = Read-Preference $colors 'EnableTransparency'
        'animation'    = Read-Preference 'Control Panel\Desktop\WindowMetrics' 'MinAnimate'
        'acceleration' = Read-Preference $mouse 'MouseSpeed'
        'threshold-1'  = Read-Preference $mouse 'MouseThreshold1'
        'threshold-2'  = Read-Preference $mouse 'MouseThreshold2'
        'speed'        = Read-Preference $mouse 'MouseSensitivity'
    }
}

function Compare-Settings($Before, $After) {
    $changed = @($After.Keys | Where-Object { $Before[$_] -cne $After[$_] })
    if ($changed.Count) { throw "Changed entries: $($changed -join ', ')" }
    if ($Before.Count -ne $After.Count) { throw 'Unexpected baseline fields.' }
}

$os = Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$build = [int]$os.CurrentBuildNumber
if ($os.InstallationType -ne 'Client' -or $build -lt 22000) {
    throw 'This check requires a Windows 11 client.'
}
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)
$admin = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
Write-Host "Windows client $build.$($os.UBR), administrator rights: $admin"

$cli = Join-Path $PSScriptRoot 'sill-cli.exe'
$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'SHA256SUMS.txt')
foreach ($name in 'sill-cli.exe', 'sill.exe') {
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $PSScriptRoot $name)).Hash
    if ($manifest -notcontains "$hash  $name") { throw "Checksum mismatch for $name" }
}

$values = Read-Settings
$rows = @(& $cli personalize)
if ($LASTEXITCODE -ne 0 -or $rows.Count -ne 14) { throw 'Could not read all 14 preferences.' }
$rows | ForEach-Object { Write-Host $_ }
$ids = @($values.Keys | Where-Object { $_ -notin 'threshold-1', 'threshold-2', 'speed' })
$states = @{}
foreach ($row in $rows) {
    if ($row -notmatch '^\s*(\S+)\s+(\S+)\s+' -or
        $Matches[1] -cnotin $ids -or $states.ContainsKey($Matches[1])) {
        throw 'Invalid preference list.'
    }
    $states[$Matches[1]] = $Matches[2]
}
$taskbar = @{
    'alignment' = @('left', 'center')
    'search' = @('hidden', 'icon', 'box', 'label')
    'widgets' = @('off', 'on')
    'task-view' = @('off', 'on')
}
foreach ($id in $taskbar.Keys) {
    $raw = $values[$id]
    if ($raw -eq 'missing') {
        $expected = if ($id -in 'alignment', 'search') { 'inherited' } else { 'on' }
    } elseif ($raw -match '^DWord/([0-3])$' -and [int]$Matches[1] -lt $taskbar[$id].Count) {
        $expected = $taskbar[$id][[int]$Matches[1]]
    } else {
        $expected = 'other'
    }
    if ($states[$id] -cne $expected) { throw "Taskbar value mismatch for $id" }
    $searchUnavailable = $id -eq 'search' -and ($build -lt 22621 -or ($build -eq 22621 -and $os.UBR -lt 1344))
    if (!$searchUnavailable -and $expected -ne 'other' -and $rows -match "^\s*$id\s+.*\(unsupported\)") {
        throw "Unexpected unsupported taskbar option: $id"
    }
}
$changes = @(& $cli changes)
if ($LASTEXITCODE -ne 0 -or !$changes.Count) { throw 'Could not read Sill backups.' }
Compare-Settings $values (Read-Settings)
$values['preferences'] = $rows -join "`n"
$values['changes'] = $changes -join "`n"
$values['build'] = "$build.$($os.UBR)"
$values['administrator'] = $admin

if ($PSCmdlet.ParameterSetName -eq 'Save') {
    $values | ConvertTo-Json | Out-File -LiteralPath $Save -NoClobber -Encoding utf8
    Write-Host 'Baseline saved. Keep it for the same test account.'
} elseif ($PSCmdlet.ParameterSetName -eq 'Compare') {
    $saved = Get-Content -LiteralPath $Compare -Raw -Encoding utf8 | ConvertFrom-Json
    $baseline = @{}
    foreach ($property in $saved.PSObject.Properties) {
        if ($property.Value -isnot [string] -and $property.Value -isnot [bool]) { throw 'Invalid baseline.' }
        $baseline[$property.Name] = $property.Value
    }
    Compare-Settings $baseline $values
    Write-Host 'All recorded values, preference states and Sill change entries match the baseline.'
} else {
    Write-Host 'Read-only checks passed. No baseline saved.'
}
