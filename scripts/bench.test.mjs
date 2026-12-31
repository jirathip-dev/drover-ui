import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { PROTECTED, build, buildBase, buildSides, compare, dropDead, keepFastest, pickBase, race, readRun } from './bench.mjs';

const CRATE = 'crates/drover-presentation';
const DEAD = spawnSync('git', ['--version']).pid;
const times = (changed = {}) => new Map(PROTECTED.map((name) => [name, changed[name] ?? 1000]));
const output = (...runs) => runs.flatMap((run) => [...run]).map((line) => line.join(' ')).join('\n');
const without = (name) => new Map([...times()].filter(([known]) => known !== name));

const checkout = (root, speed, source = 'tests/bench/speed.rs') => {
  for (const dir of ['src', 'tests/bench']) mkdirSync(join(root, CRATE, dir), { recursive: true });
  writeFileSync(join(root, 'Cargo.toml'), `[workspace]\nmembers = ["${CRATE}"]\nresolver = "3"\n`);
  writeFileSync(join(root, 'Cargo.lock'), 'version = 4\n\n[[package]]\nname = "drover-presentation"\nversion = "0.0.0"\n');
  writeFileSync(join(root, CRATE, 'Cargo.toml'), `[package]\nname = "drover-presentation"\nversion = "0.0.0"\nedition = "2024"\n\n[[bench]]\nname = "speed"\npath = "${source}"\nharness = false\n`);
  writeFileSync(join(root, CRATE, 'src/lib.rs'), '');
  writeFileSync(join(root, CRATE, source), speed);
};

const repository = () => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'bench-')));
  const git = (...args) => execFileSync('git', ['-c', 'user.name=bench', '-c', 'user.email=bench@localhost', '-c', 'commit.gpgsign=false', ...args], { cwd: root, encoding: 'utf8', stdio: 'pipe' }).trim();
  const commit = (message) => {
    git('add', '.');
    git('commit', '--quiet', '--allow-empty', '-m', message);
    return git('rev-parse', 'HEAD');
  };
  const work = join(root, 'target/bench');
  const left = (id) => {
    writeFileSync(join(work, `${id}.${DEAD}`), '');
    git('worktree', 'add', '--quiet', '--detach', join(work, id, 'base'));
  };
  const isClean = () => {
    assert.deepEqual(readdirSync(work), []);
    assert.equal(git('worktree', 'list').split('\n').length, 1);
  };
  git('init', '--quiet');
  mkdirSync(work, { recursive: true });
  mkdirSync(join(root, 'scripts'));
  writeFileSync(join(root, '.gitignore'), 'target/\n');
  cpSync(fileURLToPath(new URL('./bench.mjs', import.meta.url)), join(root, 'scripts/bench.mjs'));
  return { root, work, git, commit, left, isClean };
};

const bench = (root, base, env = {}) =>
  new Promise((done, fail) => {
    const run = spawn(process.execPath, ['scripts/bench.mjs', '--base', base], { cwd: root, env: { ...process.env, ...env } });
    let text = '';
    for (const stream of [run.stdout, run.stderr]) stream.setEncoding('utf8').on('data', (more) => { text += more; });
    run.on('error', fail);
    run.on('close', (code) => done({ code, text }));
  });

const commits = { given: 'g', 'origin/main': 'm', 'HEAD^': 'p' };
const resolve = (rev) => commits[rev] ?? '';

test('the base is the given commit, else main, else the commit before', () => {
  assert.equal(pickBase('given', 'h', resolve), 'g');
  assert.equal(pickBase(undefined, 'h', resolve), 'm');
  assert.equal(pickBase('given', 'g', resolve), 'm');
  assert.equal(pickBase(undefined, 'm', resolve), 'p');
  assert.throws(() => pickBase('gone', 'h', resolve), /no commit gone here/);
});

test('each benchmark keeps its fastest run', () => {
  const best = new Map();
  keepFastest(best, readRun('head', output(times({ rows: 120, diff: 50 }))));
  keepFastest(best, readRun('head', output(times({ rows: 100, diff: 70 }))));
  assert.deepEqual(best, times({ rows: 100, diff: 50 }));
});

test('output that is not a time is refused', () => {
  assert.throws(() => readRun('head', ''), /not a benchmark line/);
  assert.throws(() => readRun('head', 'rows 0'), /not a benchmark line/);
  assert.throws(() => readRun('head', 'rows fast'), /not a benchmark line/);
});

test('10% slower passes and anything over it fails', () => {
  assert.equal(compare(times(), times({ rows: 1100, diff: 400 })).slow, 0);
  const { lines, slow } = compare(times(), times({ rows: 1101 }));
  assert.equal(slow, 1);
  assert.equal(lines.length, PROTECTED.length);
  assert.match(lines[PROTECTED.indexOf('rows')], /^rows .*over 10% slower$/);
});

test('a run that does not time every protected benchmark once is refused', () => {
  for (const name of PROTECTED) {
    assert.throws(() => readRun('base', output(without(name))), new RegExp(`the base .*missing \\[${name}\\], repeated \\[\\]`));
    assert.throws(() => readRun('head', output(times(), [[name, 900]])), new RegExp(`the head .*missing \\[\\], repeated \\[${name}\\]`));
  }
  const renamed = output(without('refresh'), [['reload', 1000]]);
  assert.throws(() => readRun('head', renamed), /missing \[refresh\], repeated \[\], unknown \[reload\]/);
  assert.throws(() => readRun('head', output(times(), [['extra', 1000]])), /unknown \[extra\]/);
});

test('other rounds never make up for an incomplete or duplicate run', () => {
  const racing = (side, text) => () => {
    let round = 0;
    return race((turn) => (turn === side ? text(round++) : output(times())), () => {});
  };
  for (const side of ['base', 'head']) {
    assert.throws(racing(side, (round) => output(without(PROTECTED[round % PROTECTED.length]))), new RegExp(`the ${side} .*missing \\[decode\\]`));
    assert.throws(racing(side, (round) => output(round === 14 ? without('diff') : times())), new RegExp(`the ${side} .*missing \\[diff\\]`));
    assert.throws(racing(side, () => output(times({ rows: 2000 }), [['rows', 1]])), new RegExp(`the ${side} .*repeated \\[rows\\]`));
  }
});

test('a slow result is measured three times before it fails', () => {
  const racing = (rows) => {
    const said = [];
    let run = 0;
    const code = race((side) => output(times(side === 'head' ? { rows: rows(run++) } : {})), (text) => said.push(text));
    return [code, said.length];
  };
  assert.deepEqual(racing(() => 1000), [0, 1]);
  assert.deepEqual(racing((run) => (run < 15 ? 2000 : 1000)), [0, 2]);
  assert.deepEqual(racing(() => 2000), [1, 3]);
});

test("the base runs this checkout's bench or none", async () => {
  const work = mkdtempSync(join(tmpdir(), 'bench-'));
  const [root, base] = ['root', 'base'].map((side) => {
    mkdirSync(join(work, side, CRATE, 'tests/bench'), { recursive: true });
    writeFileSync(join(work, side, CRATE, 'tests/bench/speed.rs'), side);
    writeFileSync(join(work, side, CRATE, 'tests/bench', `${side}.rs`), side);
    writeFileSync(join(work, side, CRATE, 'Cargo.toml'), '[package]\n');
    return join(work, side);
  });
  const built = [];
  const compile = (works) => async (dir) => {
    built.push([readFileSync(join(dir, CRATE, 'tests/bench/speed.rs'), 'utf8'), ...readdirSync(join(dir, CRATE, 'tests/bench')).sort()]);
    if (!works) throw new Error('old API');
    return 'binary';
  };
  try {
    assert.equal(await buildBase(base, 'target', root, compile(true)), 'binary');
    assert.match(readFileSync(join(base, CRATE, 'Cargo.toml'), 'utf8'), /name = "speed"/);
    await assert.rejects(buildBase(base, 'target', root, compile(false)), /cannot be compared/);
    assert.deepEqual(built, Array(2).fill(['root', 'root.rs', 'speed.rs']));
  } finally {
    rmSync(work, { recursive: true });
  }
});

test('base and head never share a binary through CARGO_BUILD_BUILD_DIR', async () => {
  const work = mkdtempSync(join(tmpdir(), 'bench-'));
  const inherited = process.env.CARGO_BUILD_BUILD_DIR;
  const sides = ['base', 'head'];
  for (const side of sides) checkout(join(work, side), `fn main() { print!("${side}"); }\n`);
  process.env.CARGO_BUILD_BUILD_DIR = join(work, 'shared');
  try {
    const binaries = [];
    for (const side of sides) binaries.push(await build(join(work, side), join(work, `target-${side}`)));
    assert.notEqual(binaries[0], binaries[1]);
    assert.deepEqual(binaries.map((binary) => execFileSync(binary, { encoding: 'utf8' })), sides);
  } finally {
    if (inherited === undefined) delete process.env.CARGO_BUILD_BUILD_DIR;
    else process.env.CARGO_BUILD_BUILD_DIR = inherited;
    rmSync(work, { recursive: true });
  }
});

test('a base whose speed bench is another file is refused', async () => {
  const work = mkdtempSync(join(tmpdir(), 'bench-'));
  const [root, base] = [join(work, 'root'), join(work, 'base')];
  checkout(root, 'fn main() { does not build }\n');
  checkout(base, 'fn main() { print!("old work"); }\n', 'old.rs');
  try {
    await assert.rejects(buildBase(base, join(work, 'target'), root), ({ message, cause }) => {
      assert.match(message, /cannot be compared/);
      assert.match(cause.message, /is built from .*old\.rs, not .*tests\/bench\/speed\.rs/);
      return true;
    });
  } finally {
    rmSync(work, { recursive: true });
  }
});

test('a failed build is reported only after the other build has ended', async () => {
  const work = mkdtempSync(join(tmpdir(), 'bench-'));
  const sides = ['base', 'head'];
  for (const side of sides) checkout(join(work, side), '');
  try {
    for (const failing of sides) {
      const ends = {};
      const compile = (dir) => new Promise((done, fail) => { ends[dir.endsWith('base') ? 'base' : 'head'] = { done, fail }; });
      let over = false;
      const both = buildSides(join(work, 'base'), work, join(work, 'head'), compile);
      const ended = assert.rejects(both, ({ errors }) => errors.length === 1).finally(() => { over = true; });
      ends[failing].fail(new Error('does not build'));
      await new Promise((turn) => { setImmediate(turn); });
      assert.equal(over, false, `a failed ${failing} did not wait for the other build`);
      ends[sides.find((side) => side !== failing)].done('binary');
      await ended;
    }
  } finally {
    rmSync(work, { recursive: true });
  }
});

test('a base that cannot be built leaves nothing behind while the head still builds', async () => {
  const { root, commit, isClean } = repository();
  try {
    const base = commit('no crates');
    checkout(root, 'fn main() {}\n');
    commit('head');
    const { code, text } = await bench(root, base);
    assert.equal(code, 1, text);
    assert.match(text, /do not both build/);
    isClean();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('two runs that find the same dead run remove it once', () => {
  const { root, work, git, commit, left, isClean } = repository();
  const removals = [];
  const counted = (...args) => {
    if (args[1] === 'remove') removals.push(args.at(-1));
    return git(...args);
  };
  const dead = (pid) => pid !== DEAD;
  const other = () => dropDead(counted, work, dead);
  try {
    commit('head');
    left('run-found');
    dropDead(counted, work, (pid) => {
      if (pid === DEAD) other();
      return dead(pid);
    });
    isClean();
    left('run-claimed');
    let met = false;
    dropDead((...args) => {
      if (!met) {
        met = true;
        other();
        assert.deepEqual(readdirSync(work), ['run-claimed', `run-claimed.${process.pid}`]);
      }
      return counted(...args);
    }, work, dead);
    isClean();
    assert.deepEqual(removals, ['run-found', 'run-claimed'].map((id) => join(work, id, 'base')));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('a cleanup that was itself killed is finished by the next run', () => {
  const { root, work, git, commit, left, isClean } = repository();
  const killed = () => { throw new Error('killed'); };
  try {
    commit('head');
    left('run-half');
    assert.throws(() => dropDead(killed, work, (pid) => pid !== DEAD), /killed/);
    renameSync(join(work, `run-half.${process.pid}`), join(work, `run-half.${DEAD}`));
    dropDead(git, work, (pid) => pid !== DEAD);
    isClean();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

const SPEED = `use std::io::{Read, Write};
fn main() -> std::io::Result<()> {
    let mut meeting = std::net::TcpStream::connect(std::env::var("MEETING").unwrap())?;
    meeting.write_all(std::env::var("NAME").unwrap().as_bytes())?;
    meeting.read_to_string(&mut String::new())?;
    for name in "${PROTECTED.join(' ')}".split(' ') {
        println!("{name} {}", drover_presentation::NANOS);
    }
    Ok(())
}
`;

const meeting = (count) => {
  const arrived = new Set();
  const waiting = [];
  let open = false;
  const release = () => {
    open = true;
    for (const socket of waiting.splice(0)) socket.end();
  };
  const server = createServer((socket) => {
    socket.on('error', () => {});
    socket.once('data', (name) => {
      arrived.add(String(name));
      waiting.push(socket);
      if (open || arrived.size === count) release();
    });
  });
  return { server, release };
};

test('overlapping runs keep their own base and leave nothing behind', async () => {
  const { root, git, commit, left, isClean } = repository();
  const { server, release } = meeting(2);
  try {
    checkout(root, SPEED);
    const bases = Object.fromEntries([['fast', 500], ['even', 1000], ['slow', 2000]].map(([name, nanos]) => {
      writeFileSync(join(root, CRATE, 'src/lib.rs'), `pub const NANOS: u64 = ${nanos};\n`);
      return [name, commit(name)];
    }));
    git('checkout', '--quiet', '--detach', bases.even);
    commit('head');
    for (const id of ['run-a', 'run-b', 'run-c']) left(id);
    await new Promise((done) => { server.listen(0, '127.0.0.1', done); });
    const MEETING = `127.0.0.1:${server.address().port}`;
    const start = (NAME) => bench(root, bases[NAME], { MEETING, NAME }).finally(release);
    const [fast, slow] = await Promise.all([start('fast'), start('slow')]);
    assert.match(fast.text, new RegExp(`base ${bases.fast} [^]*rows +base 500 ns, head 1000 ns`));
    assert.equal(fast.code, 1, fast.text);
    assert.match(slow.text, new RegExp(`base ${bases.slow} [^]*rows +base 2000 ns, head 1000 ns`));
    assert.equal(slow.code, 0, slow.text);
    isClean();
  } finally {
    release();
    server.close();
    rmSync(root, { recursive: true, force: true });
  }
});
