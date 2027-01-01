import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';

const workflow = readFileSync('.github/workflows/nightly.yml', 'utf8');
const pin = readFileSync('.gatekeeper/config.toml', 'utf8').match(/^\[pin\]\n(?:[\w-]+ = .*\n)+/m)[0];
const root = mkdtempSync(join(tmpdir(), 'nightly-day-'));
after(() => rmSync(root, { recursive: true }));
const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !/^(?:GIT|GATEKEEPER)_/.test(name)));
const run = (command, args, more = {}) => {
  const { status, stdout, stderr } = spawnSync(command, args, { cwd: root, encoding: 'utf8', env: { ...env, ...more } });
  assert.equal(status, 0, `${command} ${args.join(' ')}\n${stdout}${stderr}`);
  return stdout;
};

for (const path of ['.gatekeeper/gates', 'clock']) mkdirSync(join(root, path), { recursive: true });
copyFileSync('.gatekeeper/run', join(root, '.gatekeeper/run'));
writeFileSync(join(root, '.gatekeeper/config.toml'), `packs = []\nintegration = "staging"\n\n${pin}`);
writeFileSync(join(root, '.gatekeeper/gates/mutants.toml'), 'about = "a"\nfix = "b"\nbudget_secs = 5\nwhen = "nightly"\nweekday = "sunday"\ncache = false\nrun = "true"\n');
writeFileSync(join(root, '.gitignore'), 'clock/\ntarget/\n');
run('git', ['init', '-q', '-b', 'staging']);
run('git', ['add', '-A']);
run('git', ['-c', 'user.name=tester', '-c', 'user.email=tester@example.com', '-c', 'commit.gpgsign=false', 'commit', '-q', '-m', 'start']);

const commitJob = (...days) => {
  const [output, clock] = ['clock/output', 'clock/date'].map((path) => join(root, path));
  const answers = days.map((day, at) => `${at + 1}) echo '${day}' ;;`).join(' ');
  writeFileSync(output, '');
  writeFileSync(join(root, 'clock/reads'), '');
  writeFileSync(clock, `#!/bin/sh\necho >> '${root}/clock/reads'\ncase $(($(wc -l < '${root}/clock/reads'))) in ${answers} *) exit 1 ;; esac\n`);
  chmodSync(clock, 0o755);
  const script = workflow.match(/\n {6}- id: tested\n {8}run: \|\n((?: {10}.*\n)+)/)[1].replace(/^ {10}/gm, '');
  run('bash', ['-e', '-c', script], { PATH: `${join(root, 'clock')}:${env.PATH}`, GITHUB_OUTPUT: output, GITHUB_REF_NAME: 'staging' });
  const outputs = Object.fromEntries(readFileSync(output, 'utf8').trim().split('\n').map((line) => line.split(/=(.*)/s)));
  return { today: outputs.today, shards: JSON.parse(outputs.shards) };
};

const gates = [...workflow.matchAll(/if: matrix\.shard (==|>) 1\n(?: {8}.*\n)*? {8}run: \.\/\.gatekeeper\/run (.*)\n/g)]
  .map(([, on, args]) => ({ on, args: args.replace('rust/mutants', 'local/mutants').split(' ') }));
const mutated = ({ today, shards }) => shards.filter((shard) => {
  const { args } = gates.find(({ on }) => (on === '==' ? shard === 1 : shard > 1));
  const given = /\n {6}GATEKEEPER_TODAY: \$\{\{ needs\.commit\.outputs\.today \}\}\n/.test(workflow) ? { GATEKEEPER_TODAY: today } : {};
  run('./.gatekeeper/run', args, given);
  const report = JSON.parse(readFileSync(join(root, 'target/gatekeeper/report.json'), 'utf8'));
  return report.jobs.flatMap((job) => job.gates).some(({ id, outcome }) => id === 'local/mutants' && outcome.passed);
});

const [saturday, sunday, monday] = ['2027-01-02 6', '2027-01-03 7', '2027-01-04 1'];

test('a Sunday run that passes midnight runs the mutants of all six shards', () => {
  const job = commitJob(sunday, monday);
  assert.deepEqual(job, { today: '2027-01-03', shards: [1, 2, 3, 4, 5, 6] });
  assert.deepEqual(mutated(job), job.shards);
});

test('a Saturday run that passes midnight leaves the mutants to the Sunday run', () => {
  const job = commitJob(saturday, sunday);
  assert.deepEqual(job, { today: '2027-01-02', shards: [1] });
  assert.deepEqual(mutated(job), []);
});
