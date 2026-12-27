<#
.SYNOPSIS
    Shared line-ending normalization for goose patch files.

.DESCRIPTION
    `git apply` refuses a CRLF patch against an LF checkout ("patch does not
    apply"), and with --ignore-whitespace it does not fail at all: it applies
    the patch and writes a stray CR into every patched line, so the built
    source silently differs from the intended LF source. Both
    scripts/build-goose.ps1 (which applies the patches for the sidecar build)
    and scripts/check-patch-compat.ps1 (which only checks them) therefore
    normalize every patch to LF before handing it to git.

    The patch files under patches/goose are never modified; the normalized
    copies are written to a scratch directory.

    This file only defines a function; dot-source it:

        . (Join-Path $PSScriptRoot 'patch-eol.ps1')
        $normalized = Get-NormalizedPatchFile -PatchPath $patch -OutDir $scratch
#>

function Get-NormalizedPatchFile {
    param(
        [Parameter(Mandatory = $true)]
        [string]$PatchPath,

        [Parameter(Mandatory = $true)]
        [string]$OutDir
    )

    if (-not (Test-Path -LiteralPath $PatchPath)) {
        throw "patch file not found: $PatchPath"
    }

    [IO.Directory]::CreateDirectory($OutDir) | Out-Null
    $target = Join-Path $OutDir (Split-Path -Leaf $PatchPath)

    # CRLF -> LF; a lone CR is normalized as well, so a patch never depends
    # on the line endings of the checkout it is applied to.
    $text = [System.IO.File]::ReadAllText($PatchPath)
    $text = $text -replace "`r`n", "`n" -replace "`r", "`n"

    # UTF-8 without BOM: a BOM would end up in front of the first patch line
    # and `git apply` would reject the file.
    [System.IO.File]::WriteAllText($target, $text, (New-Object System.Text.UTF8Encoding($false)))

    return $target
}
