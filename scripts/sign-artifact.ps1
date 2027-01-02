param(
    [Parameter(Mandatory = $true)]
    [string]$Path,
    # Credentials come from the environment so nothing secret lands in shell
    # history or in the repository (release-trust NFR-001).
    [string]$Thumbprint = $env:SIDUO_WINDOWS_CERT_THUMBPRINT,
    [string]$PfxPath = $env:SIDUO_WINDOWS_PFX_PATH,
    [string]$TimestampUrl = $(if ($env:SIDUO_WINDOWS_TIMESTAMP_URL) { $env:SIDUO_WINDOWS_TIMESTAMP_URL } else { 'http://timestamp.digicert.com' }),
    [string]$SigntoolPath = ''
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $Path)) {
    throw "artifact not found: $Path"
}

$hasThumbprint = -not [string]::IsNullOrWhiteSpace($Thumbprint)
$hasPfx = -not [string]::IsNullOrWhiteSpace($PfxPath)
if (-not $hasThumbprint -and -not $hasPfx) {
    throw 'No signing credentials: set SIDUO_WINDOWS_CERT_THUMBPRINT (certificate store) or SIDUO_WINDOWS_PFX_PATH (PFX file). Nothing was signed.'
}
if ($hasThumbprint -and $hasPfx) {
    throw 'Provide only one of -Thumbprint / -PfxPath'
}

function Resolve-Signtool([string]$Explicit) {
    if ($Explicit) {
        if (-not (Test-Path -LiteralPath $Explicit)) { throw "signtool not found at $Explicit" }
        return (Resolve-Path -LiteralPath $Explicit).Path
    }
    $command = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    $kitsRoot = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    if (Test-Path -LiteralPath $kitsRoot) {
        $candidate = Get-ChildItem -LiteralPath $kitsRoot -Directory -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            ForEach-Object { Join-Path $_.FullName 'x64\signtool.exe' } |
            Where-Object { Test-Path -LiteralPath $_ } |
            Select-Object -First 1
        if ($candidate) { return $candidate }
    }
    throw 'signtool.exe not found: install the Windows SDK signing tools or pass -SigntoolPath. Nothing was signed.'
}

$signtool = Resolve-Signtool $SigntoolPath

$signArgs = @('sign', '/fd', 'sha256', '/td', 'sha256', '/tr', $TimestampUrl)
if ($hasThumbprint) {
    $signArgs += @('/sha1', $Thumbprint)
    $credentialLabel = "certificate thumbprint $Thumbprint"
}
else {
    $password = $env:SIDUO_WINDOWS_PFX_PASSWORD
    if ([string]::IsNullOrEmpty($password)) {
        throw 'SIDUO_WINDOWS_PFX_PASSWORD is required with -PfxPath; it is read from the environment only'
    }
    $signArgs += @('/f', $PfxPath, '/p', $password)
    $credentialLabel = "PFX $PfxPath"
}
$signArgs += $Path

& $signtool @signArgs
if ($LASTEXITCODE -ne 0) { throw "signtool sign failed (exit $LASTEXITCODE)" }

& $signtool verify /pa /all $Path
if ($LASTEXITCODE -ne 0) { throw "signtool verify failed (exit $LASTEXITCODE)" }

$signature = Get-AuthenticodeSignature -LiteralPath $Path
if ($signature.Status -ne 'Valid') {
    throw "Authenticode status after signing is '$($signature.Status)' ($($signature.StatusMessage))"
}
if (-not $signature.TimeStamperCertificate) {
    Write-Warning "no timestamp on $([IO.Path]::GetFileName($Path)); the signature expires with the certificate"
}

Write-Host "signtool: signed $([IO.Path]::GetFileName($Path)) with $credentialLabel (timestamp $TimestampUrl)"
