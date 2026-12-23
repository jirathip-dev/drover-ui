// Node owns the release and visual contract. Native Rust tests exercise all shared decisions.
// Use scripts/browser.mjs to exercise the installed WASM, including forms and confirmations.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {readFileSync as read,readdirSync} from 'node:fs';
import {design,modes} from './design.mjs';
import {board,boardResponse,output,patch} from './mock-board.mjs';

const html=read('dist/index.html','utf8');
const css=read('dist/board.css','utf8');
const manifest=JSON.parse(read('dist/manifest.webmanifest','utf8'));
const lightness=hex=>hex.match(/../g).map(v=>parseInt(v,16)/255)
  .map(v=>v<=0.04045?v/12.92:((v+0.055)/1.055)**2.4)
  .reduce((sum,v,i)=>sum+v*[.2126,.7152,.0722][i],0);
for(const mode of modes){
  const palette=design[mode];
  for(const role of ['text','muted','reference','role','model','success','warning','error']){
    for(const base of ['background','surface','code']){
      test(mode+' '+role+' legible on '+base,()=>{
        const a=lightness(palette[role]),b=lightness(palette[base]);
        assert((Math.max(a,b)+.05)/(Math.min(a,b)+.05)>=4.5,role+' has insufficient contrast');
      });
    }
  }
}
test('styles honor motion preferences, flexible columns and zoom',()=>{
  assert.match(css,/@media\(prefers-reduced-motion:no-preference\)\{\.activity i\{animation:/);
  assert.match(css,/grid-template-columns:repeat\(2,minmax\(0,1fr\)\)/);
  assert.doesNotMatch(html,/maximum-scale|user-scalable=no/);
  assert.deepEqual(design.space,{inline:8,row:12,sheet:16});
  assert.deepEqual(design.activity,{bars:3,cycleMs:900,staleSeconds:45});
});
test('WASM entry point, service worker and icons have distinct roles',async()=>{
  const root=readdirSync('dist');
  assert.deepEqual(root.filter(n=>n.endsWith('.js')),['drover_web.js']);
  assert(!root.some(n=>n.includes('scene')||n==='packs'));
  const bundle=await WebAssembly.compile(read('dist/drover_web_bg.wasm'));
  assert(WebAssembly.Module.exports(bundle).some(e=>e.name==='__wbindgen_start'));
  assert.equal(manifest.display,'standalone');
  assert.deepEqual(manifest.shortcuts.map(s=>s.url),['/#queue','/#events','/#lanes','/#jobs']);
  for(const mode of modes){
    const icon='favicon-'+mode+'.png';
    assert(html.includes(icon));
    const file=read('dist/'+icon);
    assert.equal(file.readUInt32BE(16),16);assert.equal(file.readUInt32BE(20),16);
  }
});
test('synthetic renderer inputs cover every tab and bounded history',()=>{
  const state={board,tail:output};
  for(const endpoint of ['status','stats','queue','jobs','lanes','asks','events','setup','issues','repos/atlas/issues','repos/atlas/prs']){
    assert(boardResponse(state,'/'+endpoint,new URLSearchParams()));
  }
  const previous=boardResponse(state,'/events',new URLSearchParams({before_seq:1100}));
  assert(previous.every(e=>e.seq<1100));
  assert.equal(boardResponse(state,'/lanes/test/tail').tail,output);
  assert.equal(boardResponse(state,'/repos/atlas/prs/1/diff').diff,patch);
  assert.deepEqual(board.queue[1].blocked_by,[1,50]);
  assert.equal(board.recent_done[0].issue,50);
});

import {checkAdapters} from "./parity.mjs";

test("adapters reject appearance and behavioral drift",()=>{
  const cases = [
    ["Views/Presentation.swift","sheet: CGFloat = 16","sheet: CGFloat = 8",/Swift sheet/],
    ["Views/ActivityText.swift",'case "keyword": colors.purple','case "keyword": colors.link',/Swift keyword/],
    ["ui/activity.rs",'"type" => hsla(p.cyan)','"type" => hsla(p.fg)',/GPUI type/],
    ["src/presentation.rs","fleet::active_check(","local_check(",/must use fleet::active_check/],
    ["src/web/mod.rs","<i/><i/><i/>","<i/>",/Web bars/],
    ["Views/QueueLinks.swift","queueRails(","legacyPairs(",/queueRails/],
    ["Views/JobsSheet.swift",".boardSheet(item: $model.selectedJob, model: model)",".sheet(item: $model.selectedJob)",/must use boardSheet/],
    ["Views/BoardSheet.swift","content().modifier(SheetNotice(model: model))","content()",/Swift sheets must show notices/],
    ["ui/sheets.rs","self.toast(ToastPlace::Sheet)","self.toast(ToastPlace::Board)",/GPUI sheets must show notices/],
    ["web/queue.rs","work::queue_status(","local_queue(",/work::queue_status/],
    ["src/web/sheets/issue.rs","work::checks(","other_checks(",/work::checks/],
    ["ui/shell.rs","use ",'.child("drover")\nuse ',/repeats the launcher/]
  ];
  for(const [suffix,from,to,message] of cases){
    assert.throws(()=>checkAdapters(name=>{
      const original=read(name,"utf8");
      return name.endsWith(suffix)? original.replace(from,to):original;
    }),message,suffix);
  }
});
test('a failed TestFlight run names a signing cause only when Apple reported one',()=>{
  const source=read('scripts/testflight.sh','utf8').match(/^explain\(\) \{\n[\s\S]*?^\}$/m)[0];
  const explain=log=>execFileSync('bash',['-c',
    `set -euo pipefail; bundle=com.example.app; LOG=$(mktemp); trap 'rm -f "$LOG"' EXIT; cat > "$LOG"; ${source}; explain 2>&1`],
    {input:log,encoding:'utf8'});
  const signed=[
    'Entitlements:',
    '    "aps-environment" = production;',
    '    "com.apple.security.application-groups" = ( "group.com.example.app" );',
    'ProcessProductPackaging Drover.entitlements',
    'note: No signing certificate check needed',
  ].join('\n');
  assert.equal(explain(signed+'\nerror: exportArchive: Upload failed'),'');
  assert.equal(explain(signed+"\nBoard.swift:4:2: error: cannot find 'appGroup' in scope"),'');
  for(const cause of [
    "No profiles for 'com.example.app.widgets' were found",
    'Provisioning profile "Drover" doesn\'t support the group.com.example.app App Group.',
    'Provisioning profile "Drover" doesn\'t include the aps-environment entitlement.',
    '"Drover" requires a provisioning profile with the App Groups and Push Notifications features.',
  ]) assert.match(explain(signed+'\nDrover.xcodeproj: error: '+cause),/Create the App Group group\.com\.example\.app/);
  const key=explain(signed+'\nerror: exportArchive: Cloud signing permission error');
  assert.match(key,/Admin role/);
  assert.doesNotMatch(key,/App Group/);
});
