param(
    [switch]$Full
)

$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
$Clone = Join-Path $Root '.build\goose'
$PatchDir = Join-Path $Root 'patches\goose'
$ChainManifest = Join-Path $Root '.build\patch-chain.json'

function Test-ShAvailable {
    $command = Get-Command sh -ErrorAction SilentlyContinue
    if (-not $command) { return $false }
    try {
        & $command.Source -c 'exit 0' *> $null
        return $LASTEXITCODE -eq 0
    } catch {
        return $false
    }
}

if (-not (Test-Path (Join-Path $Clone 'Cargo.toml'))) {
    throw "goose clone missing at $Clone; run scripts/build-goose.ps1 first"
}

# The tree under test must be the pinned upstream commit with the current
# patch chain applied. Testing a tree built from an older patch set reports
# green for changes that are no longer in patches/goose.
$buildScript = Join-Path $Root 'scripts\build-goose.ps1'
$buildText = [IO.File]::ReadAllText($buildScript, [Text.Encoding]::UTF8)
if ($buildText -notmatch '(?m)^\s*\$Commit\s*=\s*''([^'']+)''') {
    throw "could not read the pinned commit from $buildScript"
}
$pinnedCommit = $Matches[1]

$head = "$(git -C $Clone rev-parse HEAD)".Trim()
if ($LASTEXITCODE -ne 0 -or $head -ne $pinnedCommit) {
    throw "goose checkout at $Clone is at '$head', expected pinned commit $pinnedCommit; run scripts/build-goose.ps1 -SkipBuild -SkipCopy first"
}

if (-not (Test-Path -LiteralPath $ChainManifest)) {
    throw "patch chain record missing ($ChainManifest); run scripts/build-goose.ps1 -SkipBuild -SkipCopy to apply the current patches"
}
$chain = ([IO.File]::ReadAllText($ChainManifest, [Text.Encoding]::UTF8) | ConvertFrom-Json)
if ($chain.commit -ne $pinnedCommit) {
    throw "patch chain record was written for commit '$($chain.commit)', expected $pinnedCommit; run scripts/build-goose.ps1 -SkipBuild -SkipCopy first"
}
$recorded = @{}
foreach ($property in $chain.patches.PSObject.Properties) {
    $recorded[$property.Name] = $property.Value
}
$current = @{}
Get-ChildItem -LiteralPath $PatchDir -Filter '*.patch' | Sort-Object Name | ForEach-Object {
    $current[$_.Name] = (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash.ToLowerInvariant()
}
$drift = @()
foreach ($name in $current.Keys) {
    if (-not $recorded.ContainsKey($name)) {
        $drift += "$name (not part of the applied chain)"
    } elseif ($recorded[$name] -ne $current[$name]) {
        $drift += "$name (changed after the tree was built)"
    }
}
foreach ($name in $recorded.Keys) {
    if (-not $current.ContainsKey($name)) {
        $drift += "$name (removed from patches/goose)"
    }
}
if ($drift.Count -gt 0) {
    throw "the applied goose tree does not match the current patches/goose directory: $($drift -join ', '); run scripts/build-goose.ps1 -SkipBuild -SkipCopy first"
}

if ($env:OS -eq 'Windows_NT' -and -not (Test-ShAvailable)) {
    $shDirs = New-Object System.Collections.Generic.List[string]
    $git = Get-Command git -ErrorAction SilentlyContinue
    if ($git) {
        $gitRoot = Split-Path -Parent (Split-Path -Parent $git.Source)
        $shDirs.Add((Join-Path $gitRoot 'usr\bin'))
    }
    if ($env:ProgramFiles) { $shDirs.Add((Join-Path $env:ProgramFiles 'Git\usr\bin')) }
    if (${env:ProgramFiles(x86)}) { $shDirs.Add((Join-Path ${env:ProgramFiles(x86)} 'Git\usr\bin')) }
    if ($env:LOCALAPPDATA) { $shDirs.Add((Join-Path $env:LOCALAPPDATA 'Programs\Git\usr\bin')) }
    foreach ($dir in $shDirs) {
        if (Test-Path -LiteralPath (Join-Path $dir 'sh.exe')) {
            $env:PATH = "$dir;$env:PATH"
            if (Test-ShAvailable) {
                Write-Host "using Git for Windows sh: $dir"
                break
            }
        }
    }
    if (-not (Test-ShAvailable)) {
        throw 'goose hook tests require sh; install Git for Windows or add its usr\bin to PATH'
    }
}

$env:RUSTUP_TOOLCHAIN = 'stable'
$env:CARGO_HTTP_PROXY = ''
$env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'
$env:GOOSE_DISABLE_KEYRING = '1'
$env:AWS_LC_SYS_PREBUILT_NASM = '1'
# Local mock servers must bypass the Windows system proxy.
$env:NO_PROXY = '127.0.0.1,localhost,::1'
$env:no_proxy = $env:NO_PROXY

Push-Location $Clone
try {
    $Cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (-not (Test-Path $Cargo)) { $Cargo = 'cargo' }

    # Every filtered suite must actually run at least one test. A filter that
    # matches nothing still exits 0 under `cargo test`, so a stale or renamed
    # test would otherwise pass silently (audit P2-9).
    function Invoke-GooseTest {
        param(
            [Parameter(Mandatory = $true)][string]$Label,
            [Parameter(Mandatory = $true)][string]$Package,
            [string[]]$TestArgs = @()
        )
        # Cargo writes warnings to stderr; under ErrorActionPreference=Stop a
        # captured 2>&1 stream would turn them into terminating errors.
        $previousErrorAction = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            $output = & $Cargo test -p $Package --lib @TestArgs 2>&1
            $exitCode = $LASTEXITCODE
        } finally {
            $ErrorActionPreference = $previousErrorAction
        }
        $output | ForEach-Object { Write-Host "$_" }
        if ($exitCode -ne 0) { throw "$Label failed" }
        $passed = 0
        foreach ($line in $output) {
            if ("$line" -match 'test result: ok\. (\d+) passed') {
                $passed += [int]$Matches[1]
            }
        }
        if ($passed -lt 1) { throw "$Label matched no tests; update the filter or test name" }
    }

    $Features = 'acp-http,rustls-tls,system-keyring,bundled-mcp,scheduler,tree-sitter,platform-apps,chat-recall,code-mode'
    & $Cargo check -p goose-cli --no-default-features --features $Features
    if ($LASTEXITCODE -ne 0) { throw "goose-cli check with the release features failed" }

    Invoke-GooseTest -Label 'provider-types tests' -Package 'oi-kit-provider-types' -TestArgs @()
    Invoke-GooseTest -Label 'shell patch tests' -Package 'goose' -TestArgs @('--', 'developer::shell::tests')
    Invoke-GooseTest -Label 'edit patch tests' -Package 'goose' -TestArgs @('--', 'developer::edit::tests')
    Invoke-GooseTest -Label 'read section tests' -Package 'goose' -TestArgs @('--', 'developer::section::tests')
    Invoke-GooseTest -Label 'conversion patch tests' -Package 'goose' -TestArgs @('--', 'acp::server::tool_calls::conversion::tests')
    Invoke-GooseTest -Label 'tool call label language tests' -Package 'goose' -TestArgs @('--', 'tool_call_labels')
    Invoke-GooseTest -Label 'tool call label language capability tests' -Package 'goose' -TestArgs @('--', 'test_tool_call_label_language_capability')
    Invoke-GooseTest -Label 'tool capabilities tests' -Package 'goose' -TestArgs @('--', 'tool_capabilities::tests')
    Invoke-GooseTest -Label 'tool parse error escalation tests' -Package 'goose' -TestArgs @('--', 'ops_toolcalling::tests')
    Invoke-GooseTest -Label 'permission inspector tests' -Package 'goose' -TestArgs @('--', 'permission::permission_inspector')
    # Workspace trust: the decision unit tests plus every loader's "untrusted
    # workspace does not load project content" case. Pinned here so a dedupe of
    # 0052 cannot pass the gate while the filtering regressed.
    Invoke-GooseTest -Label 'workspace trust decision tests' -Package 'goose' -TestArgs @('--', 'workspace_trust::tests')
    Invoke-GooseTest -Label 'untrusted workspace filtering tests' -Package 'goose' -TestArgs @('--', 'untrusted')
    Invoke-GooseTest -Label 'provider reliability tests' -Package 'oi-kit-providers' -TestArgs @('--', 'declarative_retry_config_is_applied')
    Invoke-GooseTest -Label 'Claude settings hooks tests' -Package 'goose' -TestArgs @('--', 'claude_settings_hooks')
    Invoke-GooseTest -Label 'Claude settings merge tests' -Package 'goose' -TestArgs @('--', 'merges_project_and_local_claude_settings')
    Invoke-GooseTest -Label 'hook runtime tests' -Package 'goose' -TestArgs @('--', 'hooks::')
    Invoke-GooseTest -Label 'hook lifecycle tests' -Package 'goose' -TestArgs @('--', 'hooks_lifecycle')
    Invoke-GooseTest -Label 'frontmatter hook tests' -Package 'goose' -TestArgs @('--', 'frontmatter')
    Invoke-GooseTest -Label 'skill frontmatter execution tests' -Package 'oi-kit-agent' -TestArgs @('--', 'skills::operation::tests')
    Invoke-GooseTest -Label 'skill frontmatter capture tests' -Package 'goose' -TestArgs @('--', 'skills::tests::frontmatter_fields_are_kept_in_properties')
    Invoke-GooseTest -Label 'skill frontmatter write tests' -Package 'goose' -TestArgs @('--', 'skills::tests::writes_known_fields_at_top_level')
    Invoke-GooseTest -Label 'skill slash command visibility tests' -Package 'goose' -TestArgs @('--', 'skill_slash_command::tests')
    Invoke-GooseTest -Label 'agent memory tests' -Package 'goose' -TestArgs @('--', 'agent_memory')
    Invoke-GooseTest -Label 'skill tool policy tests' -Package 'goose' -TestArgs @('--', 'agents::skill_tool_policy')
    Invoke-GooseTest -Label 'skill model and effort tests' -Package 'goose' -TestArgs @('--', 'agents::skill_settings')
    Invoke-GooseTest -Label 'agent frontmatter tests' -Package 'goose' -TestArgs @('--', 'agent_frontmatter_fields_drive_recipe_and_policy')
    Invoke-GooseTest -Label 'agent skill preload tests' -Package 'goose' -TestArgs @('--', 'preloads_agent_skills_from_workspace')
    Invoke-GooseTest -Label 'post compact hook tests' -Package 'goose' -TestArgs @('--', 'post_compact_hook_fires_with_session_context')
    Invoke-GooseTest -Label 'message display hook tests' -Package 'goose' -TestArgs @('--', 'message_display_hook_carries_the_message')
    Invoke-GooseTest -Label 'post tool batch hook tests' -Package 'goose' -TestArgs @('--', 'post_tool_batch_hook_fires')
    Invoke-GooseTest -Label 'user prompt expansion hook tests' -Package 'goose' -TestArgs @('--', 'user_prompt_expansion_hook_fires')
    Invoke-GooseTest -Label 'instructions loaded hook tests' -Package 'goose' -TestArgs @('--', 'instructions_loaded_hook_fires_before_inference')
    Invoke-GooseTest -Label 'permission request hook tests' -Package 'goose' -TestArgs @('--', 'permission_request_hook_carries_the_tool')
    Invoke-GooseTest -Label 'elicitation hook tests' -Package 'goose' -TestArgs @('--', 'elicitation_hooks_fire')
    Invoke-GooseTest -Label 'subagent worktree tests' -Package 'goose' -TestArgs @('--', 'subagent_worktree')
    Invoke-GooseTest -Label 'forked skill agent tests' -Package 'goose' -TestArgs @('--', 'resolves_agent_definition_for_forked_skill')
    Invoke-GooseTest -Label 'agent name validation tests' -Package 'goose' -TestArgs @('--', 'rejects_invalid_and_unknown_agent_names')
    Invoke-GooseTest -Label 'forked skill tests' -Package 'oi-kit-agent' -TestArgs @('--', 'skills::operation::tests::detects_fork_context')
    Invoke-GooseTest -Label 'project skill containment tests' -Package 'goose' -TestArgs @('--', 'project_skill_sources_reject_symlinked_base')
    Invoke-GooseTest -Label 'skill layer tests' -Package 'goose' -TestArgs @('--', 'skill_layers_marks_shadowed_entries')
    Invoke-GooseTest -Label 'hook plain context tests' -Package 'goose' -TestArgs @('--', 'plain_stdout_is_context_for_prompt_and_session_start_only')
    if ($env:OS -ne 'Windows_NT') {
        Invoke-GooseTest -Label 'hook exit-zero tests' -Package 'goose' -TestArgs @('--', 'exit_zero_without_a_decision_allows_even_under_block')
    }

    if ($Full) {
        Invoke-GooseTest -Label 'full goose tests' -Package 'goose' -TestArgs @('--', '--skip', 'gcpauth', '--skip', 'command_auth', '--skip', 'claude_code')
    }
}
finally {
    Pop-Location
}

Write-Host "goose patch tests passed"
