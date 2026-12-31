// Usage: node scripts/browser.mjs [chromium|webkit] [width] [part]. Each feature's checks sit beside its code.
import {existsSync,readdirSync} from 'node:fs';
import {browser,mode,page,state,width} from './browser/kit.mjs';
import {actions} from './browser/tour.mjs';

const web=new URL('../crates/drover-web/src/web/',import.meta.url);
const parts={tour:[actions]};
for(const entry of readdirSync(web,{withFileTypes:true}).filter(entry=>entry.isDirectory()).sort((a,b)=>a.name<b.name?-1:1)){
  const file=new URL(entry.name+'/browser.mjs',web);
  if(!existsSync(file)) continue;
  for(const [name,checks] of Object.entries((await import(file)).parts??{})) parts[name]=[...parts[name]??[],...checks];
}
const only=process.argv[4];
try{
  if(only&&!parts[only]) throw Error('no part '+only+', only '+Object.keys(parts).join(' '));
  for(const check of new Set(only?parts[only]:Object.values(parts).flat())) await check();
  console.log('ok',mode,width);
}
catch(err){console.log(String(err.stack||err).slice(0,1400),state.errors.slice(0,2),state.requests.slice(-11),(await page.locator('body').innerText()).slice(0,560));process.exitCode=1;}
finally{await browser.close();}
