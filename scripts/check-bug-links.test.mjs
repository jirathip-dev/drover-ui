import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { after, test } from 'node:test';

import { issuesOf, notBugs } from './check-bug-links.mjs';

const GATE = '.gatekeeper/gates/bug-links.toml';
const root = mkdtempSync(join(tmpdir(), 'bug-links-'));
after(() => rmSync(root, { recursive: true }));
const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith('GIT_')));
const git = (...args) => execFileSync(
  'git',
  ['-c', 'user.name=tester', '-c', 'user.email=tester@example.com', '-c', 'commit.gpgsign=false', ...args],
  { cwd: root, encoding: 'utf8', env, stdio: 'pipe' },
).trim();
const write = (path, text) => {
  mkdirSync(dirname(join(root, path)), { recursive: true });
  writeFileSync(join(root, path), text);
};
const commit = (message, files = {}) => {
  for (const [path, text] of Object.entries(files)) write(path, text);
  git('add', '-A');
  git('commit', '-q', '--allow-empty', '-m', message);
};
const rust = (issue, attributes = '#[test]') => `${attributes}\nfn bug_${issue}_the_law_holds() {}\n`;

git('init', '-q', '-b', 'staging');
commit('fix: an old fix from before the gate (#3)', {
  'Cargo.toml': '[workspace]\nresolver = "3"\nmembers = ["crates/a"]\n',
  'crates/a/Cargo.toml': '[package]\nname = "a"\nversion = "0.0.0"\nedition = "2024"\n',
  'crates/a/src/lib.rs': '',
});
const ungated = git('rev-parse', 'HEAD');
commit('gate: add it (#4)\n\nNot-a-bug: #4 adds a check', { [GATE]: 'about = "links"\n' });
const start = git('rev-parse', 'HEAD');

git('checkout', '-q', '--detach', start);
const REGISTERED = '#[cfg(test)]\nmod bug_tests;\n';
commit('fix: keep the frame (#8)', { 'crates/a/src/lib.rs': REGISTERED, 'crates/a/src/bug_tests.rs': rust(8) });
const covered = git('rev-parse', 'HEAD');
const refactor = (files) => () => commit('tests: tidy (#9)\n\nNot-a-bug: #9 tidies the tests', files);

const check = (base, build, from = base) => {
  git('checkout', '-q', '--detach', from);
  build();
  return spawnSync('node', [resolve('scripts/check-bug-links.mjs'), '--base', base], { cwd: root, encoding: 'utf8', env });
};
const passes = (name, build, base = start, from = base) => test(name, () => {
  const { status, stdout, stderr } = check(base, build, from);
  assert.equal(status, 0, stderr);
  assert.match(stdout, /commits checked/);
});
const fails = (name, message, build, base = start, from = base) => test(name, () => {
  const { status, stderr } = check(base, build, from);
  assert.equal(status, 1, stderr);
  assert.match(stderr, message);
});

passes('a fix with its linked test passes', () => commit('fix: keep the frame (#7)', { 'crates/a/src/lib.rs': rust(7) }));
passes('a fix with its linked seed passes', () => commit('fix: keep the frame (#7)', { 'seeds/bug-7.toml': 'seed = 1\n' }));
passes('a fix with its linked test in a registered module passes', () => commit('fix: keep the frame (#7)', { 'crates/a/src/lib.rs': REGISTERED, 'crates/a/src/bug_tests.rs': rust(7) }));
passes('a test in another commit of the range counts', () => {
  commit('fix: keep the frame (#7)');
  commit('tests: hold the law (#7)', { 'crates/a/src/lib.rs': rust(7) });
});
passes('work that declares itself no bug passes', () => commit('web: add a tab (#8)\n\nNot-a-bug: #8 adds the tab'));
passes('a trailer inside a squashed list passes', () => commit('web: add a tab (#8)\n\n* web: add a tab\n\n  Not-a-bug: #8 adds the tab'));
passes('commits from before the gate are left alone', () => commit('gate: add it (#4)\n\nNot-a-bug: #4 adds a check', { [GATE]: 'about = "links"\n' }), ungated);
passes('an empty range passes', () => {});
passes('a merge commit is not checked itself', () => {
  commit('fix: keep the frame (#7)', { 'crates/a/src/lib.rs': rust(7) });
const fix = git('rev-parse', 'HEAD');
  git('checkout', '-q', '--detach', start);
  commit('web: add a tab (#8)\n\nNot-a-bug: #8 adds the tab');
  git('merge', '-q', '--no-ff', '-m', 'Merge PR #99: anything', fix);
});

fails('a fix without its linked test fails', /names #7, which has no running bug_7_<law> test and no bug-7\.toml seed/, () => commit('fix: keep the frame (#7)'));
fails('a test linked to another bug does not count', /names #7/, () => commit('fix: keep the frame (#7)', { 'crates/a/src/lib.rs': rust(77) }));
fails('an ignored test does not count', /names #7/, () => commit('fix: keep the frame (#7)', { 'crates/a/src/lib.rs': rust(7, '#[test]\n#[ignore = "slow"]') }));
fails('a test in a file that no module registers does not count', /names #7/, () => commit('fix: keep the frame (#7)', { 'crates/a/src/bug_tests.rs': rust(7) }));
fails('a seed that is not TOML does not count', /names #7/, () => commit('fix: keep the frame (#7)', { 'seeds/bug-7.toml': 'seed = [\n' }));
fails('a second bug the body says it fixes needs its own link', /names #9/, () => commit('fix: keep the frame (#7)\n\nAlso fixes #9.', { 'crates/a/src/lib.rs': rust(7) }));
fails('a trailer without a reason does not count', /names #8/, () => commit('web: add a tab (#8)\n\nNot-a-bug: #8'));
fails('a trailer for another issue does not count', /names #8/, () => commit('web: add a tab (#8)\n\nNot-a-bug: #9 adds the tab'));
fails('a range that names no issue fails', /no commit names its issue/, () => commit('fix: keep the frame'));

fails('an untested fix on a branch from before the gate fails once the gate is merged in', /names #7/, () => {
  commit('fix: keep the frame (#7)', { 'crates/a/src/frame.rs': 'fn frame() {}\n' });
  git('merge', '-q', '--no-ff', '-m', 'Merge staging', start);
}, start, ungated);
fails('an untested fix on a branch from before the gate fails without an update too', /names #7/, () => commit('fix: keep the frame (#7)'), start, ungated);

const LOSES = /#8 loses its last bug test/;
fails('renaming the last test of a covered bug fails', LOSES, refactor({ 'crates/a/src/bug_tests.rs': '#[test]\nfn the_law_holds() {}\n' }), covered);
fails('deleting the last test of a covered bug fails', LOSES, () => {
  git('rm', '-q', 'crates/a/src/bug_tests.rs');
  refactor({ 'crates/a/src/lib.rs': '' })();
}, covered);
fails('ignoring the last test of a covered bug fails', LOSES, refactor({ 'crates/a/src/bug_tests.rs': rust(8, '#[test]\n#[ignore]') }), covered);
fails('removing the last module registration of a covered bug fails', LOSES, refactor({ 'crates/a/src/lib.rs': '' }), covered);
fails('removing the crate of a covered bug from the workspace fails', LOSES, refactor({ 'Cargo.toml': '[workspace]\nresolver = "3"\nexclude = ["crates/a"]\n' }), covered);
fails('a trailer does not excuse the loss of a bug test', LOSES, () => commit('tests: tidy (#8)\n\nNot-a-bug: #8 tidies', { 'crates/a/src/bug_tests.rs': '' }), covered);
passes('moving the last test of a covered bug passes', () => {
  git('mv', 'crates/a/src/bug_tests.rs', 'crates/a/src/moved.rs');
  refactor({ 'crates/a/src/lib.rs': '#[cfg(test)]\nmod moved;\n' })();
}, covered);
passes('a seed may replace the last test of a covered bug', refactor({ 'crates/a/src/bug_tests.rs': '', 'seeds/bug-8.toml': 'seed = 1\n' }), covered);
passes('a bug covered on the base after the branch left is not a loss', () => commit('fix: keep the frame (#7)', { 'crates/a/src/lib.rs': rust(7) }), covered, start);

test('a base that is not in the repository is an error, not a pass', () => {
  const { status } = spawnSync('node', [resolve('scripts/check-bug-links.mjs'), '--base', 'nowhere'], { cwd: root, encoding: 'utf8', env });
  assert.equal(status, 1);
});

test('issues come from the subject and from closing words in the body', () => {
  const found = issuesOf({ subject: 'fix(#5): a (#6)', body: 'Fixes #7, closes: #8. Approved on #88, slice 1 of #189.' });
  assert.deepEqual([...found], [5, 6, 7, 8]);
  assert.deepEqual([...notBugs({ body: 'Not-a-bug: #5 docs\nsaid Not-a-bug: #6 docs\n' })], [5]);
});
