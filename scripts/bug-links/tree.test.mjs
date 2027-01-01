import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';

import { linksOf } from './tree.mjs';

const temporary = mkdtempSync(join(realpathSync(tmpdir()), 'bug-links-trees-'));
after(() => rmSync(temporary, { recursive: true }));
const issues = (files) => {
  const root = mkdtempSync(join(temporary, 'tree-'));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  }
  return [...linksOf(root)];
};
const holds = (name, counted, ignored) => test(name, () => {
  for (const [why, files] of Object.entries(counted)) assert.deepEqual(issues(files), [7], `${why} must count`);
  for (const [why, files] of Object.entries(ignored)) assert.deepEqual(issues(files), [], `${why} must not count`);
});

const seed = (text) => ({ 'seeds/bug-7.toml': text });
holds('a seed is TOML with a whole number that seeds the simulator', {
  'a seed': seed('# replay\nseed = 1\n'),
  'the largest seed': seed('seed = 18446744073709551615\n'),
  'a seed with more to replay': seed('seed = 0x2a\nfault = "drop"\nodds = nan\n\n[board]\nlanes = 3\n'),
}, {
  'an empty file': seed(''),
  'a comment': seed('# seed = 1\n'),
  'an open list': seed('seed = [\n'),
  'a broken line after the seed': seed('seed = 1\nlanes =\n'),
  'the same key twice': seed('seed = 1\nseed = 2\n'),
  'TOML without a seed': seed('lanes = 1\n'),
  'a seed inside a table': seed('[board]\nseed = 1\n'),
  'a seed that is a list': seed('seed = [1]\n'),
  'a seed that is text': seed('seed = "1"\n'),
  'a seed that is a switch': seed('seed = true\n'),
  'a seed with a fraction': seed('seed = 1.0\n'),
  'a seed below zero': seed('seed = -1\n'),
  'a seed that is too large': seed('seed = 18446744073709551616\n'),
});

const RUST = '#[test]\nfn bug_7_law() {}\n';
const crate = (manifest, files) => ({
  'Cargo.toml': '[workspace]\nresolver = "3"\nmembers = ["a"]\n',
  'a/Cargo.toml': `[package]\nname = "a"\nversion = "0.0.0"\nedition = "2024"\n${manifest}`,
  'a/src/lib.rs': '',
  ...files,
});
const FEATURES = '[features]\ndefault = ["gui"]\ngui = []\nslow = []\n';
holds('a Rust test counts in a target that Cargo tests', {
  'a test of the library': crate('', { 'a/src/lib.rs': RUST }),
  'a test of a program': crate('', { 'a/src/main.rs': RUST }),
  'a test file that Cargo finds': crate('', { 'a/tests/laws.rs': RUST }),
  'a test file that the manifest names': crate('autotests = false\n[[test]]\nname = "laws"\npath = "tests/all.rs"\n', { 'a/tests/all.rs': RUST }),
  'a test of a feature that is not a default': crate(FEATURES, { 'a/src/lib.rs': `#[cfg(feature = "slow")]\n${RUST}` }),
  'a test of a feature that an optional crate makes': crate('[dependencies]\nb = { path = "../b", optional = true }\n', { 'a/src/lib.rs': `#[cfg(feature = "b")]\n${RUST}`, 'b/Cargo.toml': '[package]\nname = "b"\nversion = "0.0.0"\nedition = "2024"\n', 'b/src/lib.rs': '' }),
  'a test file behind a feature': crate(`${FEATURES}[[test]]\nname = "laws"\nrequired-features = ["slow"]\n`, { 'a/tests/laws.rs': RUST }),
  'a test beside a nextest profile': crate('', { 'a/src/lib.rs': RUST, '.config/nextest.toml': '[profile.default]\nretries = 1 # default-filter\n' }),
  'a test of a default feature': crate(FEATURES, { 'a/src/lib.rs': `#[cfg(feature = "gui")]\n${RUST}` }),
}, {
  'a crate outside a workspace': { 'a/src/lib.rs': RUST },
  'a file that no crate names': crate('', { 'a/src/bug_tests.rs': RUST }),
  'a test file that Cargo does not look for': crate('autotests = false\n', { 'a/tests/laws.rs': RUST }),
  'a library without tests': crate('[lib]\ntest = false\n', { 'a/src/lib.rs': RUST }),
  'a library without the test harness': crate('[lib]\nharness = false\n', { 'a/src/lib.rs': RUST }),
  'a test file without the test harness': crate('[[test]]\nname = "laws"\nharness = false\n', { 'a/tests/laws.rs': RUST }),
  'a test only without a feature': crate(FEATURES, { 'a/src/lib.rs': `#[cfg(not(feature = "slow"))]\n${RUST}` }),
  'a test of a feature that the crate does not have': crate(FEATURES, { 'a/src/lib.rs': `#[cfg(feature = "other")]\n${RUST}` }),
  'a test that a nextest profile filters': crate('', { 'a/src/lib.rs': RUST, '.config/nextest.toml': '[profile.default]\ndefault-filter = "test(smoke)"\n' }),
});

const gate = (run) => ({ '.gatekeeper/gates/laws.toml': `run = ${JSON.stringify(run)}\n` });
const NODE = { 'scripts/a.test.mjs': "import { test } from 'node:test';\ntest('bug_7_law', () => {});\n" };
const PYTHON = { 'ci/tests/test_a.py': 'import unittest\nclass Laws(unittest.TestCase):\n    def test_bug_7_law(self):\n        pass\n' };
const SWIFT = { 'app/Tests/Laws/ATests.swift': '@Test func bug_7_law() {}\n' };
const swiftPackage = (targets) => ({ ...SWIFT, 'app/Package.swift': `let package = Package(name: "App", targets: [${targets}])\n` });
holds('a test file of another language counts when something runs it', {
  'a Node file of a gate': { ...NODE, ...gate('node scripts/b.mjs && A=b node --test scripts/b.test.mjs scripts/a.test.mjs') },
  'a Python folder of a gate': { ...PYTHON, ...gate("python3 -B -m unittest discover -s ci/tests -p 'test_*.py'") },
  'a Node file of a gate with a reporter': { ...NODE, ...gate('node --test --test-reporter=dot --test-timeout=9 scripts/a.test.mjs') },
  'a Node file that loads plain code': { ...NODE, 'scripts/a.test.mjs': `import './b.mjs';\n${NODE['scripts/a.test.mjs']}`, 'scripts/b.mjs': "const a = \"import 'node:test'\";\n", ...gate('node --test scripts/a.test.mjs') },
  'a Python folder by its long options': { ...PYTHON, ...gate('python3 -m unittest discover -v --start-directory=ci/tests --pattern "test_*.py"') },
  'a Python file that loads plain code': { 'ci/tests/test_a.py': `from ci import b\n${PYTHON['ci/tests/test_a.py']}`, 'ci/b.py': 'skipped = 1\n', ...gate('python3 -m unittest discover -s ci/tests') },
  'a folder of a Swift test target': swiftPackage('.target(name: "App"), .testTarget(name: "Laws", dependencies: ["App"])'),
  'a Swift test target with a path': swiftPackage('.testTarget(name: "Other", path: "Tests/Laws")'),
}, {
  'a Node file that no gate runs': { ...NODE, ...gate('node --test scripts/b.test.mjs') },
  'a Node file that a gate only names': { ...NODE, ...gate('node scripts/b.mjs scripts/a.test.mjs') },
  'a Python folder that no gate runs': { ...PYTHON, ...gate("python3 -m unittest discover -s ci/other -p 'test_*.py'") },
  'a Python file that the pattern leaves out': { ...PYTHON, ...gate("python3 -m unittest discover -s ci/tests -p 'test_b*.py'") },
  ...Object.fromEntries([
    'node --test --test-name-pattern=smoke scripts/a.test.mjs',
    'node --test-name-pattern smoke --test scripts/a.test.mjs',
    "node --test --test-skip-pattern='bug_' scripts/a.test.mjs",
    'node --test --test-only scripts/a.test.mjs',
    'node --test --test-shard=1/2 scripts/a.test.mjs',
    'node --test --import ./scripts/b.mjs scripts/a.test.mjs',
    'node --test scripts/a.test.mjs --test-name-pattern=smoke',
    'node scripts/b.mjs --test scripts/a.test.mjs',
    'NODE_OPTIONS=--test-name-pattern=smoke node --test scripts/a.test.mjs',
    'export NODE_OPTIONS=--test-name-pattern=smoke && node --test scripts/a.test.mjs',
    'true || node --test scripts/a.test.mjs',
    'exit 0 && node --test scripts/a.test.mjs',
    'exit 0; node --test scripts/a.test.mjs',
    'if false; then\nnode --test scripts/a.test.mjs\nfi',
    'cd app && node --test scripts/a.test.mjs',
    'echo "&& node --test scripts/a.test.mjs"',
  ].map((run) => [`a Node file of the command ${run}`, { ...NODE, ...gate(run) }])),
  ...Object.fromEntries([
    'python3 -m unittest discover -s ci/tests -k smoke',
    'python3 -m unittest discover -ksmoke -s ci/tests',
    'python3 -m unittest discover -s ci/tests --unknown',
    'python3 ci/run.py -m unittest discover -s ci/tests',
    'python3 -m unittest discover -s ci/tests || true',
  ].map((run) => [`a Python folder of the command ${run}`, { ...PYTHON, ...gate(run) }])),
  'a Node file that loads hooks of another file': { 'scripts/a.test.mjs': `import './b.mjs';\n${NODE['scripts/a.test.mjs']}`, 'scripts/b.mjs': "import './c.mjs';\n", 'scripts/c.mjs': "import { beforeEach } from 'node:test';\nbeforeEach((t) => t.skip());\n", ...gate('node --test scripts/a.test.mjs') },
  'a Python file that loads a helper that skips': { 'ci/tests/test_a.py': `from .helpers import need\n${PYTHON['ci/tests/test_a.py'].replace('pass', 'need(self)')}`, 'ci/tests/helpers.py': 'def need(case):\n    case.skipTest("slow")\n', ...gate('python3 -m unittest discover -s ci/tests') },
  'a Swift folder without a package': SWIFT,
  'a Swift folder of no test target': swiftPackage('.target(name: "App")'),
  'a Swift test target in a comment': swiftPackage('/* .testTarget(name: "Laws") */'),
  'a Swift file that its target leaves out': swiftPackage('.testTarget(name: "Laws", exclude: ["ATests.swift"])'),
});
