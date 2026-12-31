import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const root = new URL('../', import.meta.url);
const read = (path) => readFileSync(new URL(path, root), 'utf8');
const number = (text, pattern, name) => {
  const found = text.match(pattern);
  assert(found, `${name} is missing`);
  return Number(found[1]);
};

const config = read('.gatekeeper/config.toml');
const workflow = read('.github/workflows/nightly.yml');
const [head, ...parts] = workflow.split(/^(?=  [\w-]+:\n    runs-on:)/m);
const jobs = Object.fromEntries(parts.map((text) => [text.match(/^  ([\w-]+):/)[1], text]));
assert.deepEqual(Object.keys(jobs), ['commit', 'full', 'nightly'], 'nightly.yml needs the jobs commit, full and nightly');
const SPARE_SECS = 900;
const HOSTED_JOB_MAX_SECS = 21600;
const LATE_START_HOURS = 20;

const cap = number(config.split('\n[rust.mutants]\n')[1] ?? '', /^cap_secs = (\d+)$/m, '[rust.mutants] cap_secs');
const budget = number(config, /^"rust\/mutants" = (\d+)$/m, '[budgets] "rust/mutants"');
const timeout = number(jobs.nightly, /^    timeout-minutes: (\d+)$/m, 'nightly.yml timeout-minutes') * 60;

assert(budget >= cap, `[budgets] "rust/mutants" ${budget} s is under cap_secs ${cap} s`);
assert(timeout >= cap + SPARE_SECS, `nightly.yml stops at ${timeout} s: cap_secs ${cap} s needs ${SPARE_SECS} s more for setup`);
assert(timeout <= HOSTED_JOB_MAX_SECS, `nightly.yml timeout ${timeout} s is over the ${HOSTED_JOB_MAX_SECS} s a hosted job may run`);

const crons = [...head.matchAll(/^    - cron: '([^']*)'$/gm)].map((found) => found[1]);
assert(crons.length > 0, 'nightly.yml has no cron');
for (const cron of crons) {
  const daily = cron.match(/^(\d+) (\d+) \* \* \*$/);
  assert(daily, `nightly.yml cron '${cron}' is not one fixed time every day, so it can miss the Sunday rust/mutants run`);
  const left = 24 - Number(daily[2]) - Number(daily[1]) / 60;
  assert(left >= LATE_START_HOURS, `nightly.yml cron '${cron}' leaves ${left} h of its UTC day: a late start needs ${LATE_START_HOURS} h or Sunday's rust/mutants is skipped`);
}
for (const tool of ['cargo-mutants', 'cargo-nextest']) {
  assert(new RegExp(`tool: .*\\b${tool}@\\d+\\.\\d+\\.\\d+`).test(jobs.nightly), `nightly.yml does not install a pinned ${tool}`);
}
assert(/\n          rustup component add .*\bllvm-tools\b/.test(jobs.nightly), 'nightly.yml nightly does not install llvm-tools, which local/coverage needs');
const refs = {
  commit: "${{ github.event_name == 'schedule' && github.ref != 'refs/heads/staging' && 'refs/heads/staging' || '' }}",
  full: '${{ needs.commit.outputs.sha }}',
  nightly: '${{ needs.commit.outputs.sha }}',
};
for (const [name, job] of Object.entries(jobs)) {
  const checkouts = [...job.matchAll(/^      - uses: actions\/checkout@.*\n((?: {8,}.*\n)*)/gm)].map((found) => found[1]);
  assert.equal(checkouts.length, 1, `nightly.yml ${name} needs exactly one checkout`);
  assert(checkouts[0].includes(`\n          ref: ${refs[name]}\n`), `nightly.yml ${name} checkout needs ref: ${refs[name]}`);
  if (name !== 'commit') {
    assert(job.includes('\n    needs: commit\n'), `nightly.yml ${name} does not wait for the commit job`);
    assert(!job.includes('refs/heads/'), `nightly.yml ${name} names a branch, so it can test another commit than the commit job`);
  }
}
assert(jobs.commit.includes('\n      sha: ${{ steps.tested.outputs.sha }}\n'), 'nightly.yml commit does not hand out the commit');
assert(
  /\n      - id: tested\n        run: \|\n(?: {10}.*\n)* {10}commit=\$\(git rev-parse HEAD\)\n(?: {10}.*\n)* {10}echo "sha=\$commit" >> "\$GITHUB_OUTPUT"\n/.test(jobs.commit),
  'nightly.yml commit does not hand out the commit it checked out',
);
assert(jobs.full.includes('\n        run: python3 -B ci/github_gate.py\n'), 'nightly.yml full does not run every regular gate');
assert(jobs.nightly.includes('\n        run: ./.gatekeeper/run check --ci --nightly\n'), 'nightly.yml nightly does not run the nightly gates');
assert(jobs.nightly.includes('GITHUB_STEP_SUMMARY'), 'nightly.yml does not print the tested branch and commit in the job summary');
console.log(`nightly: ${timeout} s job, ${cap} s mutants cap, cron ${crons.join(', ')} UTC on staging, pinned tools`);
