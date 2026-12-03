# Builds and signs target\WinBelt.msix (the sparse package for the Windows 11 right-click menu).
# The signing certificate "CN=WinBelt" is created once in this user's certificate store; its
# public part is exported to package\WinBelt.cer, which every station must trust.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" | Sort-Object FullName | Select-Object -Last 1
$bin = $sdk.DirectoryName
$msix = "$root\target\WinBelt.msix"
$stage = "$root\target\package"
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item "$PSScriptRoot\content" $stage -Recurse
Copy-Item "$root\target\release\winbelt.exe", "$root\target\release\winbelt_menu.dll" $stage
& "$bin\makeappx.exe" pack /o /d $stage /p $msix | Out-Null
if ($LASTEXITCODE) { throw "makeappx failed" }

$cert = Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.Subject -eq 'CN=WinBelt' -and $_.HasPrivateKey } | Select-Object -First 1
if (-not $cert) {
    $cert = New-SelfSignedCertificate -Type Custom -Subject 'CN=WinBelt' -KeyUsage DigitalSignature -FriendlyName 'WinBelt package signing' `
        -CertStoreLocation Cert:\CurrentUser\My -NotAfter (Get-Date).AddYears(20) `
        -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
}
Export-Certificate -Cert $cert -FilePath "$PSScriptRoot\WinBelt.cer" | Out-Null
& "$bin\signtool.exe" sign /q /fd SHA256 /sha1 $cert.Thumbprint $msix
if ($LASTEXITCODE) { throw "signtool failed" }
"Built $msix"
