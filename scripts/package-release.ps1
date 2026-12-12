<#
.SYNOPSIS
  Build the double-clickable release layout:
    dist\tja-to-switch-win-x64\
      tja-to-switch-gui.exe   (double-click this one)
      Bridge.exe              (self-contained single-file, launched directly)

  The GUI finds Bridge.exe next to itself and passes it to the
  pipeline automatically. No .NET runtime installation is required
  (self-contained single-file publish).
#>
param(
    [string]$OutDir = ""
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
} finally {
    Pop-Location
}

Write-Host "== copy Rust executable =="
Copy-Item (Join-Path $root "target\release\tja-to-switch-gui.exe") $OutDir -Force

Write-Host ""
Write-Host "Release layout ready:"
Get-ChildItem $OutDir | ForEach-Object {
    Write-Host ("  {0,-32} {1,10:N0} bytes" -f $_.Name, $_.Length)
}
Write-Host ""
Write-Host "Double-click: $OutDir\tja-to-switch-gui.exe"
