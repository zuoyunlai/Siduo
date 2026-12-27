$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
$AppDir = Join-Path $Root 'apps\desktop\src-tauri'
$Sidecar = Join-Path $AppDir 'binaries\siduo-engine-x86_64-pc-windows-msvc.exe'

if (-not (Test-Path $Sidecar)) {
    throw "goose sidecar missing; run scripts/build-goose.ps1 first"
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
    if ($env:SIDUO_WINDOWS_CERT_THUMBPRINT) {
        $signing.certificateThumbprint = $env:SIDUO_WINDOWS_CERT_THUMBPRINT
        if ($env:SIDUO_WINDOWS_TIMESTAMP_URL) {
            $signing.timestampUrl = $env:SIDUO_WINDOWS_TIMESTAMP_URL
        }
    }
    if ($env:SIDUO_WINDOWS_SIGN_COMMAND) {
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
}
finally {
    Pop-Location
}

Write-Host "installer: $(Join-Path $AppDir 'target\release\bundle\nsis')"
