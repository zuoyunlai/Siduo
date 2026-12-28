$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot

$rustPath = Join-Path $Root 'apps\desktop\src-tauri\src\redaction.rs'
$uiPath = Join-Path $Root 'ui\src\redaction.ts'
$patchPath = Get-ChildItem (Join-Path $Root 'patches\goose') -Filter '*.patch' |
    Where-Object {
        Select-String -LiteralPath $_.FullName -Pattern '^\+\s*r"\(\?x\)' -Quiet
    } |
    Select-Object -First 1
if (-not $patchPath) {
    throw 'cannot find the redaction patch in patches/goose'
}

$rust = [IO.File]::ReadAllText($rustPath, [Text.Encoding]::UTF8)
$rustPatterns = [regex]::Matches($rust, '(?m)^\s*r"([^"]+)",\s*$') |
    ForEach-Object { $_.Groups[1].Value } |
    Sort-Object -Unique
$ui = [IO.File]::ReadAllText($uiPath, [Text.Encoding]::UTF8)
$uiPatterns = [regex]::Matches($ui, '(?m)^\s*/(.+)/g,\s*$') |
    ForEach-Object { $_.Groups[1].Value } |
    Sort-Object -Unique

if ($rustPatterns.Count -eq 0 -or $uiPatterns.Count -eq 0) {
    throw 'could not extract redaction patterns from the sources'
}
if (($rustPatterns -join "`n") -ne ($uiPatterns -join "`n")) {
    throw "desktop and UI redaction patterns differ:`nrust:`n$($rustPatterns -join "`n")`nui:`n$($uiPatterns -join "`n")"
}

# The sidecar patch writes the same patterns as the alternatives of one
# free-spacing regex (r"(?x) ... | ..."). Extract them pattern by pattern
# instead of looking for the pattern strings anywhere in the file: a plain
# "contains" check also passes when a pattern only shows up in a comment or
# in an example, which would hide a patch that no longer redacts the token.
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
if (($patchPatterns -join "`n") -ne ($rustPatterns -join "`n")) {
    throw "sidecar redaction patch patterns differ:`npatch:`n$($patchPatterns -join "`n")`ndesktop:`n$($rustPatterns -join "`n")"
}

Write-Host "redaction patterns consistent: $($rustPatterns.Count)"
