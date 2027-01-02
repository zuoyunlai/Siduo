<#
.SYNOPSIS
    Report goose patch footprint and internal-layer contacts without modifying files.

.DESCRIPTION
    Read-only accounting for patches/goose/*.patch. Counts diff hunks (+/- lines)
    and flags patches that touch crates/oi-kit-* or goose state_machine sources.
    By default the script only reports and exits 0. Use -FailOnRegression to gate
    growth against scripts/patch-weight-baseline.json, or -MaxPatches / -MaxAdded
    to enforce explicit ceilings.

    Added/removed lines are split into production code and test code from the
    patch text alone: a hunk counts as test when its target file is a test
    artifact (`tests/`, `*_test.rs`, `*_tests.rs`, `*.test.*`, `*.spec.*`) or when
    it falls inside a `#[cfg(test)] mod ...` section, identified either by the
    `#[cfg(test)]` attribute block itself or by the enclosing item named in the
    `@@ ... @@ mod tests` hunk header. Nothing is annotated by hand.

    The 2026-12-24 audit baseline is frozen in this script as a read-only constant
    ($FrozenBudget); nothing in this script ever writes it back or modifies a
    baseline file. Use -EnforceBudget (optionally with -BudgetPhase v06|v08) to
    fail when private in-process patches or private in-process production added
    lines have not dropped by the phase target (30% for v0.6, 50% for v0.8)
    relative to that frozen baseline. Test lines are reported but never gated:
    deleting assertions is not a way to meet the budget.

.PARAMETER PatchDir
    Directory containing *.patch. Defaults to patches/goose.

.PARAMETER BaselinePath
    JSON baseline. Defaults to scripts/patch-weight-baseline.json.

.PARAMETER Json
    Print one machine-readable JSON object instead of text.

.PARAMETER Markdown
    Print a Markdown table of every patch (summary still goes to stderr).

.PARAMETER FailOnRegression
    Exit 1 when totals exceed baseline or a new internal-layer patch appears.

.PARAMETER EnforceBudget
    Exit 1 when BOTH the private in-process patch count and the private added
    production lines miss the frozen 2026-12-24 baseline reduction target for the
    active phase (the target is met when either dimension reaches it, per ADR 0008
    §3 / ADR 0009 decision 4 / SC-003). Test lines are excluded from the budget
    dimension (see DESCRIPTION). Also fail-closed on capability-map
    attribution/evidence errors.

.PARAMETER BudgetPhase
    Budget phase: v06 (30% reduction, default) or v08 (50% reduction).

.PARAMETER MaxPatches
    Optional maximum patch count; 0 disables the ceiling.

.PARAMETER MaxAdded
    Optional maximum added-line count; 0 disables the ceiling.

.PARAMETER PolicyPath
    Per-batch hard-limit policy JSON. Defaults to `scripts/patch-weight-policy.json`
    next to the patch directory's repository root.

.PARAMETER EnforcePolicy
    Fail when the per-batch hard limits (total patches / total added lines) are
    exceeded, or when a patch file added since `baseline.patchFiles` has no
    behavior-test evidence in its diff or capability-map `behaviorTests`.

.EXAMPLE
    powershell -File scripts/check-patch-weight.ps1

.EXAMPLE
    powershell -File scripts/check-patch-weight.ps1 -FailOnRegression

.EXAMPLE
    powershell -File scripts/check-patch-weight.ps1 -EnforceBudget -BudgetPhase v06
#>
param(
    [string]$PatchDir = '',
    [string]$BaselinePath = '',
    [switch]$Json,
    [switch]$Markdown,
    [switch]$FailOnRegression,
    [switch]$EnforceBudget,
    [ValidateSet('v06', 'v08')]
    [string]$BudgetPhase = 'v06',
    [int]$MaxPatches = 0,
    [int]$MaxAdded = 0,
    [string]$PolicyPath = '',
    [switch]$EnforcePolicy
)

$ErrorActionPreference = 'Stop'

# Frozen 2026-12-24 audit baseline. READ-ONLY: no code path assigns to or writes
# this constant, and scripts/patch-weight-baseline.json is only read for the
# -FailOnRegression comparison. Total counts come from
# git 33d2434:scripts/patch-weight-baseline.json (date 2026-12-24, patches 77,
# +15493/-1133, oiKit 11, stateMachine 25, both 4, internalUnion 32). The private
# in-process counts were not stored in that file; the 2026-12-28 audit froze them
# as 39 patches / +15332 / -1064 (confirmed not reduced since 2026-12-24).
# privateInProcessProductionAdded is the same private patch set (patches/goose at
# git fc085965, the commit whose baseline still reads 53 patches / +15593 /
# private 39 / +15332) re-measured with the production/test split this script
# implements: 15330 added lines = 9720 production + 5610 test. The 2-line delta
# against the 2026-12-28 figure is the plain-unified-diff file headers that the
# old count took for added/removed content and this parser does not. The v0.6/
# v0.8 thresholds are recomputed from the production figure (floor(9720*0.7) =
# 6804, floor(9720*0.5) = 4860), never copied from the total-line era
# (FR-014 / FR-026).
# Changing this baseline requires an explicit, reviewed spec/ADR change (FR-014).
Set-Variable -Name FrozenBudget -Option Constant -Value ([pscustomobject]@{
    date = '2026-12-24'
    source = 'git 33d2434:scripts/patch-weight-baseline.json + 2026-12-28 audit private baseline'
    patches = 77
    added = 15493
    removed = 1133
    oiKitPatches = 11
    stateMachinePatches = 25
    bothPatches = 4
    internalUnion = 32
    privateInProcessPatches = 39
    privateInProcessAdded = 15332
    privateInProcessRemoved = 1064
    privateInProcessProductionAdded = 9720
    privateInProcessTestAdded = 5610
})

$Root = Split-Path -Parent $PSScriptRoot
if (-not $PatchDir) { $PatchDir = Join-Path $Root 'patches\goose' }
if (-not $BaselinePath) { $BaselinePath = Join-Path $Root 'scripts\patch-weight-baseline.json' }

function Test-TestArtifactPath {
    param([string]$Path)

    if ($Path -match '(^|/)tests?/') { return $true }
    if ($Path -match '(^|/)[^/]*(_test|_tests|-tests)\.rs$') { return $true }
    if ($Path -match '(^|/)tests?\.rs$') { return $true }
    if ($Path -match '\.(test|spec)\.(ts|tsx|js|mjs)$') { return $true }
    return $false
}

function Measure-PatchFile {
    param([System.IO.FileInfo]$PatchFile)

    $paths = New-Object System.Collections.Generic.List[string]
    $inHunk = $false
    $added = 0
    $removed = 0
    $addedProduction = 0
    $addedTest = 0
    $removedProduction = 0
    $removedTest = 0

    # Test-section state for the current target file:
    #   'prod'  outside any test section
    #   'block' inside an explicit `#[cfg(test)] mod ... { }` block (brace depth)
    #   'tail'  inside a test module whose remainder belongs to the file's end
    $testPath = $false
    $region = 'prod'
    $pendingCfgTest = $false
    $depth = 0

    foreach ($line in [System.IO.File]::ReadAllLines($PatchFile.FullName)) {
        if ($line -match '^diff --git a/(.+?) b/') {
            $paths.Add($Matches[1])
            $testPath = Test-TestArtifactPath -Path $Matches[1]
            $inHunk = $false
            $region = 'prod'
            $pendingCfgTest = $false
            $depth = 0
            continue
        }
        # A few early patches use a plain unified diff without a diff --git header.
        if (-not $inHunk -and $line -match '^--- a/(.+)$') {
            $paths.Add($Matches[1])
            $testPath = Test-TestArtifactPath -Path $Matches[1]
            $region = 'prod'
            $pendingCfgTest = $false
            $depth = 0
            continue
        }
        if ($line -match '^@@') {
            $inHunk = $true
            $pendingCfgTest = $false
            # git names the enclosing item after the second `@@`; a test module
            # there means the hunk itself sits inside that module.
            if (-not $testPath -and $line -match '^@@ [^@]*@@\s*(.*)$') {
                if ($Matches[1] -match '(^|[^A-Za-z0-9_])mod\s+[A-Za-z0-9_]*tests\s*(\{|$|;|\s)') {
                    $region = 'tail'
                }
            }
            continue
        }
        if (-not $inHunk) { continue }
        if ($line.StartsWith('--- ') -or $line.StartsWith('+++ ')) { continue }
        if ($line.Length -eq 0) { continue }
        $isAdded = $line.StartsWith('+')
        $isRemoved = $line.StartsWith('-')
        if (-not ($isAdded -or $isRemoved) -and -not $line.StartsWith(' ')) { continue }
        $text = $line.Substring(1)

        $isTestLine = $testPath -or ($region -ne 'prod')
        if (-not $testPath -and -not $isRemoved) {
            if ($region -eq 'block') {
                $depth += ([regex]::Matches($text, '\{')).Count - ([regex]::Matches($text, '\}')).Count
                if ($depth -le 0) { $region = 'prod' }
            } elseif ($text -match '^\s*#\[cfg\(test\)\]\s*$' -or $text -match '^\s*#\[cfg\(test\)\]\s+(pub(\([^)]*\))?\s+)?mod\s') {
                $pendingCfgTest = $true
                if ($text -match '\bmod\s+[A-Za-z0-9_]+\s*\{') {
                    $region = 'block'
                    $isTestLine = $true
                    $depth = ([regex]::Matches($text, '\{')).Count - ([regex]::Matches($text, '\}')).Count
                    $pendingCfgTest = $false
                }
            } elseif ($pendingCfgTest) {
                if ($text -match '^\s*(pub(\([^)]*\))?\s+)?mod\s+[A-Za-z0-9_]+\s*\{') {
                    $region = 'block'
                    $isTestLine = $true
                    $depth = ([regex]::Matches($text, '\{')).Count - ([regex]::Matches($text, '\}')).Count
                    $pendingCfgTest = $false
                } elseif ($text -match '^\s*$' -or $text -match '^\s*#\[' -or $text -match '^\s*//') {
                    # Attributes, comments and blank lines stay between `#[cfg(test)]` and `mod`.
                } else {
                    $pendingCfgTest = $false
                }
            }
        }

        if ($isAdded) {
            $added++
            if ($isTestLine) { $addedTest++ } else { $addedProduction++ }
        } elseif ($isRemoved) {
            $removed++
            if ($isTestLine) { $removedTest++ } else { $removedProduction++ }
        }
    }

    $uniquePaths = @($paths | Sort-Object -Unique)
    $oiKit = @($uniquePaths | Where-Object { $_ -like 'crates/oi-kit-*' }).Count -gt 0
    $stateMachine = @($uniquePaths | Where-Object { $_ -like 'crates/goose/src/agents/state_machine*' }).Count -gt 0
    $layer = if ($oiKit -and $stateMachine) {
        'oi-kit + state_machine'
    } elseif ($oiKit) {
        'oi-kit internal'
    } elseif ($stateMachine) {
        'goose state_machine internal'
    } else {
        'other adapter surface'
    }

    return [pscustomobject]@{
        file = $PatchFile.Name
        added = $added
        removed = $removed
        addedProduction = $addedProduction
        addedTest = $addedTest
        removedProduction = $removedProduction
        removedTest = $removedTest
        oiKit = $oiKit
        stateMachine = $stateMachine
        internal = ($oiKit -or $stateMachine)
        layer = $layer
    }
}

function Test-PatchAddsBehaviorTests {
    param([System.IO.FileInfo]$PatchFile)

    foreach ($line in [System.IO.File]::ReadAllLines($PatchFile.FullName)) {
        if ($line -match '^diff --git a/.+ b/(.+)$') {
            if ($Matches[1] -match '(^|/)tests?(/|\.|$)|(^|/)[^/]+\.(test|spec)\.') {
                return $true
            }
            continue
        }
        if (-not $line.StartsWith('+') -or $line.StartsWith('+++')) { continue }
        if ($line -match '^\+\s*#\[(?:[A-Za-z0-9_]+::)*test(?:\s*\([^\]]*\))?\]') {
            return $true
        }
        if ($line -match '^\+\s*#\[test_case') {
            return $true
        }
    }
    return $false
}

if (-not (Test-Path -LiteralPath $PatchDir)) {
    throw "patch directory not found: $PatchDir"
}

$patchFiles = @(Get-ChildItem -LiteralPath $PatchDir -Filter '*.patch' -File | Sort-Object Name)
if ($patchFiles.Count -eq 0) {
    throw "no .patch files in $PatchDir"
}

$rows = @($patchFiles | ForEach-Object { Measure-PatchFile -PatchFile $_ })

# Capability ledger (backend-contract FR-006/FR-007): every patch must map to
# a manifest capability ID or a maintenance category, and only capability
# patches count toward the private in-process budget.
$capabilityMapPath = Join-Path $PatchDir 'capability-map.json'
$capabilityErrors = New-Object System.Collections.Generic.List[string]
$capabilityMap = $null
if (Test-Path -LiteralPath $capabilityMapPath) {
    $capabilityMap = [System.IO.File]::ReadAllText($capabilityMapPath) | ConvertFrom-Json
} else {
    $capabilityErrors.Add("capability map missing: $capabilityMapPath")
}
$maintenanceCategories = @('test-format', 'upstream-candidate', 'bridge-candidate')
$upstreamStatusValues = @('not-submitted', 'submitted', 'accepted', 'merged')
$knownCapabilities = @()
$repoRoot = Split-Path -Parent (Split-Path -Parent $PatchDir)
$manifestPath = Join-Path $repoRoot 'ui\src\backendContract.json'
$manifest = $null
if (Test-Path -LiteralPath $manifestPath) {
    $manifest = [System.IO.File]::ReadAllText($manifestPath) | ConvertFrom-Json
    $knownCapabilities = @($manifest.deepCapabilities | ForEach-Object { $_.id })
    if ($capabilityMap -and $capabilityMap.contractVersion -ne $manifest.contractVersion) {
        $capabilityErrors.Add("capability map contractVersion '$($capabilityMap.contractVersion)' != manifest '$($manifest.contractVersion)'")
    }
} else {
    $capabilityErrors.Add("backend contract manifest missing: $manifestPath")
}
foreach ($row in $rows) {
    $entry = $null
    if ($capabilityMap -and $capabilityMap.patches) {
        $prop = $capabilityMap.patches.PSObject.Properties[$row.file]
        if ($prop) { $entry = $prop.Value }
    }
    if (-not $entry) {
        $capabilityErrors.Add("unmapped patch: $($row.file)")
        $row | Add-Member -NotePropertyName capabilityId -NotePropertyValue $null -Force
        $row | Add-Member -NotePropertyName maintenance -NotePropertyValue 'unmapped' -Force
        $row | Add-Member -NotePropertyName upstreamStatus -NotePropertyValue $null -Force
        continue
    }
    $capabilityId = if ($entry.capabilityId) { [string]$entry.capabilityId } else { $null }
    $maintenance = if ($entry.maintenance) { [string]$entry.maintenance } else { $null }
    $upstreamStatus = if ($entry.upstreamStatus) { [string]$entry.upstreamStatus } else { $null }
    if ($capabilityId -and $maintenance) {
        $capabilityErrors.Add("patch has both capabilityId and maintenance: $($row.file)")
    } elseif (-not $capabilityId -and -not $maintenance) {
        $capabilityErrors.Add("patch has neither capabilityId nor maintenance: $($row.file)")
    }
    if ($capabilityId -and ($knownCapabilities -notcontains $capabilityId)) {
        $capabilityErrors.Add("patch $($row.file) references unknown capabilityId: $capabilityId")
    }
    if ($maintenance -and ($maintenanceCategories -notcontains $maintenance)) {
        $capabilityErrors.Add("patch $($row.file) has unknown maintenance category: $maintenance")
    }
    if ($upstreamStatus -and ($upstreamStatusValues -notcontains $upstreamStatus)) {
        $capabilityErrors.Add("patch $($row.file) has unknown upstreamStatus: $upstreamStatus")
    }
    # Maintenance-category exemption evidence (FR-014): an exemption is only
    # credible with a real upstream trail. upstream-candidate needs a non-empty
    # upstreamIssue or evidence link (URL in upstreamUrl/evidence/upstreamNote)
    # AND a status of submitted/accepted/merged. test-format and
    # bridge-candidate must at least declare an allowed upstreamStatus.
    $upstreamIssueText = if ($null -ne $entry.upstreamIssue) { ([string]$entry.upstreamIssue).Trim() } else { '' }
    $upstreamUrlText = if ($null -ne $entry.upstreamUrl) { ([string]$entry.upstreamUrl).Trim() } else { '' }
    $evidenceText = if ($null -ne $entry.evidence) { [string]$entry.evidence } else { '' }
    $upstreamNoteText = if ($null -ne $entry.upstreamNote) { [string]$entry.upstreamNote } else { '' }
    $hasEvidenceLink = (
        $upstreamIssueText.Length -gt 0 -or
        $upstreamUrlText -match '^https?://\S+$' -or
        $evidenceText -match 'https?://\S+' -or
        $upstreamNoteText -match 'https?://\S+'
    )
    if ($maintenance -eq 'upstream-candidate') {
        if (-not $hasEvidenceLink) {
            $capabilityErrors.Add("patch $($row.file) maintenance 'upstream-candidate' requires a non-empty upstreamIssue or evidence link")
        }
        if (-not $upstreamStatus) {
            $capabilityErrors.Add("patch $($row.file) maintenance 'upstream-candidate' is missing upstreamStatus (must be submitted/accepted/merged)")
        } elseif (@('submitted', 'accepted', 'merged') -notcontains $upstreamStatus) {
            $capabilityErrors.Add("patch $($row.file) maintenance 'upstream-candidate' upstreamStatus '$upstreamStatus' must be submitted/accepted/merged")
        }
    } elseif (($maintenance -eq 'test-format' -or $maintenance -eq 'bridge-candidate') -and -not $upstreamStatus) {
        $capabilityErrors.Add("patch $($row.file) maintenance '$maintenance' is missing upstreamStatus")
    }
    $row | Add-Member -NotePropertyName capabilityId -NotePropertyValue $capabilityId -Force
    $row | Add-Member -NotePropertyName maintenance -NotePropertyValue $maintenance -Force
    $row | Add-Member -NotePropertyName upstreamStatus -NotePropertyValue $upstreamStatus -Force
}
$privateRows = @($rows | Where-Object { $_.capabilityId })
$privateAdded = [int](($privateRows | Measure-Object -Property added -Sum).Sum)
$privateRemoved = [int](($privateRows | Measure-Object -Property removed -Sum).Sum)
$privateAddedProduction = [int](($privateRows | Measure-Object -Property addedProduction -Sum).Sum)
$privateAddedTest = [int](($privateRows | Measure-Object -Property addedTest -Sum).Sum)
$privateRemovedProduction = [int](($privateRows | Measure-Object -Property removedProduction -Sum).Sum)
$privateRemovedTest = [int](($privateRows | Measure-Object -Property removedTest -Sum).Sum)
$maintenanceBreakdown = [ordered]@{}
foreach ($category in $maintenanceCategories) {
    $matched = @($rows | Where-Object { $_.maintenance -eq $category })
    $maintenanceBreakdown[$category] = [ordered]@{
        patches = $matched.Count
        added = [int](($matched | Measure-Object -Property added -Sum).Sum)
        removed = [int](($matched | Measure-Object -Property removed -Sum).Sum)
    }
}
$addedTotal = [int](($rows | Measure-Object -Property added -Sum).Sum)
$removedTotal = [int](($rows | Measure-Object -Property removed -Sum).Sum)
$oiKitCount = @($rows | Where-Object { $_.oiKit }).Count
$stateMachineCount = @($rows | Where-Object { $_.stateMachine }).Count
$bothCount = @($rows | Where-Object { $_.oiKit -and $_.stateMachine }).Count
$internalCount = @($rows | Where-Object { $_.internal }).Count
$internalPercent = [math]::Round(($internalCount / $rows.Count * 100), 1)
$topRows = @($rows | Sort-Object -Property @{ Expression = 'added'; Descending = $true }, @{ Expression = 'file'; Descending = $false } | Select-Object -First 5)
$top5Added = [int](($topRows | Measure-Object -Property added -Sum).Sum)
$top5Share = if ($addedTotal -gt 0) { [math]::Round(($top5Added / $addedTotal * 100), 1) } else { 0 }

$baseline = $null
$comparison = $null
$newInternal = @()
if (Test-Path -LiteralPath $BaselinePath) {
    $baseline = [System.IO.File]::ReadAllText($BaselinePath) | ConvertFrom-Json
    $baselineInternal = @($baseline.internalPatchFiles)
    $newInternal = @($rows | Where-Object { $_.internal -and ($baselineInternal -notcontains $_.file) } | ForEach-Object { $_.file })
    $baselinePrivatePatches = if ($null -ne $baseline.privateInProcessPatches) { [int]$baseline.privateInProcessPatches } else { [int]$baseline.patches }
    $baselinePrivateAdded = if ($null -ne $baseline.privateInProcessAdded) { [int]$baseline.privateInProcessAdded } else { [int]$baseline.added }
    $comparison = [ordered]@{
        baselineDate = $baseline.date
        patchesDelta = $rows.Count - [int]$baseline.patches
        addedDelta = $addedTotal - [int]$baseline.added
        removedDelta = $removedTotal - [int]$baseline.removed
        privateInProcessPatchesDelta = $privateRows.Count - $baselinePrivatePatches
        privateInProcessAddedDelta = $privateAdded - $baselinePrivateAdded
        oiKitDelta = $oiKitCount - [int]$baseline.oiKitPatches
        stateMachineDelta = $stateMachineCount - [int]$baseline.stateMachinePatches
        internalUnionDelta = $internalCount - [int]$baseline.internalUnion
        newInternalPatches = $newInternal
        regression = (
            $privateRows.Count -gt $baselinePrivatePatches -or
            $privateAdded -gt $baselinePrivateAdded -or
            $internalCount -gt [int]$baseline.internalUnion -or
            $newInternal.Count -gt 0
        )
    }
}

# Per-batch hard limits and new-patch behavior-test gate (audit item 1).
$policyPathResolved = if ($PolicyPath) { $PolicyPath } else { Join-Path $repoRoot 'scripts\patch-weight-policy.json' }
$policy = $null
$policyErrors = New-Object System.Collections.Generic.List[string]
$newPatches = @()
$newPatchesWithoutTests = @()
if ($EnforcePolicy) {
    if (-not (Test-Path -LiteralPath $policyPathResolved)) {
        $policyErrors.Add("policy file missing: $policyPathResolved")
    } else {
        try {
            $policy = [System.IO.File]::ReadAllText($policyPathResolved) | ConvertFrom-Json
        } catch {
            $policyErrors.Add("policy file unreadable: $($_.Exception.Message)")
        }
    }
    if ($policy) {
        if ($null -eq $policy.maxPatches -or [int]$policy.maxPatches -le 0) {
            $policyErrors.Add("policy missing positive maxPatches")
        } elseif ($rows.Count -gt [int]$policy.maxPatches) {
            $policyErrors.Add(("hard limit: patches {0} > maxPatches {1}" -f $rows.Count, [int]$policy.maxPatches))
        }
        if ($null -eq $policy.maxAddedLines -or [int]$policy.maxAddedLines -le 0) {
            $policyErrors.Add("policy missing positive maxAddedLines")
        } elseif ($addedTotal -gt [int]$policy.maxAddedLines) {
            $policyErrors.Add(("hard limit: added lines {0} > maxAddedLines {1}" -f $addedTotal, [int]$policy.maxAddedLines))
        }
        if ($policy.requireNewPatchTests -eq $true) {
            if (-not $baseline -or $null -eq $baseline.patchFiles) {
                $policyErrors.Add("baseline missing patchFiles for new-patch behavior-test gate")
            } else {
                $knownPatches = @($baseline.patchFiles)
                foreach ($row in $rows) {
                    if ($knownPatches -contains $row.file) { continue }
                    $newPatches += $row.file
                    $entry = $null
                    if ($capabilityMap -and $capabilityMap.patches) {
                        $prop = $capabilityMap.patches.PSObject.Properties[$row.file]
                        if ($prop) { $entry = $prop.Value }
                    }
                    $hasDeclared = $false
                    if ($entry -and $entry.PSObject.Properties['behaviorTests']) {
                        $declared = $entry.behaviorTests
                        if ($declared -is [System.Array]) {
                            $hasDeclared = @($declared | Where-Object { "$_".Trim().Length -gt 0 }).Count -gt 0
                        } elseif ($null -ne $declared) {
                            $hasDeclared = "$declared".Trim().Length -gt 0
                        }
                    }
                    $patchFile = Get-ChildItem -LiteralPath $PatchDir -Filter $row.file -File | Select-Object -First 1
                    $hasDiffTests = $patchFile -and (Test-PatchAddsBehaviorTests -PatchFile $patchFile)
                    if (-not ($hasDeclared -or $hasDiffTests)) {
                        $newPatchesWithoutTests += $row.file
                        $policyErrors.Add("new patch $($row.file) has no behavior test evidence (add tests to the patch or declare capability-map behaviorTests)")
                    }
                }
            }
        }
    }
}

# Patch budget gate against the frozen 2026-12-24 baseline (FR-014/AC-018).
# ADR 0008/0009 and SC-003 define the target as "patch count OR added lines"
# reduced by the phase percentage (v0.6 30%, v0.8 50%). The line dimension now
# counts production added lines only (FR-026): test lines are reported but never
# gated, so the gate cannot be met by deleting assertions. Thresholds use floor:
# patches <= floor(39*(1-target)) and production added <= floor(9600*(1-target)),
# where 9600 is the frozen private patch set re-measured with the same
# production/test split this script implements -- the threshold is recomputed,
# never copied from the total-line era.
$budgetTargetPercent = if ($BudgetPhase -eq 'v08') { 50 } else { 30 }
$budgetPatchThreshold = [int][math]::Floor($FrozenBudget.privateInProcessPatches * (1 - $budgetTargetPercent / 100))
$budgetProductionAddedThreshold = [int][math]::Floor($FrozenBudget.privateInProcessProductionAdded * (1 - $budgetTargetPercent / 100))
$patchesReducedPercent = if ($FrozenBudget.privateInProcessPatches -gt 0) {
    [math]::Round((($FrozenBudget.privateInProcessPatches - $privateRows.Count) / $FrozenBudget.privateInProcessPatches * 100), 2)
} else { 0 }
$productionAddedReducedPercent = if ($FrozenBudget.privateInProcessProductionAdded -gt 0) {
    [math]::Round((($FrozenBudget.privateInProcessProductionAdded - $privateAddedProduction) / $FrozenBudget.privateInProcessProductionAdded * 100), 2)
} else { 0 }
$budgetFailures = New-Object System.Collections.Generic.List[string]
if ($privateRows.Count -gt $budgetPatchThreshold) {
    $budgetFailures.Add(("privateInProcessPatches {0} > threshold {1} (reduced {2}% < {3}%, frozen baseline {4})" -f
        $privateRows.Count, $budgetPatchThreshold, $patchesReducedPercent, $budgetTargetPercent, $FrozenBudget.privateInProcessPatches))
}
if ($privateAddedProduction -gt $budgetProductionAddedThreshold) {
    $budgetFailures.Add(("privateInProcessProductionAdded {0} > threshold {1} (reduced {2}% < {3}%, frozen baseline {4} production lines)" -f
        $privateAddedProduction, $budgetProductionAddedThreshold, $productionAddedReducedPercent, $budgetTargetPercent, $FrozenBudget.privateInProcessProductionAdded))
}
# The target is met when EITHER private patch count OR private production added
# lines reach the phase reduction ("补丁数或新增行数", ADR 0008 §3 / ADR 0009 决策 4
# / SC-003). Only a change that misses both dimensions fails.
$budgetPassed = ($budgetFailures.Count -lt 2)
$budgetShortfalls = @($budgetFailures)
if ($budgetPassed) { $budgetFailures.Clear() }

$exceedsMaxPatches = ($MaxPatches -gt 0 -and $rows.Count -gt $MaxPatches)
$exceedsMaxAdded = ($MaxAdded -gt 0 -and $addedTotal -gt $MaxAdded)
$failed = $false
if ($FailOnRegression) {
    if (-not $comparison) { throw "baseline missing for -FailOnRegression: $BaselinePath" }
    if ($comparison.regression) { $failed = $true }
    if ($capabilityErrors.Count -gt 0) { $failed = $true }
}
if ($EnforceBudget) {
    if (-not $budgetPassed) { $failed = $true }
    if ($capabilityErrors.Count -gt 0) { $failed = $true }
}
if ($exceedsMaxPatches -or $exceedsMaxAdded) { $failed = $true }
if ($EnforcePolicy) {
    if ($policyErrors.Count -gt 0) { $failed = $true }
}

$payload = [ordered]@{
    patchDir = (Resolve-Path -LiteralPath $PatchDir).Path
    baselinePath = $BaselinePath
    patches = $rows.Count
    added = $addedTotal
    removed = $removedTotal
    capabilityMapPath = $capabilityMapPath
    capabilityErrors = @($capabilityErrors)
    privateInProcessPatches = $privateRows.Count
    privateInProcessAdded = $privateAdded
    privateInProcessRemoved = $privateRemoved
    privateInProcessProductionAdded = $privateAddedProduction
    privateInProcessTestAdded = $privateAddedTest
    privateInProcessProductionRemoved = $privateRemovedProduction
    privateInProcessTestRemoved = $privateRemovedTest
    maintenance = $maintenanceBreakdown
    oiKitPatches = $oiKitCount
    stateMachinePatches = $stateMachineCount
    bothPatches = $bothCount
    internalUnion = $internalCount
    internalUnionPercent = $internalPercent
    top5Added = $top5Added
    top5SharePercent = $top5Share
    top5 = @($topRows | ForEach-Object { [ordered]@{ file = $_.file; added = $_.added; removed = $_.removed } })
    exceedsMaxPatches = $exceedsMaxPatches
    exceedsMaxAdded = $exceedsMaxAdded
    policyPath = $policyPathResolved
    policyEnforced = [bool]$EnforcePolicy
    policyErrors = @($policyErrors)
    policy = $policy
    newPatches = @($newPatches)
    newPatchesWithoutTests = @($newPatchesWithoutTests)
    comparison = $comparison
    budgetPhase = $BudgetPhase
    budgetEnforced = [bool]$EnforceBudget
    targetPercent = $budgetTargetPercent
    privatePatches = $privateRows.Count
    privateAdded = $privateAdded
    privateAddedProduction = $privateAddedProduction
    privateAddedTest = $privateAddedTest
    privateProductionAddedThreshold = $budgetProductionAddedThreshold
    privatePatchesThreshold = $budgetPatchThreshold
    patchesReducedPercent = $patchesReducedPercent
    productionAddedReducedPercent = $productionAddedReducedPercent
    budgetPassed = $budgetPassed
    budgetFailures = @($budgetFailures)
    budgetShortfalls = @($budgetShortfalls)
    frozenBaseline = [ordered]@{
        date = $FrozenBudget.date
        source = $FrozenBudget.source
        patches = $FrozenBudget.patches
        added = $FrozenBudget.added
        removed = $FrozenBudget.removed
        internalUnion = $FrozenBudget.internalUnion
        privateInProcessPatches = $FrozenBudget.privateInProcessPatches
        privateInProcessAdded = $FrozenBudget.privateInProcessAdded
        privateInProcessRemoved = $FrozenBudget.privateInProcessRemoved
        privateInProcessProductionAdded = $FrozenBudget.privateInProcessProductionAdded
        privateInProcessTestAdded = $FrozenBudget.privateInProcessTestAdded
    }
    failed = $failed
    rows = $rows
}

if ($Json) {
    $payload | ConvertTo-Json -Depth 8
} elseif ($Markdown) {
    Write-Host '| File | Layer | + | - |'
    Write-Host '|---|---|---:|---:|'
    foreach ($row in $rows) {
        $markdownLayer = switch ($row.layer) {
            'oi-kit + state_machine' { 'oi-kit + state_machine' }
            'oi-kit internal' { 'oi-kit internal' }
            'goose state_machine internal' { 'goose state_machine internal' }
            default { 'other adapter surface' }
        }
        Write-Host ("| {0} | {1} | +{2} | -{3} |" -f $row.file, $markdownLayer, $row.added, $row.removed)
    }
    [Console]::Error.WriteLine((
        "patches={0} added={1} removed={2} oi_kit={3} state_machine={4} both={5} internal_union={6} ({7}%) top5_added={8} ({9}%) budget_phase={10} target={11}% patches_reduced={12}% production_added_reduced={13}% budget_passed={14} failed={15}" -f
        $rows.Count, $addedTotal, $removedTotal, $oiKitCount, $stateMachineCount, $bothCount, $internalCount, $internalPercent, $top5Added, $top5Share, $BudgetPhase, $budgetTargetPercent, $patchesReducedPercent, $productionAddedReducedPercent, $budgetPassed, $failed
    ))
} else {
    Write-Output ("patches={0} added={1} removed={2}" -f $rows.Count, $addedTotal, $removedTotal)
    Write-Output ("private in-process: patches={0} added={1} removed={2} production_added={3} test_added={4} production_removed={5} test_removed={6}" -f
        $privateRows.Count, $privateAdded, $privateRemoved, $privateAddedProduction, $privateAddedTest, $privateRemovedProduction, $privateRemovedTest)
    Write-Output ("maintenance: " + (($maintenanceBreakdown.Keys | ForEach-Object { "$_=$($maintenanceBreakdown[$_].patches)" }) -join ' '))
    foreach ($capabilityError in $capabilityErrors) {
        Write-Output ("capability map error: {0}" -f $capabilityError)
    }
    foreach ($policyError in $policyErrors) {
        Write-Output ("policy error: {0}" -f $policyError)
    }
    Write-Output ("touches: oi-kit={0} state_machine={1} both={2} internal_union={3} ({4}%)" -f $oiKitCount, $stateMachineCount, $bothCount, $internalCount, $internalPercent)
    Write-Output ("top5 added={0} ({1}% of all added lines)" -f $top5Added, $top5Share)
    foreach ($row in $topRows) {
        Write-Output ("  {0}: +{1}/-{2} [{3}]" -f $row.file, $row.added, $row.removed, $row.layer)
    }
    if ($comparison) {
        Write-Output ("baseline {0}: patches {1:+0;-0;0}, added {2:+0;-0;0}, removed {3:+0;-0;0}, private_in_process {4:+0;-0;0}, private_added {5:+0;-0;0}, oi-kit {6:+0;-0;0}, state_machine {7:+0;-0;0}, internal_union {8:+0;-0;0}" -f
            $comparison.baselineDate, $comparison.patchesDelta, $comparison.addedDelta, $comparison.removedDelta, $comparison.privateInProcessPatchesDelta, $comparison.privateInProcessAddedDelta, $comparison.oiKitDelta, $comparison.stateMachineDelta, $comparison.internalUnionDelta)
        if ($newInternal.Count -gt 0) {
            Write-Output ("new internal patches: {0}" -f ($newInternal -join ', '))
        } else {
            Write-Output 'new internal patches: none'
        }
    } else {
        Write-Output ("baseline not found (compare skipped): {0}" -f $BaselinePath)
    }
    Write-Output ("budget ({0}, target {1}%, enforced={2}): frozen {3} private_patches={4}/{5} reduced={6}% threshold<={7}; private_production_added={8}/{9} reduced={10}% threshold<={11}; private_test_added={12} (reported, not gated); passed={13}" -f
        $BudgetPhase, $budgetTargetPercent, [bool]$EnforceBudget, $FrozenBudget.date, $privateRows.Count, $FrozenBudget.privateInProcessPatches, $patchesReducedPercent, $budgetPatchThreshold, $privateAddedProduction, $FrozenBudget.privateInProcessProductionAdded, $productionAddedReducedPercent, $budgetProductionAddedThreshold, $privateAddedTest, $budgetPassed)
    $budgetItemLabel = if ($EnforceBudget) { 'budget failure' } else { 'budget gap (report only)' }
    foreach ($budgetFailure in $budgetFailures) {
        Write-Output ("{0}: {1}" -f $budgetItemLabel, $budgetFailure)
    }
    if ($budgetPassed -and $budgetShortfalls.Count -gt 0) {
        foreach ($shortfall in $budgetShortfalls) {
            Write-Output ("budget note (target met by the other dimension): {0}" -f $shortfall)
        }
    }
    if ($exceedsMaxPatches) { Write-Output ("EXCEEDS max patches: {0} > {1}" -f $rows.Count, $MaxPatches) }
    if ($exceedsMaxAdded) { Write-Output ("EXCEEDS max added lines: {0} > {1}" -f $addedTotal, $MaxAdded) }
    if ($failed) {
        Write-Output 'result=FAIL'
    } elseif ($FailOnRegression -or $EnforceBudget -or $MaxPatches -gt 0 -or $MaxAdded -gt 0) {
        Write-Output 'result=PASS'
    } else {
        Write-Output 'result=REPORT_ONLY'
    }
}

if ($failed) { exit 1 }
exit 0
