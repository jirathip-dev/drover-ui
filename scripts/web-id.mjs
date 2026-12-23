import { createHash } from 'node:crypto';
import { readFileSync as read, readdirSync, writeFileSync as write } from 'node:fs';

const hash = createHash('sha256');
for (const name of ['index.html', 'board.css', 'drover_web.js', 'drover_web_bg.wasm']) hash.update(read('dist/'+name));
// A checked-in bundle must be rebuilt whenever a compiled input changes.
for (const dir of ['crates/drover-web', 'crates/drover-client', 'crates/drover-protocol', 'crates/drover-presentation']) {
  for (const file of readdirSync(dir, {recursive:true}).filter(f=>f==='Cargo.toml'||(f.startsWith("src/")&&f.endsWith(".rs"))).sort()){
    hash.update(dir+'/'+file).update(read(dir+'/'+file));
  }
}
hash.update(read("Cargo.toml")).update(read("Cargo.lock"));
const id = hash.digest('hex').slice(0, 32)+'\n';
if (process.argv.includes('--write')) write('dist/build-id.txt',id);
else if (read('dist/build-id.txt','utf8') !== id) throw Error('Rebuild the release bundle with scripts/build-web.sh');
