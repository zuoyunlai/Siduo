param(
    [switch]$SkipBuild,
    [switch]$SkipCopy,
    [int]$LockTimeoutMinutes = 120,
    [string]$Features = 'acp-http,rustls-tls,system-keyring,bundled-mcp,scheduler,tree-sitter,platform-apps,chat-recall,code-mode'
)

$ErrorActionPreference = 'Stop'

if ($SkipBuild -and -not $SkipCopy) {
    throw "-SkipBuild cannot install a sidecar; pass -SkipCopy or run a full build"
}

$Root = Split-Path -Parent $PSScriptRoot
# Shared patch line-ending normalization (see scripts/patch-eol.ps1).
. (Join-Path $PSScriptRoot 'patch-eol.ps1')

$Tag = 'v1.64.0'
# Pin the upstream commit; the tag is documentation and is cross-checked below.
$Commit = '360f14ee4502bc815f57a632632dd516c983e816'
$Clone = Join-Path $Root '.build\goose'
$PatchDir = Join-Path $Root 'patches\goose'
$Target = Join-Path $Root 'apps\desktop\src-tauri\binaries\siduo-engine-x86_64-pc-windows-msvc.exe'

$Cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path -LiteralPath $Cargo)) {
    $Cargo = 'cargo'
}

# Serialize builds: the clone is reset in place, so two runs must not overlap.
$LockPath = Join-Path $Root '.build\goose.lock'
[IO.Directory]::CreateDirectory((Split-Path -Parent $LockPath)) | Out-Null
$lock = $null
$deadline = [DateTime]::UtcNow.AddMinutes($LockTimeoutMinutes)
while ($null -eq $lock) {
    try {
        $lock = [IO.File]::Open(
            $LockPath,
            [IO.FileMode]::OpenOrCreate,
            [IO.FileAccess]::ReadWrite,
            [IO.FileShare]::None
        )
    } catch [System.IO.IOException] {
        if ([DateTime]::UtcNow -ge $deadline) {
            throw "another build-goose run holds $LockPath; close it or wait and retry"
        }
        Write-Host "waiting for another build-goose run to finish..."
        Start-Sleep -Seconds 2
    }
}

try {
    if (-not (Test-Path -LiteralPath (Join-Path $Clone '.git'))) {
        # rust-cache may restore target/ without .git; clone refuses a
        # non-empty destination, so initialize the repository in place.
        [IO.Directory]::CreateDirectory($Clone) | Out-Null
        git -C $Clone init
        if ($LASTEXITCODE -ne 0) { throw "git init failed" }
        git -C $Clone remote add origin https://github.com/aaif-goose/goose
        if ($LASTEXITCODE -ne 0) { throw "git remote failed" }
    }

    $tagRef = git -C $Clone rev-parse -q --verify "refs/tags/$Tag" 2>$null
    if (-not $tagRef) {
        git -C $Clone fetch --depth 1 origin "refs/tags/${Tag}:refs/tags/${Tag}"
        if ($LASTEXITCODE -ne 0) { throw "git fetch $Tag failed" }
    }

    # A moved or re-pointed tag must fail loudly instead of silently changing the build.
    $tagCommit = "$(git -C $Clone rev-parse -q --verify "refs/tags/$Tag^{commit}")".Trim()
    if ($LASTEXITCODE -ne 0 -or $tagCommit -ne $Commit) {
        $found = if ($tagCommit) { $tagCommit } else { 'nothing' }
        throw "upstream tag $Tag resolves to $found, expected pinned commit $Commit; refusing to build"
    }

    git -C $Clone reset --hard $Commit
    if ($LASTEXITCODE -ne 0) { throw "git reset $Commit failed" }

    $head = "$(git -C $Clone rev-parse HEAD)".Trim()
    if ($LASTEXITCODE -ne 0 -or $head -ne $Commit) {
        throw "goose checkout is at '$head', expected pinned commit $Commit"
    }

    git -C $Clone clean -fd
    if ($LASTEXITCODE -ne 0) { throw "git clean failed" }

    $applied = @()
    # Scratch copies of the patches, normalized to LF (scripts/patch-eol.ps1).
    $normalizedDir = Join-Path $Root '.build\patch-normalized'
    # Record of the patch chain that produced this tree, so
    # scripts/test-goose-patches.ps1 can prove the tree matches the current
    # patches/ directory instead of an older chain. It is invalidated here:
    # the tree below is rebuilt from scratch, so a stale record must not
    # survive into the next test run.
    $chainManifest = Join-Path $Root '.build\patch-chain.json'
    Remove-Item -LiteralPath $chainManifest -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $PatchDir) {
        Get-ChildItem -LiteralPath $PatchDir -Filter '*.patch' | Sort-Object Name | ForEach-Object {
            $patchName = $_.Name
            # Apply an LF copy of the patch: a CRLF patch is rejected by
            # `git apply` on an LF checkout, and with --ignore-whitespace it
            # is accepted while silently injecting stray CRs into the patched
            # lines. The file in patches/ is never modified.
            $patch = Get-NormalizedPatchFile -PatchPath $_.FullName -OutDir $normalizedDir
            Write-Host "Applying $patchName"
            try {
                git -C $Clone apply --check --ignore-whitespace -- $patch
                if ($LASTEXITCODE -ne 0) { throw "check failed" }
                git -C $Clone apply --ignore-whitespace -- $patch
                if ($LASTEXITCODE -ne 0) { throw "apply failed" }
            } catch {
                $prefix = if ($applied.Count -gt 0) {
                    " after applying: $($applied -join ', ')"
                } else {
                    ' before any patch was applied'
                }
                throw "patch $patchName failed${prefix}: $($_.Exception.Message)"
            }
            $applied += $patchName
        }
    }

    # Remember which patch bytes produced this tree.
    $chain = [ordered]@{
        commit  = $Commit
        tag     = $Tag
        patches = [ordered]@{}
    }
    foreach ($name in $applied) {
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $PatchDir $name)).Hash
        $chain.patches[$name] = $hash.ToLowerInvariant()
    }
    [IO.Directory]::CreateDirectory((Split-Path -Parent $chainManifest)) | Out-Null
    [IO.File]::WriteAllText(
        $chainManifest,
        ($chain | ConvertTo-Json -Depth 4),
        (New-Object System.Text.UTF8Encoding($false))
    )

    if (-not $SkipBuild) {
        $env:RUSTUP_TOOLCHAIN = 'stable'
        $env:CARGO_HTTP_PROXY = ''
        $env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'
        # aws-lc-sys wants NASM on Windows; use its prebuilt assembly objects instead.
        $env:AWS_LC_SYS_PREBUILT_NASM = '1'

        & $Cargo build --profile lean -p goose-cli --bin goose --no-default-features --features $Features --manifest-path (Join-Path $Clone 'Cargo.toml')
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    }

    if (-not $SkipCopy) {
        $built = Join-Path $Clone 'target\lean\goose.exe'
        if (-not (Test-Path -LiteralPath $built)) { throw "built binary missing: $built" }

        $targetDir = Split-Path -Parent $Target
        [IO.Directory]::CreateDirectory($targetDir) | Out-Null

        $temp = "$Target.$PID.tmp.exe"
        try {
            Copy-Item -LiteralPath $built -Destination $temp -Force
            & $temp --version
            if ($LASTEXITCODE -ne 0) { throw "sidecar version check failed before install" }
            try {
                Move-Item -LiteralPath $temp -Destination $Target -Force
            } catch {
                throw "failed to replace the sidecar; close Siduo and retry: $($_.Exception.Message)"
            }
        } finally {
            if (Test-Path -LiteralPath $temp) {
                Remove-Item -LiteralPath $temp -Force -ErrorAction SilentlyContinue
            }
        }

        & $Target --version
        if ($LASTEXITCODE -ne 0) { throw "sidecar version check failed" }
    }

    Write-Host "goose fork ready"
}
finally {
    if ($null -ne $lock) {
        $lock.Dispose()
    }
    Remove-Item -LiteralPath $LockPath -Force -ErrorAction SilentlyContinue
}
