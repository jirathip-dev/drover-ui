import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { cpSync, mkdirSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const LIMIT_PERCENT = 10;
export const PROTECTED = ['decode', 'stream', 'refresh', 'rows', 'events', 'lane', 'diff'];
const ROUNDS = 15;
const TRIES = 3;
const CRATE = 'drover-presentation';
const BENCH = `crates/${CRATE}/tests/bench`;
const MANIFEST = `crates/${CRATE}/Cargo.toml`;
const TARGET = '[[bench]]\nname = "speed"\npath = "tests/bench/speed.rs"\nharness = false\n';

export const pickBase = (given, head, resolve) => {
  for (const rev of [given, 'origin/main', 'HEAD^'].filter(Boolean)) {
    const commit = resolve(rev);
    assert(commit, `no commit ${rev} here: fetch it`);
    if (commit !== head) return commit;
  }
  throw new Error('no base differs from HEAD');
};

export const readRun = (side, text) => {
  const run = text.trim().split('\n').map((line) => {
    const found = line.match(/^([\w-]+) ([1-9]\d*)$/);
    assert(found, `not a benchmark line: '${line}'`);
    return [found[1], Number(found[2])];
  });
  const names = run.map(([name]) => name);
  const missing = PROTECTED.filter((name) => !names.includes(name));
  const repeated = PROTECTED.filter((name) => names.indexOf(name) !== names.lastIndexOf(name));
  const unknown = names.filter((name) => !PROTECTED.includes(name));
  const wrong = [...missing, ...repeated, ...unknown];
  assert(!wrong.length, `a run of the ${side} does not time each protected benchmark once: missing [${missing}], repeated [${repeated}], unknown [${unknown}]`);
  return run;
};

export const keepFastest = (best, run) => {
  for (const [name, nanos] of run) best.set(name, Math.min(best.get(name) ?? Infinity, nanos));
};

export const compare = (base, head) => {
  let slow = 0;
  const lines = PROTECTED.map((name) => {
    const [before, now] = [base.get(name), head.get(name)];
    const over = now * 100 > before * (100 + LIMIT_PERCENT);
    slow += Number(over);
    const change = ((now / before - 1) * 100).toFixed(1);
    return `${name.padEnd(8)} base ${before} ns, head ${now} ns (${change}%)${over ? `  over ${LIMIT_PERCENT}% slower` : ''}`;
  });
  return { lines, slow };
};

const cargo = (args, options) =>
  new Promise((done, fail) => {
    const run = spawn('cargo', args, { ...options, stdio: ['ignore', 'pipe', 'inherit'] });
    let out = '';
    run.stdout.setEncoding('utf8').on('data', (text) => { out += text; });
    run.on('error', fail);
    run.on('close', (code) => done({ code, out }));
  });

export const build = async (dir, target) => {
  const args = ['bench', '--quiet', '--locked', '-p', CRATE, '--bench', 'speed', '--no-run', '--message-format=json-render-diagnostics'];
  const env = { ...process.env, CARGO_TARGET_DIR: target, CARGO_BUILD_BUILD_DIR: target };
  const { code, out } = await cargo(args, { cwd: dir, env });
  assert(code === 0, `the bench in ${dir} does not build`);
  const built = out.split('\n').filter((line) => line.startsWith('{')).map((line) => JSON.parse(line));
  const bench = built.find((item) => item.executable && item.target.kind.includes('bench'));
  assert(bench, `the build in ${dir} made no bench`);
  const [source, wanted] = [bench.target.src_path, join(dir, BENCH, 'speed.rs')].map((path) => realpathSync(path));
  assert(source === wanted, `the speed bench in ${dir} is built from ${source}, not ${wanted}`);
  return bench.executable;
};

export const buildBase = async (dir, target, root, compile = build) => {
  rmSync(join(dir, BENCH), { recursive: true, force: true });
  cpSync(join(root, BENCH), join(dir, BENCH), { recursive: true });
  const manifest = readFileSync(join(dir, MANIFEST), 'utf8');
  if (!manifest.includes('name = "speed"')) writeFileSync(join(dir, MANIFEST), `${manifest}\n${TARGET}`);
  try {
    return await compile(dir, target);
  } catch (cause) {
    throw new Error("the base does not build this checkout's bench, so the two cannot be compared", { cause });
  }
};

export const buildSides = async (old, own, root, compile = build) => {
  const sides = await Promise.allSettled([
    buildBase(old, join(own, 'target-base'), root, compile),
    compile(root, join(own, 'target-head')),
  ]);
  const failed = sides.filter((side) => side.status === 'rejected').map((side) => side.reason);
  if (failed.length) throw new AggregateError(failed, 'the base and the head do not both build');
  return { base: sides[0].value, head: sides[1].value };
};

export const race = (run, say = console.log) => {
  const best = { base: new Map(), head: new Map() };
  for (let attempt = 1; attempt <= TRIES; attempt += 1) {
    for (let round = 0; round < ROUNDS; round += 1) {
      for (const side of round % 2 ? ['head', 'base'] : ['base', 'head']) keepFastest(best[side], readRun(side, run(side)));
    }
    const { lines, slow } = compare(best.base, best.head);
    say(`fastest of ${attempt * ROUNDS} rounds:\n${lines.join('\n')}`);
    if (!slow) return 0;
  }
  return 1;
};

const runs = (pid) => {
  try {
    return process.kill(pid, 0);
  } catch (cause) {
    return cause.code === 'EPERM';
  }
};

const drop = (git, work, id) => {
  const old = join(work, id, 'base');
  rmSync(old, { recursive: true, force: true });
  if (git('worktree', 'list', '--porcelain').split('\n').includes(`worktree ${old}`)) git('worktree', 'remove', '--force', '--force', old);
  rmSync(join(work, id), { recursive: true, force: true });
  rmSync(join(work, `${id}.${process.pid}`), { force: true });
};

const claim = (work, id, pid) => {
  try {
    renameSync(join(work, `${id}.${pid}`), join(work, `${id}.${process.pid}`));
    return true;
  } catch (cause) {
    if (cause.code === 'ENOENT') return false;
    throw cause;
  }
};

export const dropDead = (git, work, alive = runs) => {
  for (const name of readdirSync(work)) {
    const [, id, pid] = name.match(/^(run-[\w-]+)\.(\d+)$/) ?? [];
    if (id && !alive(Number(pid)) && claim(work, id, pid)) drop(git, work, id);
  }
};

const main = async (args) => {
  assert(args.length === 0 || (args.length === 2 && args[0] === '--base'), 'usage: node scripts/bench.mjs [--base <rev>]');
  const root = fileURLToPath(new URL('../', import.meta.url));
  const git = (...rest) => execFileSync('git', rest, { cwd: root, encoding: 'utf8' }).trim();
  const resolve = (rev) => {
    try {
      return git('rev-parse', '--verify', '--quiet', `${rev}^{commit}`);
    } catch {
      return '';
    }
  };
  const head = git('rev-parse', 'HEAD');
  const base = pickBase(args[1], head, resolve);
  mkdirSync(join(root, 'target/bench'), { recursive: true });
  const work = realpathSync(join(root, 'target/bench'));
  dropDead(git, work);
  const id = `run-${randomUUID()}`;
  writeFileSync(join(work, `${id}.${process.pid}`), '');
  try {
    const own = join(work, id);
    const old = join(own, 'base');
    git('worktree', 'add', '--quiet', '--detach', old, base);
    const binaries = await buildSides(old, own, root);
    console.log(`base ${base} against HEAD ${head}`);
    return race((side) => execFileSync(binaries[side], { encoding: 'utf8' }));
  } finally {
    drop(git, work, id);
  }
};

if (process.argv[1] === fileURLToPath(import.meta.url)) process.exitCode = await main(process.argv.slice(2));
