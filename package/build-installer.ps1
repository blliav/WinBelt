# Builds everything and makes target\WinBelt-Setup.exe (needs Inno Setup 6).
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Push-Location $root
try {
    # Cargo prints progress and warnings on stderr; only its exit code means failure.
    $ErrorActionPreference = 'Continue'
    cargo build --release --workspace 2>&1 | ForEach-Object { "$_" }
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE) { throw "cargo build failed" }
    & "$PSScriptRoot\build-package.ps1"
    $iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
              "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) { throw "Inno Setup 6 not found (winget install JRSoftware.InnoSetup)" }
    & $iscc /Q "$PSScriptRoot\installer.iss"
    if ($LASTEXITCODE) { throw "Inno Setup failed" }
    "Built $root\target\WinBelt-Setup.exe"
} finally { Pop-Location }
