param(
    # Unsigned installers are an explicit local choice, never the default.
    # Without this switch a missing certificate fails the build instead of
    # shipping a package SmartScreen blocks on first install.
    [switch]$Unsigned
)

$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
$AppDir = Join-Path $Root 'apps\desktop\src-tauri'
$Sidecar = Join-Path $AppDir 'binaries\siduo-engine-x86_64-pc-windows-msvc.exe'

if (-not (Test-Path $Sidecar)) {
    throw "goose sidecar missing; run scripts/build-goose.ps1 first"
}

$thumbprint = $env:SIDUO_WINDOWS_CERT_THUMBPRINT
$signCommand = $env:SIDUO_WINDOWS_SIGN_COMMAND
$hasCredentials =
    -not [string]::IsNullOrWhiteSpace($thumbprint) -or
    -not [string]::IsNullOrWhiteSpace($signCommand)

if (-not $hasCredentials -and -not $Unsigned) {
    throw @'
Refusing to build an unsigned installer: no Windows code signing credentials.
  missing: SIDUO_WINDOWS_CERT_THUMBPRINT (certificate store) or SIDUO_WINDOWS_SIGN_COMMAND (external signer)
  optional: SIDUO_WINDOWS_TIMESTAMP_URL (RFC 3161 timestamp, used with the thumbprint)
Pass -Unsigned for a local, explicitly unsigned installer (the log then prints
"signing: unsigned"); such an installer must not be published. See docs/signing.md.
'@
}

$running = Get-Process siduo-desktop, Siduo, siduo-engine -ErrorAction SilentlyContinue
if ($running) {
    $names = ($running | Select-Object -ExpandProperty ProcessName -Unique) -join ' / '
    throw "Siduo is running ($names); exit it before building so the release binaries can be replaced"
}

$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:RUSTUP_TOOLCHAIN = 'stable'
$env:CARGO_HTTP_PROXY = ''
$env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'

$Temp = Join-Path $Root '.build\tmp'
New-Item -ItemType Directory -Force $Temp | Out-Null
$env:TEMP = $Temp
$env:TMP = $Temp

npm --prefix (Join-Path $Root 'ui') run build
if ($LASTEXITCODE -ne 0) { throw "frontend build failed" }

Push-Location $AppDir
try {
    $tauriArgs = @('build', '--config', 'tauri.conf.json')
    $signing = @{}
    if (-not [string]::IsNullOrWhiteSpace($thumbprint)) {
        $signing.certificateThumbprint = $thumbprint
        if ($env:SIDUO_WINDOWS_TIMESTAMP_URL) {
            $signing.timestampUrl = $env:SIDUO_WINDOWS_TIMESTAMP_URL
        }
    }
    if (-not [string]::IsNullOrWhiteSpace($signCommand)) {
        $signing.signCommand = $env:SIDUO_WINDOWS_SIGN_COMMAND
    }
    if ($signing.Count -gt 0) {
        $configPath = Join-Path $Temp 'signing.json'
        @{ bundle = @{ windows = $signing } } |
            ConvertTo-Json -Depth 6 |
            Set-Content -LiteralPath $configPath -Encoding utf8
        $tauriArgs += @('--config', $configPath)
    }
    npx --yes @tauri-apps/cli@2.13.0 @tauriArgs
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }

    # Tauri derives the NSIS filename from `productName` (司舵). On a
    # non-UTF-8 Windows runner that becomes mojibake before GitHub upload and
    # the updater URL no longer matches the published asset name. Keep the
    # installer's display name Chinese, but deliver ASCII artifact filenames.
    $confPath = Join-Path $AppDir 'tauri.conf.json'
    $version = [string]((Get-Content -LiteralPath $confPath -Raw -Encoding UTF8 | ConvertFrom-Json).version)
    $nsisDir = Join-Path $AppDir 'target\release\bundle\nsis'
    $installer = Get-ChildItem -LiteralPath $nsisDir -Filter '*-setup.exe' -File |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $installer) { throw "NSIS installer not found in $nsisDir" }
    $installerName = "Siduo_${version}_x64-setup.exe"
    $installerPath = Join-Path $nsisDir $installerName
    if ($installer.Name -ne $installerName) {
        if (Test-Path -LiteralPath $installerPath) { Remove-Item -LiteralPath $installerPath -Force }
        $oldSig = "$($installer.FullName).sig"
        Rename-Item -LiteralPath $installer.FullName -NewName $installerName
        if (Test-Path -LiteralPath $oldSig) {
            $newSig = "$installerPath.sig"
            if (Test-Path -LiteralPath $newSig) { Remove-Item -LiteralPath $newSig -Force }
            Rename-Item -LiteralPath $oldSig -NewName "$installerName.sig"
        }
    }
    Write-Host "installer artifact: $installerName"

    # Trust the artifact, not the intent: a thumbprint can be configured while
    # the produced package ends up unsigned, and that must fail the build.
    $signature = Get-AuthenticodeSignature -LiteralPath $installerPath
    if ($Unsigned) {
        if ($signature.Status -ne 'NotSigned') {
            throw "expected an unsigned installer but Authenticode status is '$($signature.Status)'"
        }
        Write-Warning 'signing: unsigned (-Unsigned); do not publish this installer'
    }
    else {
        if ($signature.Status -ne 'Valid') {
            $detail = $signature.StatusMessage
            throw "signing: failed; Authenticode status is '$($signature.Status)' ($detail). Check the certificate, the timestamp URL and docs/signing.md"
        }
        $stamped = if ($signature.TimeStamperCertificate) { 'timestamped' } else { 'NOT timestamped' }
        $subject = $signature.SignerCertificate.Subject
        Write-Host "signing: signed ($stamped; $subject)"
        if (-not $signature.TimeStamperCertificate) {
            Write-Warning 'installer is signed but carries no timestamp; signatures expire with the certificate'
        }
    }
}
finally {
    Pop-Location
}

Write-Host "installer: $(Join-Path $AppDir 'target\release\bundle\nsis')"
