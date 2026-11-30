# kdr installer for Windows:
#   irm https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.ps1 | iex
# Installs to %LOCALAPPDATA%\Programs\kdr and adds it to your user PATH.
$ErrorActionPreference = 'Stop'
$repo = 'BuildingTechAlternatives/kdr'
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'aarch64' } else { 'x86_64' }
$asset = "kdr-windows-$arch.exe"
$base = if ($env:KDR_VERSION) { "https://github.com/$repo/releases/download/v$($env:KDR_VERSION.TrimStart('v'))" } else { "https://github.com/$repo/releases/latest/download" }
$dest = Join-Path $env:LOCALAPPDATA 'Programs\kdr'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
$tmp = Join-Path ([IO.Path]::GetTempPath()) "kdr-$PID.exe"

Write-Host "Downloading $asset..."
Invoke-WebRequest -UseBasicParsing "$base/$asset" -OutFile $tmp
$sums = (Invoke-WebRequest -UseBasicParsing "$base/SHA256SUMS").Content
$want = ($sums -split "`n" | Where-Object { $_ -match " $([regex]::Escape($asset))\s*$" } | ForEach-Object { ($_ -split ' ')[0] }) | Select-Object -First 1
$got = (Get-FileHash $tmp -Algorithm SHA256).Hash.ToLower()
if (-not $want -or $want.ToLower() -ne $got) { Remove-Item $tmp; throw "kdr: checksum mismatch for $asset, not installing" }

Move-Item -Force $tmp (Join-Path $dest 'kdr.exe')
$path = [Environment]::GetEnvironmentVariable('Path', 'User')
if (-not ($path -split ';' | Where-Object { $_ -eq $dest })) {
  [Environment]::SetEnvironmentVariable('Path', "$path;$dest", 'User')
  Write-Host "Added $dest to your PATH (open a new terminal)."
}
Write-Host "Installed kdr. Start it with:  kdr"
