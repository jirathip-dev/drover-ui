import { node, nodeImports, nodeInterferes } from './node.mjs';
import { python, pythonImports, pythonInterferes } from './python.mjs';
import { swift } from './swift.mjs';

const LANGUAGES = [
  [/(?:^|\/)Tests\/.*\.swift$/, swift],
  [/(?:^|\/)test_[^/]*\.py$/, python],
  [/\.test\.[cm]?[jt]sx?$/, node],
];
const LOADED = [
  [/\.py$/, pythonImports, pythonInterferes],
  [/\.[cm]?[jt]sx?$/, nodeImports, nodeInterferes],
];

export const linksIn = (path, text) => {
  const [, declared] = LANGUAGES.find(([name]) => name.test(path)) ?? [];
  return declared ? declared(text) : [];
};

export const undisturbed = (path, files, read) => {
  const [name, importsIn, interferes] = LOADED.find(([ending]) => ending.test(path)) ?? [];
  if (!name) return true;
  const loaded = new Set([path]);
  for (const at of loaded) {
    for (const next of importsIn(at, read(at))) if (name.test(next) && files.includes(next)) loaded.add(next);
  }
  loaded.delete(path);
  return [...loaded].every((at) => !interferes(read(at)));
};
