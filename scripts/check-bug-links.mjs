import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { linksOf } from './bug-links/tree.mjs';

const GATE = '.gatekeeper/gates/bug-links.toml';
const CLOSES = /\b(?:fix(?:e[sd])?|close[sd]?|resolve[sd]?):? +#(\d+)/gi;

export const issuesOf = ({ subject, body }) => new Set([
  ...[...subject.matchAll(/#(\d+)\b/g)].map((found) => Number(found[1])),
  ...[...body.matchAll(CLOSES)].map((found) => Number(found[1])),
]);

export const notBugs = ({ body }) => new Set(
  [...body.matchAll(/^[ \t]*Not-a-bug: +#(\d+)[ \t]+\S.*$/gm)].map((found) => Number(found[1])),
);

export const problems = (commits, linked) => {
  if (!commits.length) return [];
  const issues = new Map();
  const cleared = new Set();
  for (const commit of commits) {
    for (const issue of issuesOf(commit)) issues.set(issue, commit.sha);
    for (const issue of notBugs(commit)) cleared.add(issue);
  }
  if (!issues.size) return ['no commit names its issue: end one subject with (#<issue>), so that its bug test can be checked'];
  return [...issues]
    .filter(([issue]) => !linked.has(issue) && !cleared.has(issue))
    .map(([issue, sha]) => `${sha.slice(0, 12)} names #${issue}, which has no running bug_${issue}_<law> test and no bug-${issue}.toml seed`);
};

export const lost = (before, after) => [...before]
  .filter((issue) => !after.has(issue))
  .map((issue) => `#${issue} loses its last bug test: keep a running bug_${issue}_<law> test or add a bug-${issue}.toml seed`);

const main = (args) => {
  const root = resolve('.');
  const git = (...rest) => execFileSync('git', rest, { cwd: root, encoding: 'utf8', maxBuffer: 2 ** 28 });
  assert(args.length === 0 || (args.length === 2 && args[0] === '--base'), 'usage: check-bug-links.mjs [--base <commit>]');
  if (!args.length) {
    console.log('bug links: no base, so no commits to check');
    return;
  }
  const [, base] = args;
  const gated = (commit) => git('ls-tree', '--name-only', commit, '--', GATE).trim() !== '';
  const linksAt = (commit) => {
    const tree = mkdtempSync(join(realpathSync(tmpdir()), 'bug-links-tree-'));
    try {
      const archive = execFileSync('git', ['archive', '--format=tar', commit, '--', '.', ':!dist'], { cwd: root, maxBuffer: 2 ** 30 });
      execFileSync('tar', ['-x', '-C', tree], { input: archive });
      return linksOf(tree);
    } finally {
      rmSync(tree, { recursive: true, force: true });
    }
  };
  const all = git('log', '--no-merges', '-z', '--format=%H%n%s%n%b', `${base}..HEAD`)
    .split('\0')
    .filter(Boolean)
    .map((entry) => {
      const [sha, subject, ...body] = entry.split('\n');
      return { sha, subject, body: body.join('\n') };
    });
  const commits = gated(base) ? all : all.filter(({ sha }) => gated(sha));
  const linked = linksAt('HEAD');
  const found = [...problems(commits, linked), ...lost(linksAt(git('merge-base', base, 'HEAD').trim()), linked)];
  for (const problem of found) console.error(`bug links: ${problem}`);
  if (found.length) process.exitCode = 1;
  else console.log(`bug links: ${commits.length} commits checked against ${linked.size} linked bugs`);
};

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
