# Registers the WinBelt package for the current user, pointing at the folder with winbelt.exe.
#   install-package.ps1 [-ExeFolder <folder>] [-Uninstall]
# Trusting the certificate needs admin once per PC; the script asks for it (UAC) only if needed.
param([string]$ExeFolder = "$env:ProgramFiles\WinBelt", [switch]$Uninstall)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Get-AppxPackage -Name WinBelt | Remove-AppxPackage
if ($Uninstall) { "Removed"; return }
$cer = "$PSScriptRoot\WinBelt.cer"
$thumb = (New-Object System.Security.Cryptography.X509Certificates.X509Certificate2 $cer).Thumbprint
if (-not (Test-Path "Cert:\LocalMachine\TrustedPeople\$thumb")) {
    Start-Process powershell -Verb RunAs -Wait -ArgumentList "-NoProfile -Command Import-Certificate -FilePath '$cer' -CertStoreLocation Cert:\LocalMachine\TrustedPeople"
}
# Sparse package: winbelt.exe and winbelt_menu.dll are used from $ExeFolder.
Add-AppxPackage -Path "$root\target\WinBelt.msix" -ExternalLocation $ExeFolder
"Installed"
