<#
.SYNOPSIS
  Build the double-clickable release layout:
    dist\tja-to-switch-win-x64\
      tja-to-switch-gui.exe   (double-click this one)
      Bridge.exe              (self-contained single-file, launched directly)
      tja2fumen.dll           (only external converter library needed; when found)

  The GUI finds Bridge.exe next to itself and launches it automatically.
  No .NET runtime, Steam game, BepInEx, or RF.TekaTeka.dll is required.
#>
param(
    [string]$OutDir = "",
    [string]$Tja2FumenDll = ""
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

Write-Host "== copy tja2fumen.dll (no RF.TekaTeka / BepInEx required) =="
if (-not [string]::IsNullOrWhiteSpace($Tja2FumenDll) -and (Test-Path $Tja2FumenDll -PathType Container)) {
    $Tja2FumenDll = Join-Path $Tja2FumenDll "tja2fumen.dll"
}
if ([string]::IsNullOrWhiteSpace($Tja2FumenDll)) {
    $candidates = @()
    if (-not [string]::IsNullOrWhiteSpace($env:TJA2FUMEN_DLL)) { $candidates += $env:TJA2FUMEN_DLL }
    $candidates += (Join-Path $root "tja2fumen.dll")
    $candidates += (Join-Path $OutDir "tja2fumen.dll")
    if (-not [string]::IsNullOrWhiteSpace($env:GAME_ROOT)) {
        $candidates += (Join-Path $env:GAME_ROOT "tja2fumen.dll")
        $candidates += (Join-Path $env:GAME_ROOT "BepInEx\plugins\RF.TekaTeka\tja2fumen.dll")
    }
    $walk = $root
    for ($i = 0; $i -lt 5 -and $null -ne $walk; $i++) {
        $candidates += (Join-Path $walk "tja2fumen.dll")
        $candidates += (Join-Path $walk "BepInEx\plugins\RF.TekaTeka\tja2fumen.dll")
        $walk = Split-Path -Parent $walk
    }
    foreach ($cand in $candidates) {
        if (-not [string]::IsNullOrWhiteSpace($cand) -and (Test-Path $cand -PathType Leaf)) {
            $Tja2FumenDll = $cand
            break
        }
    }
}
if (-not [string]::IsNullOrWhiteSpace($Tja2FumenDll) -and (Test-Path $Tja2FumenDll -PathType Leaf)) {
    $destDll = Join-Path $OutDir "tja2fumen.dll"
    if ([System.IO.Path]::GetFullPath($Tja2FumenDll) -ne [System.IO.Path]::GetFullPath($destDll)) {
        Copy-Item $Tja2FumenDll $destDll -Force
    }
    Write-Host "  bundled tja2fumen.dll from: $Tja2FumenDll"
} else {
    Write-Warning "tja2fumen.dll not found (specify -Tja2FumenDll); place tja2fumen.dll next to tja-to-switch-gui.exe before running."
}

Write-Host ""
Write-Host "Release layout ready:"
Get-ChildItem $OutDir | ForEach-Object {
    Write-Host ("  {0,-32} {1,10:N0} bytes" -f $_.Name, $_.Length)
}
Write-Host ""
Write-Host "Double-click: $OutDir\tja-to-switch-gui.exe"
