import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';

const READ = `
import json, sys, tomllib
def read(text):
    try:
        document = tomllib.loads(text, parse_float=str)
    except (ValueError, RecursionError):
        return {"document": None, "seeded": False}
    seed = document.get("seed")
    return {"document": document, "seeded": type(seed) is int and 0 <= seed < 2**64}
json.dump([read(text) for text in json.load(sys.stdin)], sys.stdout, default=str)
`;

export const readToml = (texts) => {
  if (!texts.length) return [];
  const { status, stdout, stderr, error } = spawnSync('python3', ['-I', '-c', READ], { input: JSON.stringify(texts), encoding: 'utf8', maxBuffer: 2 ** 28 });
  assert(status === 0, `python3 with tomllib (3.11 or newer) cannot read TOML: ${error?.message ?? stderr}`);
  return JSON.parse(stdout);
};
