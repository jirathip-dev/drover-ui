import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative, resolve, sep } from 'node:path';

const root = resolve(process.argv[2] ?? '.');
const kani = process.env.KANI;
assert(kani, 'set KANI to the cargo-kani binary: ./.gatekeeper/run check --gate local/proof-coverage does');
const read = (path) => readFileSync(resolve(root, path), 'utf8');
const sources = readdirSync(resolve(root, 'crates'), { recursive: true })
  .map((path) => `crates/${path.split(sep).join('/')}`)
  .filter((path) => path.endsWith('.rs'));

const gates = readdirSync(resolve(root, '.gatekeeper/gates'))
  .filter((name) => /^law-.*\.toml$/.test(name))
  .map((name) => {
    const text = read(`.gatekeeper/gates/${name}`);
    const holds = text.match(/^\[law\]\nholds = \[([^\]]*)\]$/m);
    const run = text.match(/^run = "(.*)"$/m);
    assert(holds && run, `${name} needs one run line and [law] holds`);
    return { name, holds: [...holds[1].matchAll(/"([^"]+)"/g)].map((found) => found[1]), commands: run[1].split(' && ') };
  });

const selected = (name, command) => {
  const [tool, subcommand, ...options] = command.split(' ');
  assert(tool === '{tool:kani}' && subcommand === 'kani', `${name} must run only {tool:kani} kani: ${command}`);
  const out = mkdtempSync(join(tmpdir(), 'check-proofs-'));
  try {
    const args = ['kani', '--manifest-path', join(root, 'Cargo.toml'), ...options, 'list', '--format', 'json'];
    const { status, error, stdout, stderr } = spawnSync(kani, args, { cwd: out, encoding: 'utf8', maxBuffer: 2 ** 28 });
    assert.equal(status, 0, `${name}: Kani cannot list the proofs of ${command}\n${error ?? stdout + stderr}`);
    return Object.entries(JSON.parse(readFileSync(join(out, 'kani-list.json'), 'utf8'))['standard-harnesses']);
  } finally {
    rmSync(out, { recursive: true });
  }
};

const kaniImport = /(?:^|[{};\]])\s*(?:pub(?:\([^)]*\))?\s+)?(?:use|extern\s+crate)\s[^;]*\bkani\b/m;
const declaredIn = (file) => {
  const text = read(file);
  assert(!kaniImport.test(text), `${file} imports kani: write #[kani::proof] in full, so that every proof can be counted`);
  const names = [...text.matchAll(/\bkani::proof\w*\b[^{}]*?\bfn\s+(\w+)/g)].map((found) => found[1]).sort();
  const named = text.match(/\bkani\s*::\s*proof/g)?.length ?? 0;
  assert.equal(names.length, named, `${file} names kani::proof ${named} times but declares ${names.length} proof functions: put one #[kani::proof] on each`);
  return names;
};
const declared = new Map(sources
  .map((file) => [file, declaredIn(file)])
  .filter(([, names]) => names.length > 0));
assert(declared.size > 0, `no Kani proof under ${relative('.', root) || '.'}/crates`);
for (const file of declared.keys()) {
  assert(file.endsWith('_kani.rs'), `${file} holds a Kani proof: move it to a *_kani.rs file`);
  const holders = gates.filter((gate) => gate.holds.includes(file));
  assert.equal(holders.length, 1, `${file} must be in [law] holds of exactly one law gate, found ${holders.length}`);
}

let proofs = 0;
for (const { name, holds, commands } of gates) {
  const found = new Map();
  for (const [file, harnesses] of commands.flatMap((command) => selected(name, command))) {
    found.set(file, new Set([...(found.get(file) ?? []), ...harnesses]));
  }
  for (const file of new Set([...holds, ...found.keys()])) {
    assert(holds.includes(file), `${name} runs the proofs of ${file}, which it does not hold`);
    assert(declared.has(file), `${name} holds ${file}, which has no Kani proof`);
    const runs = [...(found.get(file) ?? [])].map((harness) => harness.split('::').at(-1)).sort();
    assert.deepEqual(runs, declared.get(file), `${name}: Kani does not select exactly the proofs that ${file} declares`);
    proofs += runs.length;
  }
}
console.log(`proofs: Kani selects all ${proofs} in ${declared.size} files, each run by one of ${gates.length} law gates`);
