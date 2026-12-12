<#
.SYNOPSIS
  Build the double-clickable release layout:
    dist\tja-to-switch-win-x64\
      tja-to-switch-gui.exe   (double-click this one)
      tja-to-switch.exe
      Bridge.exe              (.NET apphost, launched directly)
      Bridge.dll + Bridge.runtimeconfig.json

  The GUI finds Bridge.exe/Bridge.dll next to itself and passes it
  to the CLI child automatically. A .NET 8 runtime must be installed
  for the bridge (framework-dependent publish).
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

    Write-Host "== dotnet publish bridge (win-x64 apphost) =="
    dotnet publish "crates\bridge\Bridge.csproj" -c Release -r win-x64 `
        --self-contained false -o $OutDir
    if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed" }
} finally {
    Pop-Location
}

Write-Host "== copy Rust executables =="
Copy-Item (Join-Path $root "target\release\tja-to-switch.exe") $OutDir -Force
Copy-Item (Join-Path $root "target\release\tja-to-switch-gui.exe") $OutDir -Force

Write-Host ""
Write-Host "Release layout ready:"
Get-ChildItem $OutDir | ForEach-Object {
    Write-Host ("  {0,-32} {1,10:N0} bytes" -f $_.Name, $_.Length)
}
Write-Host ""
Write-Host "Double-click: $OutDir\tja-to-switch-gui.exe"
