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
const SPARE_SECS = 900;
const HOSTED_JOB_MAX_SECS = 21600;
const LATE_START_HOURS = 20;

const cap = number(config.split('\n[rust.mutants]\n')[1] ?? '', /^cap_secs = (\d+)$/m, '[rust.mutants] cap_secs');
const budget = number(config, /^"rust\/mutants" = (\d+)$/m, '[budgets] "rust/mutants"');
const timeout = number(workflow, /^    timeout-minutes: (\d+)$/m, 'nightly.yml timeout-minutes') * 60;

assert(budget >= cap, `[budgets] "rust/mutants" ${budget} s is under cap_secs ${cap} s`);
assert(timeout >= cap + SPARE_SECS, `nightly.yml stops at ${timeout} s: cap_secs ${cap} s needs ${SPARE_SECS} s more for setup`);
assert(timeout <= HOSTED_JOB_MAX_SECS, `nightly.yml timeout ${timeout} s is over the ${HOSTED_JOB_MAX_SECS} s a hosted job may run`);

const crons = [...workflow.matchAll(/^    - cron: '([^']*)'$/gm)].map((found) => found[1]);
assert(crons.length > 0, 'nightly.yml has no cron');
for (const cron of crons) {
  const daily = cron.match(/^(\d+) (\d+) \* \* \*$/);
  assert(daily, `nightly.yml cron '${cron}' is not one fixed time every day, so it can miss the Sunday rust/mutants run`);
  const left = 24 - Number(daily[2]) - Number(daily[1]) / 60;
  assert(left >= LATE_START_HOURS, `nightly.yml cron '${cron}' leaves ${left} h of its UTC day: a late start needs ${LATE_START_HOURS} h or Sunday's rust/mutants is skipped`);
}
for (const tool of ['cargo-mutants', 'cargo-nextest']) {
  assert(new RegExp(`tool: .*\\b${tool}@\\d+\\.\\d+\\.\\d+`).test(workflow), `nightly.yml does not install a pinned ${tool}`);
}
const checkouts = [...workflow.matchAll(/^      - uses: actions\/checkout@.*\n((?: {8,}.*\n)*)/gm)].map((found) => found[1]);
assert.equal(checkouts.length, 1, 'nightly.yml needs exactly one checkout');
assert(
  checkouts[0].includes("\n          ref: ${{ github.event_name == 'schedule' && 'refs/heads/staging' || '' }}\n"),
  'nightly.yml checkout does not name staging for a scheduled run, so it tests whatever the default branch is',
);
assert(workflow.includes('GITHUB_STEP_SUMMARY'), 'nightly.yml does not print the tested branch and commit in the job summary');
console.log(`nightly: ${timeout} s job, ${cap} s mutants cap, cron ${crons.join(', ')} UTC on staging, pinned tools`);
