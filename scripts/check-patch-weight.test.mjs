// Regression tests for scripts/check-patch-weight.ps1 (FR-014 / AC-018).
// Runs the real PowerShell script against the repo and against synthetic
// fixtures (temporary patch dirs) to prove the frozen budget gate and the
// maintenance-category evidence checks fail closed.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, '..');
const script = join(repoRoot, 'scripts', 'check-patch-weight.ps1');
const baselinePath = join(repoRoot, 'scripts', 'patch-weight-baseline.json');

function runScript(args, cwd = repoRoot) {
  const result = spawnSync(
    'powershell',
    ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script, ...args],
    { cwd, encoding: 'utf8' }
  );
  if (result.error) throw result.error;
  return {
    status: result.status,
    stdout: result.stdout ?? '',
    stderr: result.stderr ?? ''
  };
}

function parseJsonRun(args) {
  const run = runScript(args);
  const text = run.stdout.trim();
  assert.ok(text.startsWith('{'), `expected JSON on stdout, got:\n${run.stdout}\n${run.stderr}`);
  return { ...run, json: JSON.parse(text) };
}

function sha256(path) {
  return createHash('sha256').update(readFileSync(path)).digest('hex');
}

function makeFixture({ count, addedLines = 100, entries, baseline, policy, knownPatches } = {}) {
  const root = mkdtempSync(join(tmpdir(), 'siduo-patch-weight-'));
  const patchDir = join(root, 'patches', 'goose');
  mkdirSync(patchDir, { recursive: true });
  mkdirSync(join(root, 'ui', 'src'), { recursive: true });
  writeFileSync(
    join(root, 'ui', 'src', 'backendContract.json'),
    JSON.stringify({ contractVersion: '1.0.0', deepCapabilities: [{ id: 'cap-a' }] })
  );

  const patches = {};
  for (let i = 0; i < count; i++) {
    const name = `${String(i + 1).padStart(4, '0')}-fixture.patch`;
    const lines = [
      'diff --git a/src/a.rs b/src/a.rs',
      '--- a/src/a.rs',
      '+++ b/src/a.rs',
      `@@ -0,0 +1,${addedLines} @@`,
      ...Array.from({ length: addedLines }, () => '+line')
    ];
    writeFileSync(join(patchDir, name), `${lines.join('\n')}\n`);
    patches[name] = { capabilityId: 'cap-a', maintenance: null, upstreamStatus: 'not-submitted' };
  }
  for (const [name, entry] of Object.entries(entries ?? {})) {
    patches[name] = entry;
  }

  writeFileSync(
    join(patchDir, 'capability-map.json'),
    JSON.stringify({ schemaVersion: 1, contractVersion: '1.0.0', patches }, null, 2)
  );

  const baselineData = baseline ?? {
    schemaVersion: 1,
    date: '2026-12-24',
    patches: count,
    added: count * addedLines,
    removed: 0,
    oiKitPatches: 0,
    stateMachinePatches: 0,
    bothPatches: 0,
    internalUnion: 0,
    internalPatchFiles: [],
    patchFiles: knownPatches ?? Object.keys(patches),
    privateInProcessPatches: count,
    privateInProcessAdded: count * addedLines,
    privateInProcessRemoved: 0
  };
  const fixtureBaseline = join(root, 'baseline.json');
  writeFileSync(fixtureBaseline, JSON.stringify(baselineData, null, 2));
  if (policy !== undefined) {
    mkdirSync(join(root, 'scripts'), { recursive: true });
    writeFileSync(
      join(root, 'scripts', 'patch-weight-policy.json'),
      JSON.stringify({ schemaVersion: 1, date: '2026-12-30', ...policy }, null, 2)
    );
  }
  return { root, patchDir, fixtureBaseline };
}

function fixtureArgs(fixture, extra = []) {
  return ['-PatchDir', fixture.patchDir, '-BaselinePath', fixture.fixtureBaseline, ...extra];
}

test('real repo: report-only stays exit 0 and REPORT_ONLY', () => {
  const run = runScript([]);
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /result=REPORT_ONLY/);
  assert.match(run.stdout, /private in-process: patches=27 added=16288 removed=1037/);
  assert.match(run.stdout, /budget \(v06, target 30%, enforced=False\)/);
});

test('real repo: -FailOnRegression passes with capability evidence gaps cleared', () => {
  const run = runScript(['-FailOnRegression']);
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /result=PASS/);
  assert.doesNotMatch(run.stdout, /capability map error/);
});

test('real repo: -Json -EnforceBudget passes via the patch-count dimension', () => {
  const { status, json } = parseJsonRun(['-Json', '-EnforceBudget']);
  assert.equal(status, 0);
  assert.equal(json.failed, false);
  assert.equal(json.targetPercent, 30);
  assert.equal(json.privatePatches, 27);
  assert.equal(json.privateAdded, 16288);
  assert.equal(json.patchesReducedPercent, 30.77);
  assert.equal(json.addedReducedPercent, -6.24);
  assert.equal(json.budgetPassed, true);
  assert.equal(json.budgetFailures.length, 0);
  assert.equal(json.budgetShortfalls.length, 1);
  assert.match(json.budgetShortfalls[0], /privateInProcessAdded 16288 > threshold 10732/);
  assert.equal(json.privatePatchesThreshold, 27);
  assert.equal(json.privateAddedThreshold, 10732);
  assert.ok(Array.isArray(json.capabilityErrors) && json.capabilityErrors.length === 0);
});

test('frozen baseline file is never modified by enforcement runs', () => {
  const before = sha256(baselinePath);
  const run = runScript(['-FailOnRegression', '-EnforceBudget', '-EnforcePolicy']);
  assert.equal(run.status, 0);
  assert.equal(sha256(baselinePath), before);
});

test('budget gate: v06 passes at the patch-count boundary; v08 fails when both dimensions miss', () => {
  // 27 private patches (threshold boundary) and +8100 added: v06 meets both
  // dimensions; v08 (thresholds 19 / 7666) misses both.
  const fixture = makeFixture({ count: 27, addedLines: 300 });
  try {
    const v06 = parseJsonRun(fixtureArgs(fixture, ['-Json', '-EnforceBudget']));
    assert.equal(v06.status, 0, v06.stdout + v06.stderr);
    assert.equal(v06.json.budgetPassed, true);
    assert.equal(v06.json.targetPercent, 30);
    assert.equal(v06.json.privatePatches, 27);
    assert.equal(v06.json.privateAdded, 8100);
    assert.equal(v06.json.budgetFailures.length, 0);
    assert.equal(v06.json.budgetShortfalls.length, 0);
    assert.equal(v06.json.failed, false);
    const reducedPatches = (39 - 27) / 39 * 100;
    assert.ok(Math.abs(v06.json.patchesReducedPercent - Math.round(reducedPatches * 100) / 100) < 0.011);

    const v08 = parseJsonRun(fixtureArgs(fixture, ['-Json', '-EnforceBudget', '-BudgetPhase', 'v08']));
    assert.equal(v08.status, 1);
    assert.equal(v08.json.targetPercent, 50);
    assert.equal(v08.json.privatePatchesThreshold, 19);
    assert.equal(v08.json.privateAddedThreshold, 7666);
    assert.equal(v08.json.budgetPassed, false);
    assert.equal(v08.json.budgetFailures.length, 2);
  } finally {
    rmSync(fixture.root, { recursive: true, force: true });
  }
});

test('budget gate: either dimension meeting the target passes; missing both fails', () => {
  const addedOnly = makeFixture({
    count: 27,
    addedLines: 400,
    baseline: {
      schemaVersion: 1,
      date: '2026-12-24',
      patches: 27,
      added: 10800,
      removed: 0,
      oiKitPatches: 0,
      stateMachinePatches: 0,
      internalUnion: 0,
      internalPatchFiles: [],
      privateInProcessPatches: 27,
      privateInProcessAdded: 10800,
      privateInProcessRemoved: 0
    }
  });
  try {
    const run = parseJsonRun(fixtureArgs(addedOnly, ['-Json', '-EnforceBudget']));
    // Patch count is 27 (meets the v06 threshold) even though added lines are
    // short: the OR criterion passes and the shortfall is reported separately.
    assert.equal(run.status, 0);
    assert.equal(run.json.budgetPassed, true);
    assert.equal(run.json.budgetFailures.length, 0);
    assert.equal(run.json.budgetShortfalls.length, 1);
    assert.match(run.json.budgetShortfalls[0], /privateInProcessAdded 10800 > threshold 10732/);
    assert.match(run.json.budgetShortfalls[0], /reduced 29\.56% < 30%/);
  } finally {
    rmSync(addedOnly.root, { recursive: true, force: true });
  }

  const patchesOnly = makeFixture({ count: 28, addedLines: 100 });
  try {
    const run = parseJsonRun(fixtureArgs(patchesOnly, ['-Json', '-EnforceBudget']));
    // Added lines are +2800 (meets the threshold) even though the patch count
    // is 28: the OR criterion passes.
    assert.equal(run.status, 0);
    assert.equal(run.json.budgetPassed, true);
    assert.equal(run.json.budgetFailures.length, 0);
    assert.equal(run.json.budgetShortfalls.length, 1);
    assert.match(run.json.budgetShortfalls[0], /privateInProcessPatches 28 > threshold 27/);
  } finally {
    rmSync(patchesOnly.root, { recursive: true, force: true });
  }

  const bothMissing = makeFixture({ count: 28, addedLines: 400 });
  try {
    const run = parseJsonRun(fixtureArgs(bothMissing, ['-Json', '-EnforceBudget']));
    assert.equal(run.status, 1);
    assert.equal(run.json.budgetPassed, false);
    assert.equal(run.json.budgetFailures.length, 2);
  } finally {
    rmSync(bothMissing.root, { recursive: true, force: true });
  }
});

test('evidence gate: upstream-candidate with issue+submitted and test-format/bridge status pass', () => {
  const entries = {
    '0001-fixture.patch': {
      capabilityId: null,
      maintenance: 'upstream-candidate',
      upstreamStatus: 'submitted',
      upstreamIssue: 'aaif-goose/goose#9001'
    },
    '0002-fixture.patch': {
      capabilityId: null,
      maintenance: 'test-format',
      upstreamStatus: 'not-submitted'
    },
    '0003-fixture.patch': {
      capabilityId: null,
      maintenance: 'bridge-candidate',
      upstreamStatus: 'accepted'
    }
  };
  const fixture = makeFixture({ count: 27, addedLines: 100, entries });
  try {
    const run = parseJsonRun(fixtureArgs(fixture, ['-Json', '-EnforceBudget']));
    assert.equal(run.status, 0, run.stdout + run.stderr);
    assert.equal(run.json.capabilityErrors.length, 0);
    assert.equal(run.json.privatePatches, 24);
    assert.equal(run.json.budgetPassed, true);
  } finally {
    rmSync(fixture.root, { recursive: true, force: true });
  }
});

test('evidence gate: upstreamNote URL counts as evidence link when upstreamIssue is empty', () => {
  const entries = {
    '0001-fixture.patch': {
      capabilityId: null,
      maintenance: 'upstream-candidate',
      upstreamStatus: 'submitted',
      upstreamNote: 'tracked at https://github.com/aaif-goose/goose/issues/9001'
    }
  };
  const fixture = makeFixture({ count: 27, addedLines: 100, entries });
  try {
    const run = parseJsonRun(fixtureArgs(fixture, ['-Json', '-EnforceBudget']));
    assert.equal(run.status, 0, run.stdout + run.stderr);
    assert.equal(run.json.capabilityErrors.length, 0);
  } finally {
    rmSync(fixture.root, { recursive: true, force: true });
  }
});

test('evidence gate: missing issue, bad status, missing test-format/bridge status fail closed', () => {
  const entries = {
    '0001-fixture.patch': {
      capabilityId: null,
      maintenance: 'upstream-candidate',
      upstreamStatus: 'submitted'
    },
    '0002-fixture.patch': {
      capabilityId: null,
      maintenance: 'upstream-candidate',
      upstreamStatus: 'not-submitted',
      upstreamIssue: 'aaif-goose/goose#9002'
    },
    '0003-fixture.patch': {
      capabilityId: null,
      maintenance: 'test-format'
    },
    '0004-fixture.patch': {
      capabilityId: null,
      maintenance: 'bridge-candidate'
    }
  };
  const fixture = makeFixture({ count: 27, addedLines: 100, entries });
  try {
    const report = parseJsonRun(fixtureArgs(fixture, ['-Json']));
    assert.equal(report.status, 0);
    assert.equal(report.json.failed, false);
    assert.equal(report.json.capabilityErrors.length, 4);

    const enforced = parseJsonRun(fixtureArgs(fixture, ['-Json', '-EnforceBudget']));
    assert.equal(enforced.status, 1);
    assert.equal(enforced.json.failed, true);
    assert.equal(enforced.json.budgetPassed, true);
    assert.equal(enforced.json.capabilityErrors.length, 4);
    assert.ok(enforced.json.capabilityErrors.some((e) => /0001-fixture\.patch.*requires a non-empty upstreamIssue or evidence link/.test(e)));
    assert.ok(enforced.json.capabilityErrors.some((e) => /0002-fixture\.patch.*must be submitted\/accepted\/merged/.test(e)));
    assert.ok(enforced.json.capabilityErrors.some((e) => /0003-fixture\.patch.*is missing upstreamStatus/.test(e)));
    assert.ok(enforced.json.capabilityErrors.some((e) => /0004-fixture\.patch.*is missing upstreamStatus/.test(e)));

    const regression = parseJsonRun(fixtureArgs(fixture, ['-Json', '-FailOnRegression']));
    assert.equal(regression.status, 1);
    assert.equal(regression.json.failed, true);
    assert.equal(regression.json.comparison.regression, false);
  } finally {
    rmSync(fixture.root, { recursive: true, force: true });
  }
});

test('policy gate: real repo passes hard limits and new-patch behavior-test policy', () => {
  const run = parseJsonRun(['-Json', '-EnforcePolicy']);
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.equal(run.json.policyEnforced, true);
  assert.equal(run.json.policyErrors.length, 0);
  assert.equal(run.json.newPatches.length, 0);
  assert.equal(run.json.policy.maxPatches, 42);
});

test('policy gate: per-batch hard limits reject too many patches or added lines', () => {
  const tooMany = makeFixture({
    count: 2,
    addedLines: 50,
    policy: { maxPatches: 1, maxAddedLines: 1000, requireNewPatchTests: false }
  });
  try {
    const run = parseJsonRun(fixtureArgs(tooMany, ['-Json', '-EnforcePolicy']));
    assert.equal(run.status, 1);
    assert.ok(
      run.json.policyErrors.some((error) => /hard limit: patches 2 > maxPatches 1/.test(error)),
      run.json.policyErrors.join('\n')
    );
  } finally {
    rmSync(tooMany.root, { recursive: true, force: true });
  }

  const tooLarge = makeFixture({
    count: 1,
    addedLines: 150,
    policy: { maxPatches: 5, maxAddedLines: 100, requireNewPatchTests: false }
  });
  try {
    const run = parseJsonRun(fixtureArgs(tooLarge, ['-Json', '-EnforcePolicy']));
    assert.equal(run.status, 1);
    assert.ok(
      run.json.policyErrors.some((error) => /hard limit: added lines 150 > maxAddedLines 100/.test(error)),
      run.json.policyErrors.join('\n')
    );
  } finally {
    rmSync(tooLarge.root, { recursive: true, force: true });
  }
});

test('policy gate: new patches require behavior-test evidence in diff or capability map', () => {
  const fixture = makeFixture({
    count: 1,
    addedLines: 5,
    knownPatches: [],
    policy: { maxPatches: 10, maxAddedLines: 1000, requireNewPatchTests: true }
  });
  try {
    const failing = parseJsonRun(fixtureArgs(fixture, ['-Json', '-EnforcePolicy']));
    assert.equal(failing.status, 1);
    assert.deepEqual(failing.json.newPatchesWithoutTests, ['0001-fixture.patch']);
    assert.ok(
      failing.json.policyErrors.some((error) => /has no behavior test evidence/.test(error)),
      failing.json.policyErrors.join('\n')
    );

    const patchPath = join(fixture.patchDir, '0001-fixture.patch');
    writeFileSync(
      patchPath,
      readFileSync(patchPath, 'utf8').replace('+line\n', '+#[test]\n+fn behavior() {}\n')
    );
    const passing = parseJsonRun(fixtureArgs(fixture, ['-Json', '-EnforcePolicy']));
    assert.equal(passing.status, 0, passing.stdout + passing.stderr);
    assert.deepEqual(passing.json.newPatches, ['0001-fixture.patch']);
    assert.equal(passing.json.newPatchesWithoutTests.length, 0);
  } finally {
    rmSync(fixture.root, { recursive: true, force: true });
  }

  const declared = makeFixture({
    count: 1,
    addedLines: 5,
    knownPatches: [],
    entries: {
      '0001-fixture.patch': {
        capabilityId: 'cap-a',
        maintenance: null,
        upstreamStatus: 'not-submitted',
        behaviorTests: ['behavior::test']
      }
    },
    policy: { maxPatches: 10, maxAddedLines: 1000, requireNewPatchTests: true }
  });
  try {
    const run = parseJsonRun(fixtureArgs(declared, ['-Json', '-EnforcePolicy']));
    assert.equal(run.status, 0, run.stdout + run.stderr);
    assert.equal(run.json.newPatchesWithoutTests.length, 0);
  } finally {
    rmSync(declared.root, { recursive: true, force: true });
  }
});

test('policy gate: missing policy file fails closed when enforced', () => {
  const fixture = makeFixture({ count: 1, addedLines: 5 });
  try {
    const run = parseJsonRun(fixtureArgs(fixture, ['-Json', '-EnforcePolicy']));
    assert.equal(run.status, 1);
    assert.ok(
      run.json.policyErrors.some((error) => /policy file missing/.test(error)),
      run.json.policyErrors.join('\n')
    );
  } finally {
    rmSync(fixture.root, { recursive: true, force: true });
  }
});
