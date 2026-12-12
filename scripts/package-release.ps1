<#
.SYNOPSIS
  Build the double-clickable release layout:
    dist\tja-to-switch-win-x64\
      tja-to-switch-gui.exe   (double-click this one)
      Bridge.exe              (self-contained single-file, launched directly)
      BepInEx\plugins\RF.TekaTeka\*.dll  (TekaTeka plugin DLLs, when found)

  The GUI finds Bridge.exe next to itself and passes it to the
  pipeline automatically. No .NET runtime installation is required
  (self-contained single-file publish).
#>
param(
    [string]$OutDir = "",
    [string]$TekaTekaDir = ""
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $root "dist\tja-to-switch-win-x64"
}

Write-Host "== cargo build --release =="
Push-Location $root
try {
    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    Write-Host "== dotnet publish bridge (win-x64 self-contained single-file) =="
    foreach ($stale in @("Bridge.dll", "Bridge.deps.json", "Bridge.runtimeconfig.json", "Bridge.pdb")) {
        $stalePath = Join-Path $OutDir $stale
        if (Test-Path $stalePath) { Remove-Item $stalePath -Force }
    }
    dotnet publish "crates\bridge\Bridge.csproj" -c Release -r win-x64 `
        --self-contained true -p:PublishSingleFile=true -o $OutDir
    if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed" }
    $pdbPath = Join-Path $OutDir "Bridge.pdb"
    if (Test-Path $pdbPath) { Remove-Item $pdbPath -Force }
} finally {
    Pop-Location
}

Write-Host "== copy Rust executable =="
Copy-Item (Join-Path $root "target\release\tja-to-switch-gui.exe") $OutDir -Force

Write-Host "== copy TekaTeka plugin DLLs (standalone mode) =="
if ([string]::IsNullOrWhiteSpace($TekaTekaDir)) {
    $candidates = @()
    if (-not [string]::IsNullOrWhiteSpace($env:GAME_ROOT)) { $candidates += $env:GAME_ROOT }
    $walk = $root
    for ($i = 0; $i -lt 5 -and $null -ne $walk; $i++) {
        $candidates += $walk
        $walk = Split-Path -Parent $walk
    }
    foreach ($cand in $candidates) {
        $probe = Join-Path $cand "BepInEx\plugins\RF.TekaTeka\tja2fumen.dll"
        if (Test-Path $probe) { $TekaTekaDir = Join-Path $cand "BepInEx\plugins\RF.TekaTeka"; break }
    }
}
$tekaDlls = @("tja2fumen.dll", "RF.TekaTeka.dll", "SonicAudioLib.dll")
if (-not [string]::IsNullOrWhiteSpace($TekaTekaDir) -and ($tekaDlls | ForEach-Object { Test-Path (Join-Path $TekaTekaDir $_) }) -notcontains $false) {
    $tekaDest = Join-Path $OutDir "BepInEx\plugins\RF.TekaTeka"
    New-Item -ItemType Directory -Force -Path $tekaDest | Out-Null
    foreach ($dll in $tekaDlls) { Copy-Item (Join-Path $TekaTekaDir $dll) $tekaDest -Force }
    Write-Host "  bundled plugin DLLs from: $TekaTekaDir"
} else {
    Write-Warning "TekaTeka plugin DLLs not found (specify -TekaTekaDir); the release will require a Steam game install with RF.TekaTeka."
}

Write-Host ""
Write-Host "Release layout ready:"
Get-ChildItem $OutDir | ForEach-Object {
    Write-Host ("  {0,-32} {1,10:N0} bytes" -f $_.Name, $_.Length)
}
Write-Host ""
Write-Host "Double-click: $OutDir\tja-to-switch-gui.exe"
