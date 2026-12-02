$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = 'zHolyWhite/NetFiler'
$version = if ($env:NETFILES_VERSION) { $env:NETFILES_VERSION } else { 'latest' }
$target = 'x86_64-pc-windows-msvc'
$binDir = Join-Path $env:LOCALAPPDATA 'Programs\netfiles'

if ($version -eq 'latest') {
    $url = "https://github.com/$repo/releases/latest/download/netfiles-$target.zip"
} else {
    $url = "https://github.com/$repo/releases/download/$version/netfiles-$target.zip"
}

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("netfiles-" + [System.Guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
try {
    Write-Host "Downloading $url"
    Invoke-WebRequest -Uri $url -OutFile (Join-Path $work 'netfiles.zip') -UseBasicParsing
    Expand-Archive -Path (Join-Path $work 'netfiles.zip') -DestinationPath $work -Force
    New-Item -ItemType Directory -Path $binDir -Force | Out-Null
    Copy-Item -Path (Join-Path $work 'netfiles.exe') -Destination (Join-Path $binDir 'netfiles.exe') -Force
} finally {
    Remove-Item -Recurse -Force $work
}
Write-Host "Installed $binDir\netfiles.exe"

$userPath = [System.Environment]::GetEnvironmentVariable('Path', 'User')
if (-not ($userPath -split ';' | Where-Object { $_ -eq $binDir })) {
    [System.Environment]::SetEnvironmentVariable('Path', "$userPath;$binDir", 'User')
    Write-Host "Added $binDir to your PATH; open a new terminal to use netfiles"
}
$env:Path = "$env:Path;$binDir"

& (Join-Path $binDir 'netfiles.exe') init
