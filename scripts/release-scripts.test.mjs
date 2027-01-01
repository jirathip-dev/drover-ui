// One end-to-end run of each release script; crates/drover-release tests what they decide.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {cpSync,existsSync,mkdirSync,mkdtempSync,readFileSync as read,rmSync,writeFileSync as write} from 'node:fs';
import {tmpdir} from 'node:os';
import {delimiter,join,resolve} from 'node:path';

const SECRET=/^(MACOS_CERT|ASC|STUB|MOCK_GH|GIT)_|^(HOMEBREW_TAP_TOKEN|DROVER_RELEASE)$/;
const clean=Object.fromEntries(Object.entries(process.env).filter(([name])=>!SECRET.test(name)));
const withStubs=tools=>resolve('scripts/stubs',tools)+':'+process.env.PATH;
const run=(program,args,env={},cwd)=>spawnSync(program,args,{encoding:'utf8',cwd,env:{...clean,...env}});
const scratch=t=>{
  const dir=mkdtempSync(join(tmpdir(),'release-scripts-'));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  return dir;
};
const passes=ran=>{
  assert.equal(ran.status,0,ran.stderr);
  return ran.stdout;
};

const sources='apple/App/Drover/Assets.xcassets/AppIcon.appiconset/';
const packageApp=(dir,dark)=>{
  const binary=join(dir,'drover-desktop'),out=join(dir,'out');
  write(binary,'#!/bin/sh\n');
  const ran=run('bash',['scripts/package-macos-app.sh','--binary',binary,'--tag','build-test','--out-dir',out],{
    PATH:withStubs('macos'),STUB_OFFERED:join(dir,'offered.car'),STUB_VALIDATED:join(dir,'validated.car'),STUB_DARK:dark,
  });
  return {ran,archive:join(out,'Drover-build-test-aarch64.app.tar.gz')};
};
test('bug_122_the_packaged_app_names_the_catalog_with_the_dark_icon',t=>{
  const dir=scratch(t),{ran,archive}=packageApp(dir,'');
  passes(ran);
  passes(run('tar',['-xzf',archive,'-C',dir]));
  const contents=join(dir,'Drover.app/Contents'),catalog=join(contents,'Resources/Assets.car');
  const plist=read(join(contents,'Info.plist'),'utf8').replace(/\s/g,'');
  for(const [key,value] of [['CFBundleIconFile','Drover'],['CFBundleIconName','AppIcon']]){
    assert(plist.includes(`<key>${key}</key><string>${value}</string>`),key);
  }
  const light=read(sources+'icon-light.png'),dark=read(sources+'icon-dark.png');
  assert(!light.equals(dark),'the approved artwork is the same in light and dark');
  assert(read(join(contents,'Resources/Drover.icns')).equals(Buffer.concat(Array(10).fill(light))),'Drover.icns');
  assert(read(catalog).equals(read(join(dir,'validated.car'))),'the packaged catalog is not the validated one');
  passes(run('tar',['-xf',catalog,'-C',dir]));
  const layers=JSON.parse(read(join(dir,'icon.json'),'utf8')).groups.flatMap(group=>group.layers);
  assert.equal(layers.length,1);
  const shown=layers[0]['image-name-specializations'].map(({appearance='light',value})=>[appearance,value]);
  assert.deepEqual(shown.map(([appearance])=>appearance),['light','dark']);
  for(const [appearance,name] of shown){
    assert(read(join(dir,'Assets',name)).equals(appearance==='dark'?dark:light),appearance+' shows unapproved '+name);
  }
});
test('bug_122_an_app_without_dark_artwork_is_not_packaged',t=>{
  const {ran,archive}=packageApp(scratch(t),'missing');
  assert.notEqual(ran.status,0);
  assert.match(ran.stderr,/missing an appearance/);
  assert(!existsSync(archive));
});

const sums=entries=>entries.map(([digit,name])=>`${digit.repeat(64)}  ${name}\n`).join('');
const WEB='drover-ui-dist.tar.gz',DMG='Drover-build-abc1234-aarch64.dmg';
test('the merge script publishes the merged checksums and fails loudly on gh errors',t=>{
  const dir=scratch(t),added=join(dir,'SHA256SUMS.macos');
  write(added,sums([['e',DMG]]));
  for(const state of ['empty','published']) mkdirSync(join(dir,state));
  write(join(dir,'published/exists'),'1');
  write(join(dir,'published/SHA256SUMS'),sums([['a',WEB],['c',DMG]]));
  for(const [name,state,args,env,merged] of [
    ['merged','published',[],{},sums([['e',DMG],['a',WEB]])],
    ['first','empty',['--allow-missing-release'],{},sums([['e',DMG]])],
    ['no release','empty',[],{}],
    ['no download','published',[],{MOCK_GH_FAIL_DOWNLOAD:'1'}],
    ['no view','published',['--allow-missing-release'],{MOCK_GH_FAIL_VIEW:'1'}],
  ]){
    const out=join(dir,name,'SHA256SUMS');
    const ran=run('bash',['scripts/merge-release-checksums.sh','--repo','example/repo','--tag','build-abc1234',
      '--new-sums',added,'--out',out,...args],{PATH:withStubs('release'),MOCK_GH_STATE:join(dir,state),...env});
    assert.equal(ran.status===0,merged!==undefined,name+': '+ran.stderr);
    assert.equal(existsSync(out)?read(out,'utf8'):undefined,merged,name);
  }
});

test('the cask script pushes a newer release and never replaces a newer cask',t=>{
  const dir=scratch(t),source=join(dir,'source'),seed=join(dir,'seed'),tap=join(dir,'tap.git');
  const env={GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:'/dev/null',GIT_AUTHOR_NAME:'Test',GIT_AUTHOR_EMAIL:'test@example.invalid',
    GIT_COMMITTER_NAME:'Test',GIT_COMMITTER_EMAIL:'test@example.invalid'};
  const git=(...args)=>passes(run('git',args,env)).trim();
  git('init','-q','-b','main',source);
  const [older,current,newer]=['1','2','3'].map(name=>{
    git('-C',source,'commit','-q','--allow-empty','-m',name);
    return git('-C',source,'rev-parse','HEAD');
  });
  const tag=sha=>'build-'+sha.slice(0,7);
  const published=`cask "drover" do\n  # commit: ${current}\n  version "${tag(current)}"\n  url "https://example.com/#{version}/a.dmg"\nend`;
  git('init','-q','-b','main',seed);
  mkdirSync(join(seed,'Casks'));
  write(join(seed,'Casks/drover.rb'),published+'\n');
  git('-C',seed,'add','.');
  git('-C',seed,'commit','-q','-m','seed');
  git('clone','-q','--bare',seed,tap);
  const bump=(name,sha,extra={},dmg='d'.repeat(64))=>{
    const copy=join(dir,name+'.git');
    cpSync(tap,copy,{recursive:true});
    const ran=run('bash',['scripts/bump-homebrew-cask.sh','--tap-repo','example/tap','--tag',tag(sha),'--sha',sha,
      '--dmg-sha',dmg,'--source-repo-dir',source,'--tap-url',copy],{...env,...extra});
    return {ran,cask:git('-C',copy,'show','HEAD:Casks/drover.rb')};
  };
  const pushed=bump('newer',newer);
  passes(pushed.ran);
  assert(pushed.cask.includes(`# commit: ${newer}\n  version "${tag(newer)}"\n  sha256 "${'d'.repeat(64)}"\n`),pushed.cask);
  const kept=bump('older',older);
  assert.match(passes(kept.ran),/not a descendant/);
  assert.equal(kept.cask,published);
  const invalid=bump('invalid',newer,{},'short');
  assert.notEqual(invalid.ran.status,0,'an invalid checksum must stop the release');
  assert.match(invalid.ran.stderr,/DMG checksum must have 64 hex digits/);
  assert.equal(invalid.cask,published);
  const broken=bump('broken',newer,{DROVER_RELEASE:'false'});
  assert.notEqual(broken.ran.status,0,'a broken command must stop the release');
  assert.equal(broken.cask,published);
});

const stubCargo=(dir,script)=>{
  const bin=join(dir,'bin');
  mkdirSync(bin);
  write(join(bin,'cargo'),'#!/bin/sh\n'+script,{mode:0o755});
  return bin+delimiter+process.env.PATH;
};
test('a local build of drover-release sees no release credential',t=>{
  const dir=scratch(t),seen=join(dir,'seen');
  const PATH=stubCargo(dir,'env > "$SEEN"\necho "$@"\n');
  const secrets=['MACOS_CERT_P12','MACOS_CERT_PASSWORD','ASC_KEY_ID','ASC_ISSUER_ID','ASC_KEY_P8','ASC_KEY_PATH','HOMEBREW_TAP_TOKEN',
    'GH_TOKEN','GITHUB_TOKEN','GH_ENTERPRISE_TOKEN','CARGO_REGISTRY_TOKEN','AWS_SECRET_ACCESS_KEY','SIGNING_PASSPHRASE'];
  const env=Object.fromEntries(secrets.map(name=>[name,'hidden\nhidden too']));
  const kept={RUSTFLAGS:'-C debuginfo=0',CARGO_TARGET_DIR:join(dir,'a target')};
  const said=passes(run('bash',['scripts/drover-release.sh','icon-catalog','a file'],{...env,...kept,PATH,SEEN:seen}));
  assert.match(said,/^run --quiet --locked --manifest-path \/.*\/Cargo\.toml -p drover-release -- icon-catalog a file\n$/);
  const environment=read(seen,'utf8');
  assert.doesNotMatch(environment,/hidden/);
  for(const name of secrets) assert(!environment.includes(name+'='),name);
  for(const [name,value] of Object.entries(kept)) assert(environment.includes(`\n${name}=${value}\n`),name);
});

test('the release scripts run by filename from their own directory',t=>{
  const dir=scratch(t),state=join(dir,'state'),added=join(dir,'added'),out=join(dir,'SHA256SUMS');
  mkdirSync(state);
  write(added,sums([['e',DMG]]));
  const here=(args,env)=>run('bash',args,env,'scripts');
  passes(here(['merge-release-checksums.sh','--repo','example/repo','--tag','build-abc1234','--new-sums',added,'--out',out,
    '--allow-missing-release'],{PATH:withStubs('release'),MOCK_GH_STATE:state}));
  assert.equal(read(out,'utf8'),sums([['e',DMG]]));
  const PATH=stubCargo(dir,'echo "$@"\nexit 3\n'),tap=join(dir,'tap.git');
  passes(run('git',['init','-q','--bare',tap]));
  const bumped=passes(here(['bump-homebrew-cask.sh','--tap-repo','example/tap','--tag','v1.0.0','--sha','a'.repeat(40),
    '--dmg-sha','b'.repeat(64),'--source-repo-dir',dir,'--tap-url',tap],{PATH}));
  const direct=here(['drover-release.sh','cask'],{PATH});
  assert.equal(direct.status,3,direct.stderr);
  const manifest=`run --quiet --locked --manifest-path ${resolve('Cargo.toml')} -p drover-release -- cask`;
  assert(bumped.startsWith(manifest+' '),bumped);
  assert.equal(direct.stdout,manifest+'\n');
});

test('a release job builds drover-release before any step can see a secret',t=>{
  const dir=scratch(t),old=join(dir,'old'),fresh=join(dir,'fresh'),bin=join(dir,'bin');
  for(const made of [old,join(fresh,'scripts'),bin]) mkdirSync(made,{recursive:true});
  write(join(fresh,'scripts/drover-release.sh'),'');
  write(join(bin,'cargo'),'#!/bin/sh\necho "$@" >> "$BUILT"\n',{mode:0o755});
  const workflow=read('.github/workflows/release.yml','utf8').split(/\n(?=  [\w-]+:\n)/);
  const users=workflow.filter(job=>/bash scripts\/(merge-release-checksums|bump-homebrew-cask)\.sh/.test(job));
  assert.equal(users.length,3);
  for(const job of users){
    const steps=job.split(/\n(?=      - )/);
    const build=steps.findIndex(step=>step.includes('cargo build --release --locked -p drover-release'));
    const use=steps.findIndex(step=>/bash scripts\/(package-macos-app|merge-release-checksums|bump-homebrew-cask)\.sh/.test(step));
    assert(build>0&&build<use,job.slice(0,80));
    assert.match(steps[build],/echo "DROVER_RELEASE=\$PWD\/target\/release\/drover-release" >> "\$GITHUB_ENV"/);
    assert.doesNotMatch(steps[build],/secrets\./);
    for(const step of steps.filter(step=>step.includes('uses: actions/checkout@'))){
      assert.match(step,/\n          persist-credentials: false(?:\n|$)/,'the checkout leaves a token to build scripts: '+job.slice(0,80));
    }
    const script=steps[build].match(/\n        run: \|\n((?: {10}.*(?:\n|$))+)/)[1].replace(/^ {10}/gm,'');
    const pinned=steps.some(step=>/\n          ref: refs\/heads\/main\n/.test(step));
    for(const [checkout,builds] of pinned?[[fresh,true]]:[[fresh,true],[old,false]]){
      const built=join(checkout,'built'),env=join(checkout,'env');
      for(const file of [built,env]) write(file,'');
      passes(run('bash',['-e','-c','cd "$0"\n'+script,checkout],{PATH:bin+':'+process.env.PATH,BUILT:built,GITHUB_ENV:env}));
      assert.equal(read(built,'utf8'),builds?'build --release --locked -p drover-release\n':'');
      assert.equal(read(env,'utf8')!=='',builds);
    }
    if(/^    env:\n(?:      .*\n)*      GH_TOKEN:/m.test(steps[0])) assert.match(steps[build],/\n          GH_TOKEN: ""\n/);
  }
});
