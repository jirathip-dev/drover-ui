import { basename, dirname, join, matchesGlob } from 'node:path';

const PLAIN = /^(?:\s|&&|(?:[\w@%+=:,./*?{}-]|'[^']*'|"[^"$`\\]*"))*$/;
const ENDS = /^(?:cd|pushd|builtin|command|env|exit|exec|return|set|trap|alias|eval|export|source|\.)$/;
const NODE_FLAG = /^--(?:test-reporter(?:-destination)?=.+|test-(?:timeout|concurrency)=\d+|no-warnings|enable-source-maps|experimental-test-coverage)$/;
const PYTHON_FLAG = /^-[BEIsuq]+$/;
const DISCOVER_FLAG = /^(?:-[vqbfc]|--(?:verbose|quiet|buffer|failfast|catch|locals))$/;
const DISCOVER_OPTIONS = { '-s': 'start', '--start-directory': 'start', '-p': 'pattern', '--pattern': 'pattern', '-t': 'top', '--top-level-directory': 'top' };

const nodeTests = (words) => {
  const first = words.findIndex((word) => !word.startsWith('-'));
  const flags = words.slice(0, first);
  const paths = words.slice(first);
  const plain = first >= 0 && flags.includes('--test') && flags.every((flag) => flag === '--test' || NODE_FLAG.test(flag));
  return plain && paths.every((path) => /^[\w./-]+$/.test(path) && !path.startsWith('-')) ? (path) => paths.includes(path) : undefined;
};

const pythonTests = (words) => {
  const module = words.indexOf('-m');
  if (module < 0 || !words.slice(0, module).every((word) => PYTHON_FLAG.test(word)) || words.slice(module + 1, module + 3).join(' ') !== 'unittest discover') return undefined;
  const options = { start: '.', pattern: 'test*.py' };
  const rest = words.slice(module + 3);
  while (rest.length) {
    const word = rest.shift();
    if (DISCOVER_FLAG.test(word)) continue;
    const [, long, value] = word.match(/^(--[\w-]+)=(.*)$/) ?? [];
    const option = DISCOVER_OPTIONS[long ?? word];
    if (!option || (long === undefined && !rest.length)) return undefined;
    options[option] = value ?? rest.shift();
  }
  return (path) => dirname(path) === join(options.start) && matchesGlob(basename(path), options.pattern);
};

export const testedBy = (run) => {
  if (!PLAIN.test(run) || /\n/.test(run.trim())) return [];
  const commands = (run.match(/(?:'[^']*'|"[^"]*"|[^&'"])+/g) ?? []).map((command) => (command.match(/(?:'[^']*'|"[^"]*"|[^\s'"])+/g) ?? []).map((word) => word.replace(/'([^']*)'|"([^"]*)"/g, '$1$2')));
  const found = [];
  for (const words of commands) {
    const start = words.findIndex((word) => !/^\w+=/.test(word));
    const [program, ...rest] = words.slice(start);
    if (start < 0 || ENDS.test(program)) break;
    if (words.slice(0, start).some((word) => /^(?:NODE|PYTHON)/.test(word))) continue;
    if (program === 'node') found.push(nodeTests(rest));
    if (/^python3?$/.test(program)) found.push(pythonTests(rest));
  }
  return found.filter(Boolean);
};
