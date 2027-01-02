param(
    # Produces the Tauri updater manifest (latest.json) from the artifacts that
    # were just built. Fields follow the static-JSON updater schema:
    #   version / notes / pub_date / platforms.<target>.{signature,url}
    [string]$Dir = '',
    # Release tag used in the download URL; defaults to v<version>.
    [string]$Tag = '',
    [string]$Repository = 'zuoyunlai/Siduo',
    [string]$OutFile = 'latest.json'
)

$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Dir)) {
    $Dir = Join-Path $Root 'apps\desktop\src-tauri\target\release\bundle\nsis'
}
if (-not (Test-Path -LiteralPath $Dir)) {
    throw "bundle directory not found: $Dir (run scripts/build-installer.ps1 first)"
}

$confPath = Join-Path $Root 'apps\desktop\src-tauri\tauri.conf.json'
if (-not (Test-Path -LiteralPath $confPath)) {
    throw "tauri.conf.json not found: $confPath"
}
$version = [string]((Get-Content -LiteralPath $confPath -Raw -Encoding UTF8 | ConvertFrom-Json).version)
if ([string]::IsNullOrWhiteSpace($version)) {
    throw "$confPath has no version"
}

$installers = @(Get-ChildItem -LiteralPath $Dir -Filter '*.exe' -File)
if ($installers.Count -eq 0) {
    throw "no installer (*.exe) in $Dir; build it with scripts/build-installer.ps1"
}
if ($installers.Count -gt 1) {
    $names = ($installers | Select-Object -ExpandProperty Name) -join ', '
    throw "expected exactly one installer in $Dir, found $($installers.Count): $names"
}
$installer = $installers[0]

# Tauri derives the NSIS filename from productName (司舵); a non-ASCII artifact
# name turns into mojibake on upload and the updater URL stops matching.
if ($installer.Name -notmatch '^[A-Za-z0-9._-]+$') {
    throw "installer filename is not ASCII: $($installer.Name)"
}
$expectedName = "Siduo_${version}_x64-setup.exe"
if ($installer.Name -ne $expectedName) {
    throw "installer filename does not match the tauri.conf.json version: expected $expectedName, found $($installer.Name)"
}

# A missing .sig means the Tauri updater private key was absent. The manifest is
# still written so the release step fails in one place, with the reason.
$sigPath = "$($installer.FullName).sig"
$signature = ''
if (Test-Path -LiteralPath $sigPath) {
    $signature = (Get-Content -LiteralPath $sigPath -Raw).Trim()
}
else {
    Write-Warning "updater signature missing: $sigPath. TAURI_SIGNING_PRIVATE_KEY was not available, so latest.json gets an empty signature and scripts/check-updater-manifest.mjs will fail."
}

$urlTag = if ([string]::IsNullOrWhiteSpace($Tag)) { "v$version" } else { $Tag }
$manifest = [ordered]@{
    version   = $version
    notes     = "Siduo $urlTag"
    pub_date  = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = [ordered]@{
        'windows-x86_64' = [ordered]@{
            signature = $signature
            url       = "https://github.com/$Repository/releases/download/$urlTag/$($installer.Name)"
        }
    }
}

$outPath = if ([IO.Path]::IsPathRooted($OutFile)) { $OutFile } else { Join-Path $Dir $OutFile }
$json = $manifest | ConvertTo-Json -Depth 6
[IO.File]::WriteAllText($outPath, $json, (New-Object System.Text.UTF8Encoding($false)))

$status = if ($signature) { 'present' } else { 'MISSING (unsigned artifacts)' }
Write-Host "updater manifest: $outPath (version $version, tag $urlTag, signature $status)"
