# Exercise the shipping CLI with an isolated profile directory. No write
# command operates on Windows settings. No startup command is logged.
param([string] $Program = 'portable\sill-cli.exe')
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$cli = (Get-Item -LiteralPath $Program).FullName
$previous = $env:LOCALAPPDATA
$temp = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString()))
function Invoke-SillCheck([string[]] $Arguments, [int] $Expected = 0) {
    $rows = @(& $cli @Arguments 2>&1)
    if ($LASTEXITCODE -ne $Expected) {
        throw "Unexpected exit code $LASTEXITCODE for $($Arguments[0])"
    }
    return $rows
}
try {
    $env:LOCALAPPDATA = $temp.FullName
    $file = Join-Path $temp.FullName 'profile.json'
    $name = 'Sill 验收'
    $null = Invoke-SillCheck @('profiles','save',$name,'extensions','hidden')
    $null = Invoke-SillCheck @('profiles','export',$name,$file)
    $exported = Get-Content -Raw -LiteralPath $file | ConvertFrom-Json
    if ($exported.version -ne 1 -or $exported.name -cne $name -or $exported.settings.Count -ne 2) {
        throw 'Unexpected profile format'
    }
    $null = Invoke-SillCheck @('profiles','import',$file) 1
    $null = Invoke-SillCheck @('profiles','delete',$name,'--confirm')
    $null = Invoke-SillCheck @('profiles','import',$file)
    $comparison = @(Invoke-SillCheck @('profiles','show',$name))
    if ($comparison.Count -ne 2) { throw 'Missing comparison rows' }
    $null = Invoke-SillCheck @('profiles','apply',$name) 2
    $null = Invoke-SillCheck @('startup','disable','missing') 2
    $null = Invoke-SillCheck @('explorer','duplicate-drives','off') 2
    $null = Invoke-SillCheck @('quiet','web-suggestions','off') 2
    $null = Invoke-SillCheck @('quiet','preset')
    $quiet = @(Invoke-SillCheck @('quiet'))
    $explorer = @(Invoke-SillCheck @('explorer'))
    if ($quiet.Count -ne 12 -or $explorer.Count -ne 16) { throw 'Incomplete settings inventory' }
    $entries = @(Invoke-SillCheck @('startup','list'))
    Write-Host "Verified profile round trip, confirmation gates, $($quiet.Count) quiet controls, $($explorer.Count) Explorer controls and startup scan ($($entries.Count) rows)."
} finally {
    $env:LOCALAPPDATA = $previous
    Remove-Item -Recurse -LiteralPath $temp.FullName
}
