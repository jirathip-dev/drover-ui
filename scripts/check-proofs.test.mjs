import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { after, test } from 'node:test';

const root = mkdtempSync(join(tmpdir(), 'proof-fixture-'));
after(() => rmSync(root, { recursive: true }));

const write = (path, text) => {
  mkdirSync(dirname(join(root, path)), { recursive: true });
  writeFileSync(join(root, path), text);
};
const check = ({ cfg = 'kani', run = '--harness first:: --harness second::', extra = '' }) => {
  write('crates/demo/src/lib.rs', `#[cfg(kani)]\n#[path = "first_kani.rs"]\nmod first;\n#[cfg(${cfg})]\n#[path = "second_kani.rs"]\nmod second;\n`);
  write('crates/demo/src/second_kani.rs', `#[kani::proof]\nfn holds() {}\n${extra}`);
  write('.gatekeeper/gates/law-demo.toml', `run = "{tool:kani} kani -p demo -j 4 --output-format terse ${run}"\n\n[law]\nholds = ["crates/demo/src/first_kani.rs", "crates/demo/src/second_kani.rs"]\n`);
  return spawnSync('node', [resolve('scripts/check-proofs.mjs'), root], { encoding: 'utf8' });
};
write('Cargo.toml', '[workspace]\nmembers = ["crates/demo"]\nresolver = "3"\n');
write('crates/demo/Cargo.toml', '[package]\nname = "demo"\nversion = "0.0.0"\nedition = "2024"\n');
write('crates/demo/src/first_kani.rs', '#[kani::proof]\n#[kani::unwind(2)]\nfn holds() {}\n');

test('two proof modules that Kani selects pass', () => {
  const { status, stdout, stderr } = check({});
  assert.equal(status, 0, stderr);
  assert.match(stdout, /selects all 2 in 2 files/);
});

for (const [name, setup] of Object.entries({
  'a proof module that a cfg disables': { cfg: 'all(kani, test)' },
  'a single proof that a cfg disables': { extra: '#[cfg(test)]\n#[kani::proof]\nfn is_off() {}\n' },
  'a proof attribute that a cfg disables': { extra: '#[cfg_attr(test, kani::proof)]\nfn is_off() {}\n' },
  'a proof module that no --harness selects': { run: '--harness first::' },
})) {
  test(`${name} fails`, () => {
    const { status, stderr } = check(setup);
    assert.equal(status, 1);
    assert.match(stderr, /law-demo\.toml: Kani does not select exactly the proofs that crates\/demo\/src\/second_kani\.rs declares/);
  });
}

const imported = (use, attribute) => `${use}\n#[${attribute}]\nfn is_on() {}\n#[cfg(test)]\n#[${attribute}]\nfn is_off() {}\n`;
for (const [name, extra] of Object.entries({
  'an imported proof attribute': imported('use kani::proof;', 'proof'),
  'a renamed proof attribute': imported('pub(crate) use ::kani::{any, proof as law};', 'law'),
  'a glob import of kani': imported('use kani::*;', 'proof'),
  'a renamed kani crate': imported('extern crate kani as k;', 'k::proof'),
})) {
  test(`${name} is rejected`, () => {
    const { status, stderr } = check({ extra });
    assert.equal(status, 1);
    assert.match(stderr, /second_kani\.rs imports kani: write #\[kani::proof\] in full/);
  });
}

test('a proof that a macro writes is rejected', () => {
  const { status, stderr } = check({ extra: 'macro_rules! law {\n    ($name:ident) => {\n        #[kani::proof]\n        fn $name() {}\n    };\n}\n#[cfg(test)]\nlaw!(is_off);\n' });
  assert.equal(status, 1);
  assert.match(stderr, /second_kani\.rs names kani::proof 2 times but declares 1 proof functions/);
});
