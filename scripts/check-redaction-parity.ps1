$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot

# Single source of truth: the JSON manifest.
$manifestPath = Join-Path $Root 'scripts\redaction_patterns.json'
$rustPath = Join-Path $Root 'apps\desktop\src-tauri\src\redaction.rs'
$uiPath = Join-Path $Root 'ui\src\redaction-patterns.ts'
$serverRustPath = Join-Path $Root 'apps\server\src\redaction.rs'
$patchPath = Get-ChildItem (Join-Path $Root 'patches\goose') -Filter '*.patch' |
    Where-Object {
        Select-String -LiteralPath $_.FullName -Pattern '^\+\s*r"\(\?x\)' -Quiet
    } |
    Select-Object -First 1
if (-not $patchPath) {
    throw 'cannot find the redaction patch in patches/goose'
}

# --- 1. Extract patterns from the single source of truth ---
$manifest = Get-Content $manifestPath -Raw | ConvertFrom-Json
$manifestPatterns = @($manifest.patterns | Sort-Object -Unique)
if ($manifestPatterns.Count -eq 0) {
    throw 'manifest contains no patterns'
}
Write-Host "manifest patterns: $($manifestPatterns.Count)"

# --- 2. Desktop Rust: include_str! reads the manifest at compile time ---
# We verify the manifest path is referenced correctly.
$rust = [IO.File]::ReadAllText($rustPath, [Text.Encoding]::UTF8)
if (-not $rust.Contains('include_str!')) {
    throw "desktop redaction.rs does not use include_str! — it should read from the manifest"
}
if (-not $rust.Contains('redaction_patterns.json')) {
    throw "desktop redaction.rs does not reference redaction_patterns.json"
}
Write-Host "desktop Rust: OK (reads manifest via include_str!)"

# --- 3. Frontend TS: generated file must match manifest ---
$ui = [IO.File]::ReadAllText($uiPath, [Text.Encoding]::UTF8)
$uiPatterns = [regex]::Matches($ui, '(?m)^\s*/(.+)/g,\s*$') |
    ForEach-Object { $_.Groups[1].Value } |
    Sort-Object -Unique
if ($uiPatterns.Count -eq 0) {
    throw 'could not extract patterns from redaction-patterns.ts'
}
if (($uiPatterns -join "`n") -ne ($manifestPatterns -join "`n")) {
    throw "frontend patterns differ from manifest:`nmanifest:`n$($manifestPatterns -join "`n")`nfrontend:`n$($uiPatterns -join "`n")"
}
Write-Host "frontend TS: OK ($($uiPatterns.Count) patterns match manifest)"

# --- 4. Server Rust: include_str! reads the manifest at compile time ---
$serverRust = [IO.File]::ReadAllText($serverRustPath, [Text.Encoding]::UTF8)
if (-not $serverRust.Contains('include_str!')) {
    throw "server redaction.rs does not use include_str! — it should read from the manifest"
}
if (-not $serverRust.Contains('redaction_patterns.json')) {
    throw "server redaction.rs does not reference redaction_patterns.json"
}
Write-Host "server Rust: OK (reads manifest via include_str!)"

# --- 5. Goose patch: patterns must match manifest ---
$patchLines = [IO.File]::ReadAllLines($patchPath.FullName, [Text.Encoding]::UTF8)
$patchPatterns = @()
$inPatternBlock = $false
foreach ($line in $patchLines) {
    if (-not $inPatternBlock) {
        if ($line -match '^\+\s*r"\(\?x\)') { $inPatternBlock = $true }
        continue
    }
    if ($line -notmatch '^\+') { break }
    $alternative = $line.Substring(1).Trim()
    if ($alternative -match '^",?$') { break }
    if ($alternative.StartsWith('|')) { $alternative = $alternative.Substring(1).Trim() }
    if ($alternative) { $patchPatterns += $alternative }
}
$patchPatterns = @($patchPatterns | Sort-Object -Unique)

if ($patchPatterns.Count -eq 0) {
    throw "could not extract the token pattern block from $($patchPath.Name)"
}
if (($patchPatterns -join "`n") -ne ($manifestPatterns -join "`n")) {
    throw "sidecar patch patterns differ from manifest:`npatch:`n$($patchPatterns -join "`n")`nmanifest:`n$($manifestPatterns -join "`n")"
}
Write-Host "goose patch: OK ($($patchPatterns.Count) patterns match manifest)"

Write-Host ""
Write-Host "redaction parity: manifest ($($manifestPatterns.Count)) = frontend ($($uiPatterns.Count)) = patch ($($patchPatterns.Count))"
