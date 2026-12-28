// Node owns the release and visual contract. Native Rust tests exercise all shared decisions.
// Use scripts/browser.mjs to exercise the installed WASM, including forms and confirmations.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {readFileSync as read,readdirSync} from 'node:fs';
import {inflateSync} from 'node:zlib';
import {design,modes} from './design.mjs';
import {board,boardResponse,output,patch} from './mock-board.mjs';

const html=read('dist/index.html','utf8');
const css=read('dist/board.css','utf8');
const manifest=JSON.parse(read('dist/manifest.webmanifest','utf8'));
const pixels=png=>{
  const width=png.readUInt32BE(16),height=png.readUInt32BE(20),chunks=[];
  assert.deepEqual([...png.subarray(24,26)],[8,2],'expects opaque 8-bit RGB');
  for(let at=8;at<png.length;at+=png.readUInt32BE(at)+12){
    if(png.toString('latin1',at+4,at+8)==='IDAT') chunks.push(png.subarray(at+8,at+8+png.readUInt32BE(at)));
  }
  const raw=inflateSync(Buffer.concat(chunks)),stride=width*3,out=Buffer.alloc(stride*height);
  for(let y=0,to=0;y<height;y++){
    const filter=raw[y*(stride+1)];
    for(let x=0;x<stride;x++,to++){
      const a=x>2?out[to-3]:0,b=y?out[to-stride]:0,c=x>2&&y?out[to-stride-3]:0;
      const da=Math.abs(b-c),db=Math.abs(a-c),dc=Math.abs(a+b-2*c);
      const guess=filter===0?0:filter===1?a:filter===2?b:filter===3?(a+b)>>1:da<=db&&da<=dc?a:db<=dc?b:c;
      out[to]=raw[to+y+1]+guess;
    }
  }
  return (x,y)=>{
    const from=(Math.floor(y*height)*width+Math.floor(x*width))*3;
    return '#'+out.toString('hex',from,from+3);
  };
};
const lightness=hex=>hex.match(/../g).map(v=>parseInt(v,16)/255)
  .map(v=>v<=0.04045?v/12.92:((v+0.055)/1.055)**2.4)
  .reduce((sum,v,i)=>sum+v*[.2126,.7152,.0722][i],0);
for(const mode of modes){
  const palette=design[mode];
  for(const role of ['text','muted','reference','build','fix','role','model','success','need','error']){
    for(const base of ['background','surface','raised','raisedEnd','code']){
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
test('stages use the approved colors',()=>{
  const roles=['build','fix','role','model','success','need','background'];
  const approved={
    dark:['8ab8f2','ee9bc8','b9a6f7','6dd0c6','8fd09b','f0b45c','161616'],
    light:['1f5fb0','a8357c','6846b8','0b6b6b','2b7040','94580d','f6f5f4'],
  };
  for(const mode of modes) assert.deepEqual(roles.map(role=>design[mode][role]),approved[mode],mode);
});
test('WASM entry point, service worker and icons have distinct roles',async()=>{
  const root=readdirSync('dist');
  assert.deepEqual(root.filter(n=>n.endsWith('.js')),['drover_web.js']);
  assert(!root.some(n=>n.includes('scene')||n==='packs'));
  const bundle=await WebAssembly.compile(read('dist/drover_web_bg.wasm'));
  assert(WebAssembly.Module.exports(bundle).some(e=>e.name==='__wbindgen_start'));
  assert.equal(manifest.display,'standalone');
  assert.deepEqual(manifest.shortcuts.map(s=>s.url),['/#fleet','/#queue','/#events','/#lanes','/#jobs']);
  for(const mode of modes){
    const icon='favicon-'+mode+'.png';
    assert(html.includes('sizes="32x32" media="(prefers-color-scheme: '+mode+')" href="/'+icon+'"'));
    const file=read('dist/'+icon);
    assert.equal(file.readUInt32BE(16),32);assert.equal(file.readUInt32BE(20),32);
  }
});
const pets=['bunny','drop','horse','sheepdog'];
test('every icon is drawn from the approved horse and no old logo is left',()=>{
  const catalog='apple/App/Drover/Assets.xcassets/';
  assert.deepEqual(readdirSync('assets/logo').sort(),['drover-dark.svg','drover-light.svg','drover-menubar.svg']);
  assert.deepEqual(readdirSync('dist').filter(n=>n.endsWith('.png')).sort(),
    ['favicon-dark.png','favicon-light.png','icon-180.png','icon-192.png','icon-512.png',...pets.map(id=>'pet-'+id+'.png')]);
  for(const id of pets){
    const sheet=read('dist/pet-'+id+'.png');
    assert.deepEqual([sheet.readUInt32BE(16),sheet.readUInt32BE(20)],[1536,1872],id);
  }
  assert.deepEqual(readdirSync(catalog,{recursive:true}).filter(n=>n.endsWith('.png')).sort(),
    ['AppIcon.appiconset/icon-dark.png','AppIcon.appiconset/icon-light.png','AppIconDark.appiconset/icon-dark.png','AppIconLight.appiconset/icon-light.png']);
  const drawn={light:['dist/favicon-light.png','dist/icon-180.png','dist/icon-192.png','dist/icon-512.png',catalog+'AppIcon.appiconset/icon-light.png',catalog+'AppIconLight.appiconset/icon-light.png'],
    dark:['dist/favicon-dark.png',catalog+'AppIcon.appiconset/icon-dark.png',catalog+'AppIconDark.appiconset/icon-dark.png']};
  for(const [mode,files] of Object.entries(drawn)){
    const svg=read('assets/logo/drover-'+mode+'.svg','utf8');
    const face=svg.match(/<path d="M50 24[^>]*fill="(#\w{6})"/)[1],nose=svg.match(/<path d="M50 65[^>]*fill="(#\w{6})"/)[1];
    for(const file of files){
      const at=pixels(read(file));
      assert.equal(at(.5,.55),face,file+' face');
      assert.equal(at(.5,.8),nose,file+' nose');
    }
  }
});
test('the iPhone icon follows the phone or stays light or dark',()=>{
  const catalog='apple/App/Drover/Assets.xcassets/';
  const icons=name=>JSON.parse(read(catalog+name+'.appiconset/Contents.json','utf8')).images.map(i=>[i.appearances?.[0].value??'any',i.filename]);
  assert.deepEqual(icons('AppIcon'),[['any','icon-light.png'],['dark','icon-dark.png']]);
  assert.deepEqual(icons('AppIconLight'),[['any','icon-light.png'],['dark','icon-light.png']]);
  assert.deepEqual(icons('AppIconDark'),[['any','icon-dark.png'],['dark','icon-dark.png']]);
  const names=[...read('apple/Sources/DroverUI/Model/AppIcon.swift','utf8').matchAll(/"(AppIcon\w+)"/g)].map(m=>m[1]).join(' ');
  const project=read('apple/App/Drover.xcodeproj/project.pbxproj','utf8');
  const built=[...project.matchAll(/ALTERNATE_APPICON_NAMES\[sdk=iphone\*\]" = "([^"]*)"/g)].map(m=>m[1]);
  assert.deepEqual(built,[names,names]);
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
  assert.equal(boardResponse({board,patch:'large'},'/repos/atlas/prs/1/diff').diff,'large');
  assert.deepEqual(board.queue[1].blocked_by,[1,50]);
  assert.equal(board.recent_done[0].issue,50);
});

import {checkAdapters} from "./parity.mjs";

test("adapters reject appearance and behavioral drift",()=>{
  const cases = [
    ["Views/Presentation.swift",".help(Text(verbatim: signal.label))","",/must show states with/],
    ["src/web/mod.rs","aria-label=mark.label.clone() title=mark.label","",/must show states with/],
    ["ui/style.rs",".aria_label(tip.clone())","",/must show states with/],
    ["ui/events.rs","signal::event_row(","local_row(",/must show states with/],
    ["Views/Presentation.swift","sheet: CGFloat = 16","sheet: CGFloat = 8",/Swift sheet/],
    ["Views/ActivityText.swift",'case "keyword": colors.purple','case "keyword": colors.link',/Swift keyword/],
    ["ui/activity.rs",'"type" => hsla(p.cyan)','"type" => hsla(p.fg)',/GPUI type/],
    ["src/presentation.rs","fleet::active_check(","local_check(",/must use fleet::active_check/],
    ["src/web/mod.rs","<i/><i/><i/>","<i/>",/Web bars/],
    ["Views/QueueLinks.swift","queueRails(","legacyPairs(",/queueRails/],
    ["Views/JobsSheet.swift",".boardSheet(item: $model.selectedJob, model: model)",".sheet(item: $model.selectedJob)",/must use boardSheet/],
    ["Views/BoardSheet.swift","content().modifier(SheetNotice(model: model))","content()",/Swift sheets must show notices/],
    ["ui/sheets.rs","self.toast(ToastPlace::Sheet)","self.toast(ToastPlace::Board)",/GPUI sheets must show notices/],
    ["Model/BoardModel.swift","toastClearsOnRecovery(","localRule(",/Swift toasts must use toastClearsOnRecovery/],
    ["Model/BoardModel.swift","toastTimeoutMs(","localTimeout(",/Swift toasts must use toastTimeoutMs/],
    ["Views/Components.swift","dismissTarget: CGFloat = 44","dismissTarget: CGFloat = 20",/Swift toast dismiss target/],
    ["Model/BoardModel.swift","guard view.shows(repo: lane.repo)","guard lane.isLive",/shared repo filter/],
    ["Views/LanesView.swift","HiddenRepos(model: model)","EmptyView()",/how many repos are hidden/],
    ["src/web/mod.rs","repo_view(s).notice()","local_notice(s)",/repo filter must use repo_view/],
    ["ui/mod.rs",".expire(id)",".dismiss()",/toasts must use \.expire/],
    ["src/web/mod.rs",".recover(",".local(",/toasts must use \.recover/],
    ["dist/board.css",".toast>button{pointer-events:auto;",".toast>button{",/must receive clicks/],
    ["web/queue.rs","bundles::row_status(","local_queue(",/bundles::row_status/],
    ["src/web/sheets/issue.rs","work::checks(","other_checks(",/work::checks/],
    ["web/queue.rs","work.machine.map(badge)","()",/must show machines and hosts/],
    ["ui/queue.rs","status.machine.map(","None::<Badge>.map(",/must show machines and hosts/],
    ["Views/LimitsSheet.swift","presentation?.slots","presentation?.pulls",/must show machines and hosts/],
    ["Views/Presentation.swift","Text(verbatim: spoken)","Text(verbatim: label)",/must show machines and hosts/],
    ["src/web/mod.rs","aria-label=on.spoken>",">",/must show machines and hosts/],
    ["ui/style.rs",".aria_label(on.spoken)","",/must show machines and hosts/],
    ["Views/LanesView.swift","field.spoken != nil ||","",/must show machines and hosts/],
    ["ui/lanes.rs","use ",'const HOST: &str = "Mini";\nuse ',/machine and host text from the shared client/],
    ["web/queue.rs","aria-label=move||heading().spoken","",/must show bundles/],
    ["ui/queue.rs",".aria_label(heading.spoken)","",/must show bundles/],
    ["ui/queue.rs","why.note","String::new()",/must show bundles/],
    ["src/bundles.rs","rails::arrange(","local_order(",/must show bundles/],
    ["Views/QueueLinks.swift","queueLines(","localLines(",/must show bundles/],
    ["Views/QueueLinks.swift","Text(verbatim: heading.spoken)","Text(verbatim: heading.label)",/must show bundles/],
    ["Views/QueueView.swift","ui?.aloneNote","ui?.waitReason",/must show bundles/],
    ["web/queue.rs","use ",'const NAME: &str = "Bundle of";\nuse ',/bundle text from the shared client/],
    ["ui/queue.rs","use ",'const NAME: &str = "in a batch";\nuse ',/bundle text from the shared client/],
    ["ui/shell.rs","use ",'.child("drover")\nuse ',/repeats the launcher/],
    ["dist/board.css",".need{color:var(--need)}",".need,.stale{color:var(--need)}",/amber only for what needs you/],
    ["ui/shell.rs","use ","const LOW: Tone = Tone::Need;\nuse ",/amber only for what needs you/],
    ["src/web/mod.rs","use ","const LOW: Tone = Tone::Need;\nuse ",/amber only for what needs you/],
    ["Views/LimitsSheet.swift","import ","let low = Tone.need\nimport ",/amber only for what needs you/],
    ["src/web/mod.rs","bar.scrolled(","local_bar(",/tab bar must use the shared rule/],
    ["ui/mod.rs","self.tab_bar.scrolled(","local_bar(",/tab bar must use the shared rule/],
    ["Views/RootView.swift",".tabBarMinimizeBehavior(.onScrollDown)","",/tab bar must shrink/],
    ["Views/EventsView.swift",".softCard(look)","",/rows must sit in soft cards/],
    ["web/pets.rs","prefers-reduced-motion","prefers-contrast",/must show the shared Fleet screen/],
    ["ui/fleet.rs","window.is_window_active()","true",/must show the shared Fleet screen/],
    ["ui/fleet.rs","screen.headline(link","local_headline(link",/must show the shared Fleet screen/],
    ["Views/Pets.swift","petPose(","localPose(",/must show the shared Fleet screen/],
    ["Views/FleetView.swift","fresh && !reduce","!reduce",/must show the shared Fleet screen/],
    ["ui/menubar.rs","pets::pose(act, false, 0)","pets::pose(act, true, now)",/must show still pets/],
    ["ui/menubar.rs","use ","fn spin() { self.beat(id, true) }\nuse ",/Nothing may move in the menu bar/],
    ["ui/menubar.rs","window.focus(&this.focus, cx)","cx.notify()",/must keep the keyboard/],
    ["ui/menubar.rs","self.close_menu(window, cx);\n            }","self.menu = false;\n            }",/must close through close_menu/],
    ["ui/menubar.rs","window.focus(&self.more, cx);","",/must close through close_menu/],
    ["web/queue.rs","row_pets::queue(","local_pet(",/must show the shared pet/],
    ["ui/lanes.rs","row_pets::lane(","local_pet(",/must show the shared pet/],
    ["web/pets.rs","mark.icon()","Icon::Pause",/must show the shared pet/],
    ["ui/fleet.rs","self.mark(mark)","div()",/must show the shared pet/],
    ["Views/Pets.swift","markLook(mark: mark)","localLook(mark)",/must show the shared pet/],
    ["ui/lanes.rs","LaneField::full_text","label_of",/must show the model of a lane/],
    ["web/lanes.rs","title=tip","",/must show the model of a lane/],
    ["Views/LanesView.swift","laneModel(lane: lane).map(text(of:))","lane.model",/must show the model of a lane|model text from the shared client/],
    ["Model/BoardModel.swift","($0.full ?? $0.label).localized","$0.label.localized",/must match the model's name and id/],
    ["Views/LanesView.swift","RowPet(model: model, pet: model.pet(for: lane))","",/must show the shared pet/],
    ["web/lanes.rs","testing::rows(","local_tests(",/must show running checks/],
    ["ui/lanes.rs","testing::rows(","local_tests(",/must show running checks/],
    ["web/mod.rs","testing::lanes_count","live_lanes",/must show running checks/],
    ["ui/shell.rs","testing::lanes_count(","live_lanes(",/must show running checks/],
    ["Views/RootView.swift","model.lanesTabCount","model.liveLaneCount",/must show running checks/],
    ["Views/LanesView.swift","testingLabel()",'"testing"',/must show running checks/],
    ["Surfaces/FleetViews.swift","pet.icon.symbol","local.symbol",/widgets must show the shared pets/],
    ["DroverWidgets.swift","What needs you, and the lanes at work.","What needs you and free disk.",/must not show disk/],
    ["Views/FleetView.swift","import SwiftUI",'import SwiftUI\nlet good = "All good"',/Fleet text from the shared client/],
    ["web/pets_page.rs","pet_file::read(","local_read(",/must share the Pets part/],
    ["ui/sheets/pets.rs",".text()",".words()",/must share the Pets part/],
    ["Views/SettingsSheet.swift","model.petSettings != nil","true",/must share the Pets part/],
    ["Views/PetsView.swift","petRemoval(","localRemoval(",/must share the Pets part/],
    ["Views/PetsView.swift","import SwiftUI",'import SwiftUI\nlet name = "Clawd"',/pet words from the shared client/],
    ["Views/QueueLinks.swift","ForEach(card.rows) { row($0, last: $0.id ==","ForEach(card.rows.indices, id: \\.self) { row(card.rows[$0], last: $0 ==",/keep the ID of their issue/],
    ["Views/QueueLinks.swift","ForEach(QueueCard.group(rows, rails))","ForEach(Array(QueueCard.group(rows, rails).enumerated()), id: \\.offset)",/keep the ID of their issue/]
  ];
  for(const [suffix,from,to,message] of cases){
    assert.throws(()=>checkAdapters(name=>{
      const original=read(name,"utf8");
      return name.endsWith(suffix)? original.replace(from,to):original;
    }),message,suffix);
  }
});

import {spawnSync} from 'node:child_process';
import {existsSync,mkdtempSync,mkdirSync,realpathSync,rmSync,symlinkSync,writeFileSync as write} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

const scratch=t=>{
  const dir=mkdtempSync(join(tmpdir(),'drover-release-'));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  return dir;
};
const run=(cmd,args,options={})=>spawnSync(cmd,args,{encoding:'utf8',...options});
const releaseTree=(dir,version,changelog)=>{
  write(join(dir,'Cargo.toml'),'[workspace.package]\nversion = "'+version+'"\n\n[workspace.dependencies]\nversion = "9.9.9"\n');
  write(join(dir,'CHANGELOG.md'),changelog);
};
test('a milestone needs its own changelog section and crate version',t=>{
  const dir=scratch(t),notes=join(dir,'notes.md');
  const log='# Changelog\n\n## [Unreleased]\n\n- Next\n\n## [0.2.0] - 2027-01-02\n\n### Added\n\n- Two\n\n## [0.2.0-rc.1]\n\n- Candidate\n\n## [0.1.0]\n\n[0.1.0]: https://example.com\n';
  const check=(tag,version)=>{
    releaseTree(dir,version,log);
    return run('bash',['scripts/check-milestone.sh','--tag',tag,'--source-dir',dir,'--notes-out',notes]);
  };
  const ok=check('v0.2.0','0.2.0');
  assert.equal(ok.status,0,ok.stderr);
  assert.equal(read(notes,'utf8'),'### Added\n\n- Two\n');
  for(const [tag,version,message] of [
    ['v0.2.0','0.1.0',/does not match the crate version 0\.1\.0/],
    ['v0.3.0','0.3.0',/no notes under "## \[0\.3\.0\]"/],
    ['v0.1.0','0.1.0',/no notes under/],
    ['v0.2','0.2',/must be vX\.Y\.Z/]
  ]){
    const refused=check(tag,version);
    assert.equal(refused.status,1,tag);
    assert.match(refused.stderr,message);
  }
});
test('the highest milestone holds Latest over builds',t=>{
  const dir=scratch(t);
  write(join(dir,'gh'),'#!/bin/sh\n[ -z "$FAIL" ] || exit 1\nprintf "%s" "$RELEASES"\n',{mode:0o755});
  const latest=(tag,releases,FAIL='')=>run('bash',['scripts/release-latest.sh','--repo','example/repo','--tag',tag],
    {env:{...process.env,PATH:dir+':'+process.env.PATH,RELEASES:releases.join('\n'),FAIL}});
  for(const [tag,releases,expected] of [
    ['build-abc1234',[],'true'],
    ['build-abc1234',['build-1111111'],'true'],
    ['build-abc1234',['build-1111111','v0.1.0'],'false'],
    ['v0.1.0',['build-1111111'],'true'],
    ['v0.10.0',['v0.9.0','v0.2.1'],'true'],
    ['v0.9.1',['v0.10.0','v0.9.0'],'false'],
    ['v0.10.0',['v0.10.0','v0.9.0'],'true']
  ]) assert.equal(latest(tag,releases).stdout.trim(),expected,tag+' beside '+releases);
  assert.notEqual(latest('v0.1.0',[],'1').status,0,'a failed release listing must stop the release');
});
test('release metadata refuses a milestone tag that is not on main',t=>{
  const dir=scratch(t),origin=join(dir,'origin'),clone=join(dir,'clone'),output=join(dir,'output');
  const workflow=read('.github/workflows/release.yml','utf8');
  const [,body]=workflow.match(/id: meta\n[\s\S]*?run: \|\n((?: {10}.*\n|\n)+)/);
  const script=body.replace(/^ {10}/gm,'');
  const git=(cwd,...args)=>{
    const out=run('git',['-c','user.name=Test','-c','user.email=test@example.invalid','-c','commit.gpgsign=false',...args],{cwd});
    assert.equal(out.status,0,out.stderr);
  };
  mkdirSync(origin);
  git(origin,'init','-q','-b','main');
  releaseTree(origin,'0.2.0','');
  git(origin,'add','.');git(origin,'commit','-qm','one');git(origin,'tag','v0.2.0');
  git(origin,'commit','-qm','two','--allow-empty');
  git(origin,'checkout','-qb','side');git(origin,'commit','-qm','side','--allow-empty');git(origin,'tag','v0.3.0');
  git(dir,'clone','-q',origin,clone);
  const meta=tag=>{
    git(clone,'checkout','-q',tag);
    write(output,'');
    return run('bash',['-c',script],{cwd:clone,env:{...process.env,GITHUB_OUTPUT:output,EVENT_NAME:'push',REF_TYPE:'tag',REF_NAME:tag,INPUT_REF:''}});
  };
  const accepted=meta('v0.2.0');
  assert.equal(accepted.status,0,accepted.stderr);
  assert.match(read(output,'utf8'),/^tag=v0\.2\.0\nversion=0\.2\.0\nprerelease=false\n[\s\S]*^trusted_release=true$/m);
  const refused=meta('v0.3.0');
  assert.equal(refused.status,1);
  assert.match(refused.stderr,/must be an ancestor of origin\/main/);
  assert.equal(read(output,'utf8'),'');
});
test('release jobs keep milestones off the skipped publish chain',()=>{
  const workflow=read('.github/workflows/release.yml','utf8');
  for(const job of ['macos','homebrew-tap','macos-unsigned-build','macos-unsigned-publish']){
    assert.match(workflow,new RegExp('\\n  '+job+':\\n    needs: .*\\n    if: \\$\\{\\{ !cancelled\\(\\) && needs\\.'),job);
  }
});
test('every macOS packaging job selects Xcode first',()=>{
  const jobs=read('.github/workflows/release.yml','utf8').split(/\n(?=  [\w-]+:\n)/).filter(job=>job.includes('bash scripts/package-macos-app.sh'));
  assert.equal(jobs.length,2);
  for(const job of jobs) assert.match(job,/- name: Select Xcode\n[\s\S]*DEVELOPER_DIR=[\s\S]*bash scripts\/package-macos-app\.sh/);
});
test('Drover.app ships a light and dark icon',{skip:process.platform==='darwin'?false:'needs macOS'},t=>{
  const dir=scratch(t),binary=join(dir,'drover-desktop'),out=join(dir,'out');
  write(binary,'#!/bin/sh\n',{mode:0o755});
  const env=Object.fromEntries(Object.entries(process.env).filter(([name])=>!/^(MACOS_CERT|ASC)_/.test(name)));
  const packed=run('bash',['scripts/package-macos-app.sh','--binary',binary,'--tag','build-test','--version','0.1.0','--out-dir',out],{env});
  assert.equal(packed.status,0,packed.stderr);
  assert.equal(run('tar',['-xzf',join(out,'Drover-build-test-aarch64.app.tar.gz'),'-C',dir]).status,0);
  const contents=join(dir,'Drover.app','Contents');
  const plist=JSON.parse(run('plutil',['-convert','json','-o','-',join(contents,'Info.plist')]).stdout);
  assert.equal(plist.CFBundleIconFile,'Drover');
  assert.equal(plist.CFBundleIconName,'AppIcon');
  assert.equal(read(join(contents,'Resources','Drover.icns')).subarray(0,4).toString(),'icns');
  const catalog=run('xcrun',['assetutil','--info',join(contents,'Resources','Assets.car')]).stdout;
  for(const appearance of ['NSAppearanceNameAqua','NSAppearanceNameDarkAqua']) assert.match(catalog,new RegExp('"'+appearance+'"'));
});
const gnuTar=/GNU tar/.test(run('tar',['--version']).stdout);
test('the web archive is complete and the same bytes for one commit',{skip:gnuTar?false:'needs GNU tar'},t=>{
  const dir=scratch(t);
  const pack=name=>{
    const out=join(dir,name);
    const packed=run('bash',['scripts/package-web-dist.sh','--source-dir','.','--out-dir',out]);
    assert.equal(packed.status,0,packed.stderr);
    assert.match(run('tar',['-tzf',join(out,'drover-ui-dist.tar.gz')]).stdout,/^dist\/index\.html$/m);
    return read(join(out,'SHA256SUMS.web'),'utf8');
  };
  assert.equal(pack('first'),pack('second'));
});
test('TestFlight builds with the newest released Xcode 27, never a prerelease behind a plain link',t=>{
  const workflow=read('.github/workflows/testflight.yml','utf8');
  assert.match(workflow,/^    runs-on: xcode-27$/m);
  const step=workflow.match(/- name: Select Xcode\n        run: \|\n([\s\S]*?)\n      - name:/)[1].replace(/^ {10}/gm,'');
  const root=realpathSync(scratch(t));
  const pick=apps=>{
    const dir=mkdtempSync(join(root,'apps-')),env=join(dir,'env');
    for(const [name,target] of apps) target?symlinkSync(target,join(dir,name)):mkdirSync(join(dir,name,'Contents/Developer'),{recursive:true});
    const run=spawnSync('bash',['-e','-c','xcodebuild(){ :; }\n'+step.replaceAll('/Applications',dir)],
      {encoding:'utf8',env:{...process.env,GITHUB_ENV:env}});
    return run.status===0?read(env,'utf8').trim().replace('DEVELOPER_DIR='+dir+'/',''):run.stdout;
  };
  const prerelease=[['Xcode_27.3_Release_Candidate.app'],['Xcode_27.3.app','Xcode_27.3_Release_Candidate.app']];
  assert.equal(pick([['Xcode_27.app'],['Xcode_27.1.app'],['Xcode.app','Xcode_27.1.app'],['Xcode_27.2.app'],...prerelease]),
    'Xcode_27.2.app/Contents/Developer');
  assert.match(pick(prerelease),/only prerelease Xcodes installed/);
  assert.match(pick([]),/no Xcode installed/);
  assert.equal(pick([['Xcode.app']]),'Xcode.app/Contents/Developer');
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
  const limit=explain([signed,
    'Drover.xcodeproj: error: Choose a certificate to revoke. Your account has reached the maximum number of certificates. To create a new one, you must choose a certificate to revoke.',
    "Drover.xcodeproj: error: No profiles for 'com.example.app' were found"].join('\n'));
  assert.match(limit,/Revoke old development certificates marked "Created via API" at https:\/\/developer\.apple\.com/);
  assert.doesNotMatch(limit,/App Group/);
  const key=explain(signed+'\nerror: exportArchive: Cloud signing permission error');
  assert.match(key,/Admin role/);
  assert.doesNotMatch(key,/App Group/);
});
const testflight=t=>{
  const root=scratch(t),bin=join(root,'bin');
  mkdirSync(bin);
  mkdirSync(join(root,'apple/App/Drover.xcodeproj'),{recursive:true});
  write(join(root,'apple/App/Drover.xcodeproj/project.pbxproj'),'PRODUCT_BUNDLE_IDENTIFIER = com.example.app;\nMARKETING_VERSION = 1.0;\n');
  const pem=(name,serial)=>{
    const made=run('openssl',['req','-x509','-newkey','rsa:2048','-nodes','-keyout',join(root,'key.pem'),'-subj','/CN='+name,'-set_serial','0x'+serial,'-days','2']);
    assert.equal(made.status,0,made.stderr);
    return made.stdout;
  };
  const cert=(id,certificateType,serialNumber)=>({id,type:'certificates',attributes:{certificateType,serialNumber}});
  const before=[cert('OLD','DEVELOPMENT','DEF34'),cert('DIST','DISTRIBUTION','FED56')];
  const after=[...before,cert('MADE','DEVELOPMENT','abc12'),cert('NEWDIST','DISTRIBUTION','CDE78'),cert('OTHER','DEVELOPMENT','BCD90')];
  write(join(root,'before.json'),JSON.stringify({data:before}));
  write(join(root,'after.json'),JSON.stringify({data:after}));
  write(join(root,'made.pem'),pem('Apple Development: Created via API (A1)','0ABC12')+pem('Apple Development: Created via API (B2)','0DEF34')+
    pem('Apple Distribution: Example (C3)','0FED56')+pem('Apple Distribution: Example (D4)','0CDE78'));
  write(join(root,'reply.json'),JSON.stringify({data:[
    {id:'app',attributes:{identifier:'com.example.app',bundleId:'com.example.app',seedId:'TEAM',version:'7',capabilityType:'APP_GROUPS'}},
    {id:'widgets',attributes:{identifier:'com.example.app.widgets',capabilityType:'PUSH_NOTIFICATIONS'}}]}));
  const fake=(name,body)=>write(join(bin,name),'#!/usr/bin/env bash\nset -euo pipefail\n'+body,{mode:0o755});
  fake('swift','echo made >> "$FAKE/tokens"\necho "token-$(grep -c made "$FAKE/tokens")"\n');
  fake('security',`case "$1" in
  create-keychain) : > "\${!#}" ;;
  delete-keychain) rm "$2" ;;
  find-certificate) [ -f "\${!#}" ]; [ ! -f "$FAKE/archived" ] || cat "$FAKE/made.pem" ;;
  default-keychain | list-keychains) echo '"/login.keychain-db"' ;;
esac
`);
  fake('xcodebuild',`step=export
[ "$1" != archive ] || { step=archive; touch "$FAKE/archived"; }
if [ "$step" = "\${FAIL_STEP:-}" ]; then echo "error: $step went wrong"; exit 65; fi
`);
  fake('curl',`url="" method=GET out=/dev/stdout token=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    https://*) url=$1 ;;
    -X) method=$2; shift ;;
    -o) out=$2; shift ;;
    -H) case "$2" in *Bearer*) token=\${2##* } ;; esac; shift ;;
  esac
  shift
done
reply="$FAKE/reply.json"
case "$url" in
  */certificates*)
    echo "$method $token \${url##*/v1/}" >> "$FAKE/calls"
    if [ "$method $token" = "\${FAIL_CALL:-}" ]; then echo 'curl: (22) error: 500' >&2; exit 22; fi
    if [ "$method" = DELETE ]; then exit 0; fi
    reply="$FAKE/before.json"
    [ ! -f "$FAKE/archived" ] || reply="$FAKE/after.json" ;;
esac
cat "$reply" > "$out"
`);
  return (env={})=>{
    for(const name of ['tokens','calls','archived']) rmSync(join(root,name),{force:true});
    const out=run('bash',[realpathSync('scripts/testflight.sh')],{cwd:root,env:{...process.env,BUILD_NUMBER:'',APPLE_TEAM_ID:'',
      PATH:bin+':'+process.env.PATH,FAKE:root,GITHUB_ACTIONS:'true',ASC_KEY_ID:'k',ASC_ISSUER_ID:'i',ASC_KEY_P8:'-----BEGIN',TESTFLIGHT_UPLOAD:'true',...env}});
    const calls=existsSync(join(root,'calls'))?read(join(root,'calls'),'utf8').trim().split('\n'):[];
    return {...out,calls,deleted:calls.filter(call=>call.startsWith('DELETE'))};
  };
};
const testflightTools=['openssl','jq'].every(tool=>!run(tool,['--version']).error);
const testflightTest=(name,body)=>test(name,{skip:testflightTools?false:'needs openssl and jq'},body);
testflightTest('a TestFlight run revokes only the development certificate it made, also after a failure',t=>{
  const go=testflight(t);
  for(const [env,status] of [[{},0],[{FAIL_STEP:'archive'},65],[{FAIL_STEP:'export'},65]]){
    const out=go(env);
    assert.equal(out.status,status,out.stderr);
    assert.deepEqual(out.deleted,['DELETE token-2 certificates/MADE']);
    assert.match(out.stdout,/revoked development certificate MADE/);
    assert.doesNotMatch(out.stderr,/warning:/);
  }
  const local=go({GITHUB_ACTIONS:''});
  assert.equal(local.status,0,local.stderr);
  assert.deepEqual(local.calls,[]);
});
testflightTest('a failed certificate list or revoke warns and keeps the exit code of the TestFlight run',t=>{
  const go=testflight(t);
  for(const [call,deletes,warning] of [
    ['GET token-1',0,/could not be read before the archive, so this run revokes none/],
    ['GET token-2',0,/Could not look up the development certificate/],
    ['DELETE token-2',1,/Could not revoke development certificate MADE/],
  ]) for(const [step,status] of [['',0],['archive',65]]){
    const out=go({FAIL_CALL:call,FAIL_STEP:step});
    assert.equal(out.status,status,out.stderr);
    assert.equal(out.deleted.length,deletes);
    assert.match(out.stderr,warning);
    if(!step) assert.match(out.stdout,/uploaded to TestFlight/);
  }
});
