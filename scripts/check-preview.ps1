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
    $work = New-Item -ItemType Directory -Path (Join-Path $temp.FullName 'folder check')
    foreach ($leaf in 'a.txt','b.txt','c.dat') {
        [IO.File]::WriteAllText((Join-Path $work.FullName $leaf), $(if ($leaf -eq 'c.dat') { 'different' } else { 'same' }))
    }
    $report = @(Invoke-SillCheck @('file','space',$work.FullName))
    $dupes = @(Invoke-SillCheck @('file','duplicates',$work.FullName))
    $names = @(Invoke-SillCheck @('file','preview',$work.FullName,'^(.)\.txt$','copy-$1.txt','--regex'))
    if ($report[0] -notmatch 'files=3 bytes=17 ' -or $dupes[0] -notmatch 'groups=1$' -or $names[0] -ne 'changes=2 preview' -or !(Test-Path (Join-Path $work.FullName 'a.txt'))) {
        throw 'Folder preview or comparison changed'
    }
    Write-Host 'Verified folder sizes, duplicate groups and read-only regex preview.'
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
    $null = Invoke-SillCheck @('updates','download') 2
    $null = Invoke-SillCheck @('home')
    $null = Invoke-SillCheck @('history')
    $null = Invoke-SillCheck @('audio','volume','0','0') 2
    $rules = @(Invoke-SillCheck @('automation'))
    if (!($rules -match '^enabled=False displays=(\d+|unavailable) audio=(\d+|unavailable)$') -or $rules -notcontains 'match=none') {
        throw 'Unexpected default device suggestion state'
    }
    $null = Invoke-SillCheck @('automation','on') 1
    $null = Invoke-SillCheck @('automation','bind','Demo','both') 1
    Write-Host "Verified read-only device list and confirmation gates. $($rules[0])"
    $null = Invoke-SillCheck @('scenes')
    $null = Invoke-SillCheck @('scenes','save','Test') 1
    $null = Invoke-SillCheck @('layouts','list')
    $null = Invoke-SillCheck @('layouts','rescue')
    $null = Invoke-SillCheck @('layouts','recall','1')
    $null = Invoke-SillCheck @('layouts','save','1') 1
    $expectedHash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    $actualHash = Invoke-SillCheck @('file','hash',$file)
    if ($expectedHash -cne $actualHash) { throw 'File hash mismatch' }
    $longDir = Join-Path $temp.FullName (('subdir-' + ('a' * 50) + '\') * 5)
    $null = [IO.Directory]::CreateDirectory($longDir)
    $long = Join-Path $longDir 'Sill 长路径.txt'
    [IO.File]::Copy($file,$long)
    $details = @(Invoke-SillCheck @('file','info',$long))
    if ($details -notcontains 'long path, holder lookup unavailable') { throw 'Missing path warning' }
    $null = Invoke-SillCheck @('file','compare',$file,$long)
    [IO.File]::AppendAllText($long,'!')
    $null = Invoke-SillCheck @('file','compare',$file,$long) 1
    $stream = [IO.File]::OpenRead($file)
    try {
        $report = @(Invoke-SillCheck @('file','info',$file))
        if (!($report -match '^reported=')) { throw 'Restart Manager query failed' }
        $folderReport = @(Invoke-SillCheck @('file','info',$temp.FullName))
        if (!($folderReport -match '^folder checked=[1-9]') -or !($folderReport -match "^PID=$PID ")) {
            throw 'Folder lock check did not find the fixture holder'
        }
        Write-Host "Verified recursive folder scan and lock PID"
        $identified = [bool]($report -match "^PID=$PID ")
        Write-Host "Verified long paths, SHA-256, equal and unequal files. Restart Manager saw the test host: $identified"
    } finally {
        $stream.Dispose()
    }
    $entries = @(Invoke-SillCheck @('startup','list'))
    Write-Host "Verified profile round trip, confirmation gates, $($quiet.Count) quiet controls, $($explorer.Count) Explorer controls and startup scan ($($entries.Count) rows)."
} finally {
    $env:LOCALAPPDATA = $previous
    Remove-Item -Recurse -LiteralPath $temp.FullName
}
