import {createRequire} from 'node:module';
import {mkdirSync,readFileSync} from 'node:fs';
import {mock,domain,listed,petZip,zip,output,largePatch,bundles,current,eventKinds} from './mock-board.mjs';
import assert from 'node:assert/strict';
const playwright=createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE||'playwright-core');
const mode=process.argv[2]||'chromium';
const width=Number(process.argv[3]||390);
const browser=await playwright[mode].launch({headless:true});
const mobile=width<760;
const page=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,colorScheme:mobile?'dark':'light',deviceScaleFactor:1});
page.setDefaultTimeout(3000);
const state=await mock(page);
const button=(name,root=page)=>root.getByRole('button',{name,exact:typeof name==='string'});
const click=(name,root=page)=>button(name,root).first().click();
const snap=async name=>{
  if(process.env.CAPTURES){
    mkdirSync(process.env.CAPTURES,{recursive:true});
    await page.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-'+name+'.png'});
  }
  assert.deepEqual(state.errors,[]);
  const overflow=await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth);
  assert(overflow<=1,name+' overflow '+overflow);
};
const main=page.locator("main"),modal=page.locator('dialog[open]:not(.lightbox)'), nav=page.locator('nav');
const wait=async(sel)=>sel.first().waitFor({state:'visible'});
const close=async()=>{await click('Close',modal);await modal.waitFor({state:'detached'});};
const named=async(id)=>{await wait(modal.locator('#sheet-title'));await snap(id);};
const tabButton=(root,name)=>root.locator('nav button').filter({hasText:name});
const tab=async(name)=>{await tabButton(page,name).click();await wait(page.locator('header h1').getByText(name,{exact:true}));};
const item=(text,root=main)=>root.locator('.item').filter({hasText:text}).first();
const tick=async()=>{const done=page.waitForResponse(r=>r.url().includes('/api/v1/jobs'));await page.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));await done;await page.evaluate(()=>new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok))));};
const models=async()=>{
  const lane=state.board.lanes[0],saved={...lane},row=item('Serialize offline'),search=page.locator('#search');
  const height=async()=>(await row.boundingBox()).height;
  for(const [model,name,shown,full] of [['zephyr','Breeze 12','Breeze 12','Breeze 12 · zephyr'],['zephyr-12','Breeze','zephyr-12','zephyr-12 · Breeze'],['zephyr',undefined,'zephyr',null]]){
    Object.assign(lane,{model,model_name:name});await tick();
    const field=row.locator('.meta>.secondary').first();
    assert.equal(await field.textContent(),shown);assert.equal(await field.getAttribute('title'),full);
    for(const text of ['zephyr',name].filter(Boolean)){
      await search.fill(text);await page.waitForFunction(()=>document.querySelectorAll('main .lane').length===1);await wait(row);
    }
    await search.fill('');
    await row.click();await wait(modal.getByText(full??shown,{exact:true}));await close();
  }
  const before=await height();
  for(const long of ['zephyr-'.repeat(30),'Extremely long model '.repeat(10)]){
    Object.assign(lane,{model:long,model_name:long+'12'});await tick();
    assert.equal(await height(),before,'a long model must not make the row taller');
    if(!mobile)for(const text of ['Mini',saved.effort,'62 tok/s'])assert(await row.locator('.meta').getByText(text,{exact:true}).evaluate(el=>el.clientWidth>0&&el.getBoundingClientRect().right<=el.closest('.meta').getBoundingClientRect().right),'a long model must not hide '+text);await snap('long-model');
    await row.click();await wait(modal.locator('.meta').first());await snap('long-model-detail');await close();
  }
  for(const key of Object.keys(lane))delete lane[key];
  Object.assign(lane,saved);await tick();
};
const outside=async()=>{
  const point=await modal.evaluate(el=>{
    const r=el.getBoundingClientRect();
    return r.top>4 ? [innerWidth/2,2] : [1,1];
  });
  await page.mouse.click(...point);
};
const repos=()=>click(/^Select repository/);
const options=()=>click('View options');
const backlog=async()=>{await options();await click('Backlog',modal);};
const fold=async text=>modal.locator('summary').filter({hasText:text}).first().click();
const top=async title=>wait(modal.locator('#sheet-title').getByText(title,{exact:true}));
const jobs=()=>click('Jobs',main);
const motion=async target=>target.evaluate(el=>{
  const style=getComputedStyle(el);
  return [style.animationName,Math.round(parseFloat(style.animationDuration)*1000)];
});
const phases=async()=>{
  const row=item('Serialize offline');
  const signal=row.locator('.phase-icon');
  assert.deepEqual(await motion(signal),['phase-work',900]);
  assert.deepEqual(await motion(item('Follow the selected lane').locator('.phase-icon')),['phase-check',1350]);
  const entry=state.board.queue[0], lane=state.board.lanes[0];
  entry.stage=lane.role='review';await tick();await wait(row.locator('.breathe.moving'));
  assert.deepEqual(await motion(signal),['phase-read',1800]);
  await page.emulateMedia({reducedMotion:'reduce'});
  assert.equal((await motion(signal))[0],'none');
  await page.emulateMedia({reducedMotion:'no-preference'});
  entry.stage=lane.role='fix';await tick();await wait(row.locator('.wave.moving'));
};
const largeDiff=async()=>{
  await page.evaluate(()=>{navigator.clipboard.writeText=async text=>{window.copied=text;};});
  state.patch=largePatch;const opened=Date.now();
  await click(/Load PR/,modal);await wait(modal.locator('.patch-notice'));
  await page.evaluate(()=>new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok))));
  assert(Date.now()-opened<2500,'a large diff must not freeze the page');
  assert.equal(await modal.locator('.patch-totals').innerText(),'100 files · +9500 −100');
  assert.match(await modal.locator('.patch-notice').innerText(),/^Showing 8 of 100 files, 800 of 10000 lines · Open full diff$/);
  assert.match(await modal.getByRole('link',{name:'Open full diff'}).getAttribute('href'),/\/pulls\/14\/files$/);
  const card=modal.locator('.codeblock').filter({has:page.locator('.patch-totals')}),source=card.locator('.source');
  assert.equal(await source.locator('>div').count(),800);
  await modal.locator('.patch-totals').evaluate(el=>el.scrollIntoView({block:'center'}));await snap('large-patch');
  const end=await source.evaluate(el=>{el.scrollLeft=el.scrollWidth;const row=el.querySelector('.add').lastElementChild.getBoundingClientRect(),box=el.getBoundingClientRect();
    return {scrolled:el.scrollLeft,inside:row.right<=box.right+1&&box.right<=innerWidth+1};});
  assert(end.scrolled>0&&end.inside,'the end of a long line must scroll into view');
  await click('Copy',card);await page.waitForFunction(size=>window.copied?.length===size,largePatch.length);
  delete state.patch;
};
const history=async()=>{
  const group=name=>click(name,main.locator('[aria-label="Event groups"]'));
  const asked=()=>state.requests.filter(r=>r.includes('before_seq=')).map(r=>new URLSearchParams(r.split('?')[1]));
  const titles=()=>main.locator('.item .headline').allInnerTexts();
  const rows=n=>page.waitForFunction(n=>document.querySelectorAll('main .item').length>=n,n);
  const kinds=seq=>seq%1000===0?'merged':seq%400===1?'queue-added':'update-failed';
  state.log={total:90000,event:seq=>({kind:kinds(seq),repo:seq%4?'ledger':'atlas',data:{title:'Row '+seq}})};
  const live=state.board.events;
  const recent=Array.from({length:120},(_,n)=>({...live[0],seq:90120-n,kind:'update-failed',data:{title:'Row '+(90120-n)}}));
  await tab('Lanes');state.board.events=recent;await tick();state.requests.length=0;await tab('Events');await rows(120);
  assert.deepEqual(asked(),[],'a full screen must not load by itself');

  await group('merges');await rows(50);
  assert(asked().every(q=>q.get('kind')==='merged'),'Merges must ask for its kind');
  assert((await titles()).every(t=>Number(t.split(' ')[1])%1000===0));await snap('events-merges');
  await main.locator('.item').last().click();await wait(modal.getByText(/Row \d+000/));await close();

  await group('all');await rows(120);assert.equal(await main.locator('.item').count(),120);
  state.requests.length=0;await page.evaluate(()=>scrollTo(0,document.documentElement.scrollHeight));await rows(220);
  assert.equal(asked()[0].get('kind'),null);assert.equal(asked()[0].get('before_seq'),'90001');
  const seqs=(await titles()).map(t=>Number(t.split(' ')[1]));
  assert(seqs.every((seq,n)=>n===0||seqs[n-1]===seq+1),'All must have no missing events');
  await page.evaluate(()=>scrollTo(0,0));

  let release;state.requests.length=0;state.holdEvents=new Promise(done=>{release=done;});
  await group('queue');await wait(main.getByText('Loading older events…'));
  assert.equal(await main.getByText('No matching events').count(),0);await snap('events-loading');
  while(!asked().length)await page.waitForTimeout(20);
  delete state.holdEvents;await group('merges');await rows(50);release();await page.waitForTimeout(200);
  assert((await titles()).every(t=>Number(t.split(' ')[1])%1000===0),'an old load must not add rows');
  await wait(button('Load older events',main));assert(await button('Load older events',main).isEnabled());

  state.requests.length=0;await group('asks');await wait(main.getByText(/^Searched back .* Older events may match\.$/));
  assert.equal(asked().length,8);assert.equal(await main.getByText('No older events.').count(),0);await snap('events-page-limit');
  const reached=Number(asked().at(-1).get('before_seq'))-500;
  await click('Search further back',main);while(asked().length<16)await page.waitForTimeout(20);
  assert.equal(asked()[8].get('before_seq'),String(reached));await wait(button('Search further back',main));

  state.requests.length=0;await repos();await item('atlas',modal).locator('.stretch').click();
  await group('merges');await rows(50);
  assert(asked().filter(q=>q.get('kind')==='merged').every(q=>q.get('repo')==='atlas'),'the repo goes to the server');
  state.fail.add('/events');await page.locator('#search').fill('row 1000');await wait(button('Retry loading older events',main));
  state.fail.clear();await click('Retry loading older events',main);await rows(1);
  await page.locator('#search').fill('');await repos();await click('All repos',modal);
  state.board.events=live;delete state.log;await tab('Queue');await tick();
};
const places=async()=>{
  const status=state.board.status,saved=structuredClone(status),queue=state.board.queue;
  const cloud='Runs on Nimbus North, cloud machine',badge=(row,name)=>row.getByRole('img',{name,exact:true});
  const visible=async el=>{
    const [inside,text]=await el.evaluate(e=>{
      const box=e.getBoundingClientRect(),line=e.parentElement.getBoundingClientRect(),name=e.lastElementChild;
      return [box.left>=0&&box.right<=Math.min(line.right,innerWidth)+1,[name.scrollWidth,name.clientWidth]];
    });
    assert(inside,'the machine must fit its row');return text[0]<=text[1]+1;
  };
  const host=badge(item('Serialize offline'),'Runs on Mini, host machine'),check=badge(item('Follow the selected lane'),cloud);
  assert.equal(await host.innerText(),'Mini');assert(await visible(host));assert(await visible(check)||width<360);
  assert.notEqual(await host.locator('path').getAttribute('d'),await check.locator('path').getAttribute('d'));
  assert(await host.locator('.icon').isVisible());
  assert.equal(await main.locator('.compact-row .badge').count(),2,'idle work must not name a machine');
  await item('Follow the selected lane').click();await wait(modal.getByText('Runs on Nimbus North'));await wait(modal.getByText('Hosted on Anvil'));assert.match(await modal.locator('.places').innerText(),/Runs on Nimbus North\s+Hosted on Anvil/);
  for(const name of [cloud,'Hosted on Anvil'])assert.equal(await badge(modal.locator('.places'),name).count(),1,'issue detail must read '+name);
  await snap('issue-places');await close();
  await item('Move live output').click();await wait(modal.getByText('Hosted on Anvil'));assert.equal(await modal.getByText('Runs on').count(),0);await close();
  await click('Fleet status');
  for(const text of ['heavy 1/4','checks Mini 2/3','checks Nimbus North 1/3','checks Rack 9 2/2'])await wait(modal.locator('.quota').getByText(text,{exact:true}));
  assert.equal(await modal.locator('.quota .link').first().innerText(),'checks Rack 9 2/2');await snap('slots');await close();
  await repos();
  for(const [repo,name] of [['atlas','Anvil'],['beta','GitHub'],['ledger','new-forge']])await wait(badge(item(repo,modal),'Hosted on '+name));
  assert.equal(await item('ledger',modal).locator('.badge .icon').count(),0);assert.equal(await item('idle',modal).locator('.badge').count(),0);
  await snap('hosts');await close();
  await tab('Lanes');
  await wait(badge(main.locator('.lane').nth(0),cloud));assert(await visible(badge(main.locator('.lane').nth(0),cloud)),'a paused lane must still name its machine');await wait(badge(item('Serialize offline'),'Runs on Mini, host machine'));
  assert.equal(await main.locator('.lane .badge').count(),2);await snap('lanes-places');
  await page.locator('#search').fill('nimbus');await page.waitForFunction(()=>document.querySelectorAll('main .lane').length===1);await page.locator('#search').fill('');
  await tab('Queue');
  const long='Extremely long machine name '.repeat(5).trim();
  status.active_lanes[0].runs_on.name=long;status.repos[0].provider=long;await tick();
  assert.equal(await visible(badge(item('Serialize offline'),'Runs on '+long+', host machine')),false);await snap('long-machine');
  await repos();await wait(badge(item('atlas',modal),'Hosted on '+long));await snap('long-host');await close();
  for(const key of ['queue_items','check_slots','active_lanes'])delete status[key];
  for(const repo of status.repos)delete repo.provider;
  await tick();assert.equal(await main.locator('.badge').count(),0,'an older server names no machine');
  await item('Follow the selected lane').click();await wait(modal.locator('.issue-title'));assert.equal(await modal.getByText(/Runs on|Hosted on/).count(),0);await close();
  await click('Fleet status');await wait(modal.getByText('heavy 1/4',{exact:true}));assert.equal(await modal.getByText(/^checks /).count(),0);await close();
  assert.equal(state.board.queue,queue);state.board.status=saved;await tick();
};
const stateIcon=(row,label)=>row.getByRole('img',{name:label,exact:true});
const ends=async()=>{
  const bad=await main.locator('.item .state-end').evaluateAll(all=>all.flatMap(end=>{
    const row=end.closest('.item').getBoundingClientRect(),icon=end.querySelector('.phase-icon'),age=end.querySelector('.age');
    const [i,a]=[icon,age].map(el=>el?.getBoundingClientRect()),title=end.closest('.item').querySelector('.headline').getBoundingClientRect();
    const ok=icon.title&&icon.title===icon.getAttribute('aria-label')&&icon.querySelector('path')&&i.width>=17&&a&&a.width>0
      &&a.top>=i.bottom-1&&i.right<=innerWidth&&a.right<=innerWidth&&i.left>=title.right-1&&a.left>=title.right-1&&a.bottom<=row.bottom+1;
    return ok?[]:[end.closest('.item').innerText+' '+JSON.stringify([i,a,title,row])];
  }));
  assert.deepEqual(bad.slice(0,2),[],'the icon and age must stay beside the title');
  assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'rows must not scroll sideways');
  return main.locator('.item .state-end').count();
};
const stateRows=async()=>{
  const saved=state.board,long='A long title that does not fit beside its icon and age on a phone '.repeat(3).trim();
  const events=eventKinds.map((kind,n)=>({...saved.events[0],seq:3000-n,ts:saved.events[0].ts-n*60,kind,issue:null,data:{title:n%2?'Row '+n:long}}));
  const unknown={...events[0],seq:3001,kind:'moon-landed',data:{title:long}};
  state.board={...saved,events:[unknown,...events],queue:saved.queue.map(q=>({...q,title:long})),issues:[]};
  await tick();
  const large=on=>page.evaluate(size=>{document.documentElement.style.fontSize=size;},on?'200%':'');
  for(const [name,count] of [['Queue',6],['Lanes',2],['Events',eventKinds.length+1]]){
    await tab(name);await wait(main.locator('.state-end'));
    assert(await ends()>=count,name+' must show every row with an icon');await snap('icons-'+name);
    await large(true);assert(await ends()>=count);await snap('icons-large-'+name);await large(false);
  }
  const row=main.locator('.item').first();
  assert.match(await row.innerText(),/Moon landed/,'an unknown event keeps its text');await wait(stateIcon(row,'Moon landed'));
  const shown=await main.locator('.item').evaluateAll(rows=>rows.map(row=>[row.querySelector('.phase-icon').title,row.querySelector('.word')?.innerText??'',row.querySelector('path').getAttribute('d'),row.querySelector('.phase-icon').className]));
  for(const [label,word] of [['Merged',''],['Checks passed',''],['Pull request opened',''],['Checks failed','Checks failed'],['Needs you','Needs you'],['Moon landed','Moon landed']])
    assert.equal(shown.find(row=>row[0]===label)?.[1],word,label);
  const tones=new Map();for(const [,,path,tone] of shown)tones.set(path,(tones.get(path)??new Set()).add(tone));
  assert([...tones.values()].every(set=>set.size===1),'colour must not be the only difference between two icons');
  state.board=saved;await tab('Queue');await tick();await wait(item('Serialize offline'));
};
const sharing=async()=>{
  const saved=state.board,heads=main.locator('h3.bundle');
  state.board={...saved,...current(bundles)};state.board.stats=saved.stats;await tick();
  await wait(heads);assert.equal(await heads.count(),1);
  assert.match(await heads.innerText(),/^Bundle of 3 · checking on Nimbus North · 12m$/);
  assert.equal(await main.getByRole('heading',{name:'Bundle of 3 pull requests, checking on Nimbus North, for 12 minutes'}).count(),1);
  assert.equal(await heads.locator('.stepped.moving').count(),1);
  const rows=await main.locator('.queue-line').evaluateAll(lines=>lines.map(line=>line.querySelector('h2,h3')?.innerText??line.querySelector('strong').innerText));
  assert.deepEqual(rows.map(text=>text.replace(/ · checking.*/,'')),['In progress · 5','atlas#1','Bundle of 3','atlas#5','atlas#10','atlas#11','atlas#9','Queued · 1','atlas#12']);
  assert.equal(await main.locator('.bundled').count(),3);
  for(const member of await main.locator('.bundled').all()){
    assert.doesNotMatch(await member.innerText(),/checking|checks|batch|Nimbus|Running/i,'a member must not repeat the shared status');
    assert.match(await member.innerText(),/PR #\d+/);assert.equal(await member.locator('.moving').count(),0);
  }
  const left=item('Rename the release branch'),note=left.locator('.alone');
  assert.equal(await note.innerText(),'Checks alone: conflicts with staging');assert(await note.isVisible());
  assert.equal(await main.getByRole('button',{name:/Rename the release branch.*Checks alone: conflicts with staging/}).count(),1);
  assert.equal(await main.locator('.alone').count(),1);await snap('bundle');
  await page.locator('#search').fill('reading');await wait(main.getByText(/^Bundle of 3 · 1 shown · checking on Nimbus North · 12m$/));
  assert.equal(await main.locator('.bundled').count(),1);await snap('bundle-filtered');await page.locator('#search').fill('');
  await wait(item('Show the merge window'));
  await item('Keep the reading position').click();await wait(modal.locator('.peers'));
  assert.deepEqual(await modal.locator('.peers li').allInnerTexts(),['PR #19 · Follow the selected lane','PR #26 · Show the merge window in local time']);
  assert.equal(await modal.getByText(/in batch/).count(),0);await snap('bundle-detail');await close();
  await left.click();await wait(modal.getByText('Checks alone: it does not merge into the integration branch',{exact:true}));
  assert.equal(await modal.locator('.peers').count(),0);await snap('alone-detail');await close();
  for(const entry of state.board.status.queue_items){if(entry.batch)entry.batch.state='rebasing';if(entry.checks_alone)entry.checks_alone.code='new_rule';}
  await tick();await wait(main.getByText(/^Bundle of 3 · rebasing · 12m$/));await wait(main.getByText('Checks alone: new rule',{exact:true}));
  for(const entry of state.board.status.queue_items){delete entry.batch;delete entry.checks_alone;}
  await tick();await heads.waitFor({state:'detached'});assert.equal(await main.locator('.bundled,.alone').count(),0,'an older server sends no bundles');
  state.board=saved;await tick();await wait(item('Serialize offline'));
};
const actions=async()=>{
  state.board.issues[0].body += '\n\n1. **Bold _inside_**\n   - [x] Done\n\n|Client|Result|\n|:--|--:|\n|Web|~~Fail~~|\n\n[Unsafe](javascript:alert(1))';
  await page.goto(domain+'/#queue');
  await wait(item("Serialize offline"));
  await snap('queue');assert.equal(await page.locator('header img,header .brand,header .logo').count(),0);
  assert.equal(await page.evaluate(()=>window.streamUrl),'/api/v1/stream');
  assert.equal(await main.locator('.summary').count(),0);
  assert.equal(await nav.getByRole('button').count(),4);
  assert.equal(await main.locator('.item.compact-row').count(),6);
  assert.equal(await item('Serialize offline').locator('.phase-icon.moving').count(),1);
  assert.equal(await item('Follow the selected lane').locator('.stepped.moving').count(),1);
  assert.equal(await item('Move live output').locator('.moving').count(),0);
  assert.equal(await item('Move live output').locator('.reason').innerText(),'Blocked by #1');
  assert.equal(await item('Improve retry').locator('.reason').count(),0);
  assert.match(await item('Improve retry').innerText(),/needs you/i);
  await phases();await places();await sharing();await stateRows();
  const checking=item('Follow the selected lane');
  const running=stateIcon(checking,'Checking, running');
  await wait(running);assert.equal((await checking.innerText()).match(/checking|running/gi)?.join(),'Checking','a running check says so once');
  assert.doesNotMatch(await item('Serialize offline').innerText(),/Fixing/i,'a normal stage needs no word');
  const started={...state.board.events[0],seq:2001,kind:'checks-started',issue:5,
    ts:Math.floor(Date.now()/1000)-123,data:{head_sha:'abcdef01'}};
  state.board.events.unshift(started);
  await tick();await wait(checking.locator('.age').getByText('2m',{exact:true}));await snap('running');
  state.board.events.shift();await tick();
  await checking.locator('.age').getByText('2m',{exact:true}).waitFor({state:'detached'});
  assert.equal(await main.locator('.activity').count(),0);
  assert.equal(await main.locator('.rail-node').count(),0);
  assert.equal(await button('beta',main).count(),0);
  assert.equal(await button('idle',main).count(),0);
  await click('Fleet status');await named('limits');
  assert.equal(await modal.locator('.summary strong').count(),4);
  await click(/\bLive lanes/,modal);await snap('stats');await click(/\bLive lanes/,modal);
  await outside();await modal.waitFor({state:'detached'});
  await click(/^Setup/);await named('setup');
  await modal.locator('input').fill('unused');assert(!await modal.getByText('Missing test tool').isVisible());await close();
  await click('Settings');await named('settings');
  await click('Dark',modal);assert.equal(await page.locator('html').getAttribute('data-theme'),'clean-dark');await snap('settings-dark');
  await click('Light',modal);await snap('settings-light');
  await click('System',modal);await click('Limits and quotas',modal);await click('‹ Back',modal);
  await wait(button('Dark',modal));await close();
  await repos();await named('repos');await wait(item('idle',modal));await wait(item('beta',modal));
  for (const title of ['Active','Paused','Idle']) await wait(modal.getByRole('heading',{name:title}));
  const findRepo=modal.getByLabel('Filter repositories');
  await findRepo.fill('atl');assert.equal(await item('beta',modal).count(),0);
  await item('atlas',modal).locator('.stretch').click();await wait(main.locator('.rail-node'));
  assert.equal(await main.locator('.rail-node').count(),3);
  await click('Graph');assert.equal(await main.locator('.rail-node').count(),0);
  await click('Graph');await wait(main.locator('.rail-node'));
  await jobs();await top("Jobs");assert.match(await modal.locator('section h3').first().textContent(),/atlas/);
  await modal.getByLabel("Filter jobs").fill('night');
  await item('nightly',modal).locator('.stretch').click();await top('nightly');await outside();await top('Jobs');
  assert.equal(await modal.getByLabel("Filter jobs").inputValue(),'night');
  await page.keyboard.press('Escape');await modal.waitFor({state:'detached'});
  assert.match(await main.locator('.repo-select').textContent(),/atlas/);
  await click(/needs you/i);await wait(modal.getByText('Which milestone should ship first?'));
  await click('Reply');await page.getByPlaceholder('Your reply').fill('Keep this draft');
  await tick();assert.equal(await page.getByPlaceholder('Your reply').inputValue(),'Keep this draft');
  await click('Attachment 1');await snap('image');await page.keyboard.press('ArrowRight');
  await wait(page.getByText('2 / 2'));
  await wait(page.locator('.lightbox img[src$="two.png"]'));
  await page.keyboard.press('Escape');await click('Snooze 15m');
  await click(/Show 1 snoozed/);assert.equal(await page.getByPlaceholder('Your reply').inputValue(),'Keep this draft');
  await click('Snooze 15m');await close();await repos();await click('All repos',modal);
  await click('Graph');await wait(page.locator('.rail-node'));
  await main.locator('.rail-node').first().click();await snap('graph');
  assert.equal(await main.locator('.rail-node[aria-pressed="true"]').count(),1);
  assert.equal(await main.locator('.rail-node').count(),3);
  for (const node of await main.locator('.rail-node').all()) {
    const delta=await node.evaluate(el=>{
      const r=el.closest('.queue-line').querySelector('.item').getBoundingClientRect();
      const n=el.getBoundingClientRect();
      return Math.abs((n.top+n.bottom-r.top-r.bottom)/2);
    });assert(delta<1,'graph should align with the real issue');
  }
  await main.locator('.rail-node').first().click();await click('Graph');
  await options();await click('Queued only');await close();
  assert.equal(await item('Serialize offline').count(),0);assert.equal(await main.locator('.view-switch.active').count(),1);
  await options();await click('Queued only');await click('Group by epic');await close();await wait(main.locator('.epic'));
  assert.match(await main.locator('.epic').first().innerText(),/\d+\/\d+ merged/);
  await options();await click('Group by epic');await close();
  await click(/Untracked & draft/);await snap('untracked');
  await click('Link to queue · #7');await click('Mark ready');
  await click(/Untracked & draft/);
  await item('Serialize offline').click();await named('issue');
  assert.equal(await modal.locator('.issue-section[open]').count(),0);
  await wait(modal.locator('.bold.italic').filter({hasText:'inside'}));
  assert.equal(await modal.locator('.rich table .strike').innerText(),'Fail');
  assert.equal(await modal.locator('.rich .marker').filter({hasText:'☑'}).count(),1);
  assert.equal(await modal.locator('.rich img,.rich script,.rich a[href^="javascript:"]').count(),0);
  await fold('Technical details');
  await wait(modal.getByText('rust/tests' ,{exact:true}));
  await click(/Load PR/,modal);await wait(modal.locator('.add'));await snap('issue-patch');
  assert.equal(await modal.locator('.patch-notice').count(),0);await largeDiff();
  await fold('Queue actions');await modal.locator('.blockers input').fill('2,3');await tick();
  assert.equal(await modal.locator('.blockers input').inputValue(),'2,3');
  await outside();assert.match(state.dialogs.at(-1),/Discard/);
  assert.equal(await modal.locator('.blockers input').inputValue(),'2,3');
  await modal.locator('.blockers input').fill('');
  await click('View lane',modal);await wait(modal.locator('#tail'));await click('‹ Back',modal);await top('atlas#1');await close();
  await item('Move live output').click();await fold('Technical details');await wait(modal.getByText('Completed · #50'));await close();
  await backlog();await named('backlog');
  await modal.locator('select').selectOption('atlas');await wait(item('small follow-up',modal));await snap('backlog-filled');
  assert.equal(await item('small follow-up',modal).locator('.moving,.activity').count(),0);
  await click('Close',modal);await top('View options');await close();
  await tab('Events');await tab('Queue');
  await click('New issue');await named('new');
  await modal.locator('select').selectOption('atlas');await modal.getByLabel('Title').fill('Draft survives');
  await tick();assert.equal(await modal.getByLabel('Title').inputValue(),'Draft survives');
  await page.keyboard.press('Escape');assert.match(state.dialogs.at(-1),/Discard/);
  assert.equal(await modal.getByLabel('Title').inputValue(),'Draft survives');
  const prompts=state.dialogs.length;
  await page.goBack();await page.waitForURL('**/#queue');
  assert.equal(state.dialogs.length,prompts+1);
  assert.equal(await modal.getByLabel('Title').inputValue(),'Draft survives');
  state.accept=true;await outside();await modal.waitFor({state:'detached'});state.accept=false;
  await page.goBack();await wait(page.locator('header h1').getByText('Events',{exact:true}));await tab('Queue');
  await click(/▸ Merged/);await wait(item('Align the last refresh'));
  assert.equal(await item('Align the last refresh').locator('.moving,.activity').count(),0);
  const merged=item('Align the last refresh');await wait(stateIcon(merged,'Merged'));assert.doesNotMatch(await merged.innerText(),/Merged|1234567/);
  await merged.click();await wait(modal.getByText('Merged',{exact:true}));await wait(modal.locator('code').getByText('12345678',{exact:true}));await snap('merged-detail');await close();
  await click('72h');await click(/7d/);await click('24h');
  await tab('Events');await snap('events');
  for(const group of ['important','asks','merges','checks','lanes','queue','all'])await click(group,main.locator('[aria-label="Event groups"]'));
  assert.doesNotMatch(await main.locator('.item').first().innerText(),/fixture|merged/i);
  await main.locator('.item').first().click();await named('event');await wait(modal.getByText(/merged · fixture · .* · Event #1900/));
  await click(/Load PR/,modal);await wait(modal.locator('.del'));await modal.getByText('Raw JSON',{exact:true}).click();await snap('event-diff');await close();
  await wait(main.getByText(/earlier activity/i));await wait(main.getByText('No older events.'));
  await history();
  await tab('Lanes');await snap('lanes');
  await models();
  const working=item('Serialize offline');const signal=working.locator('.phase-icon.moving');assert.equal(await signal.count(),1);await wait(stateIcon(working,'Fixing'));
  assert.equal(await main.locator('.lane .activity').count(),0,'a lane row shows one icon');
  assert.doesNotMatch(await working.innerText(),/CPU|MiB|GiB/);
  for (const [role,label,kind,name,ms] of [['review','In review','breathe','phase-read',1800],['checks','Checking','stepped','phase-check',1350],['fix','Fixing','wave','phase-work',900]]) {
    state.board.lanes[0].role=role;await tick();
    await wait(working.locator('.phase-icon.moving.'+kind));await wait(stateIcon(working,label));
    assert.deepEqual(await motion(signal),[name,ms]);
  }
  const job={...state.board.lanes[0],name:'drv-atlas-job-bug-tests',issue:0,role:'bug-tests',branch:null,pr_number:null};
  state.board.lanes.push(job);await tick();
  const jobRow=main.locator('.lane').filter({hasText:'Bug tests'});await wait(stateIcon(jobRow,'Bug tests'));
  assert.deepEqual(await motion(jobRow.locator('.phase-icon.moving.wave.link')),['phase-work',900]);
  state.board.lanes.pop();await tick();
  await working.click();await wait(modal.getByText('Ready to retry.',{exact:true}));await named('lane');
  for(const text of ['fix','running'])await wait(modal.getByText(text,{exact:false}).first());
  assert.equal(await modal.locator('.between .activity i').count(),3);
  await click('Raw',modal);assert.equal(await modal.locator('#tail pre').textContent(),output);await snap('raw');
  await click('Activity',modal);await modal.locator('select').selectOption('300');
  await click('Following',modal);await click('Follow latest',modal);
  await click('Stop gracefully',modal);await click('Kill…',modal);await close();
  await tab('Queue');await jobs();await named('jobs');await item('nightly',modal).locator('.stretch').click();await named('job');
  await click('‹ Back',modal);assert.equal(await modal.locator('.ops').isVisible(),false);await fold('Fleet actions');
  for(const label of [/^Drive/,/^Housekeep/,/^Mirror sync/,/^Mirror watch/,/^Run due jobs/])await click(label,modal.locator('.ops'));
  assert.deepEqual(state.writes,[]);assert(state.dialogs.length>=9,JSON.stringify(state.dialogs));
  await close();await page.keyboard.press('5');await top('Jobs');await close();await page.keyboard.press('1');await wait(main.locator('.fleet'));
  const filterFocused=()=>page.waitForFunction(()=>document.activeElement.id==='search');
  await page.keyboard.press('/');await wait(main.locator('.queue-toolbar'));await filterFocused();assert.equal(await page.evaluate(()=>location.hash),'#queue');
  await page.keyboard.type('offline');assert.equal(await page.locator('#search').inputValue(),'offline');await page.locator('#search').blur();
  for(const [key,hint] of [['3','Search events, actors or payloads'],['4','Filter lanes, models or repos'],['2','Filter issues, repos or labels']]){
    await page.keyboard.press(key);await wait(page.getByPlaceholder(hint,{exact:true}));
    await page.keyboard.press('/');await filterFocused();await page.locator('#search').blur();
  }
  await wait(main.locator('.queue-toolbar'));
  await page.keyboard.press('/');assert.equal(await page.evaluate(()=>document.activeElement.id),'search');await page.keyboard.type('no results 454');await snap('filtered');await page.locator('#search').fill('');await page.locator('#search').blur();
  const send=async (name,path,root=page)=>{
    const size=state.writes.length;
    const completed=page.waitForResponse(r=>r.request().method()!=='GET'&&new URL(r.url()).pathname==='/api/v1'+path,{timeout:3500});
    await click(name,root);await completed;
    await page.evaluate(()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done))));
    assert.equal(state.writes.length,size+1,name+' must submit once');
    assert.equal(state.writes.at(-1).path,path);
    return state.writes.at(-1).data;
  };
  state.accept=true;
  await click(/needs you/i);await click(/Show 1 snoozed/);assert.equal((await send('Answer','/asks/q51/answer')).choice,'Keep this draft');await close();
  await click(/Untracked & draft/);await send('Link to queue · #7','/queue');assert.equal(state.writes.at(-1).data.from_pr,20);
  await send('Mark ready','/repos/atlas/pulls/21/ready');
  await item('Serialize offline').click();await fold('Queue actions');
  assert.deepEqual((await send('Move to top','/queue/atlas/reorder',modal)).order,[1,2,3,4,5,6]);
  await send('Park','/queue/atlas/1/park',modal);
  await modal.locator('.blockers input').fill('#1, #2, #3, 3');
  assert.deepEqual((await send('Save','/queue/atlas/1/blockers',modal)).blockers,[2,3]);
  await send('Remove from queue','/queue/atlas/1',modal);assert.equal(state.writes.at(-1).method,'DELETE');
  await click('New issue');await modal.locator('select').selectOption('atlas');
  await modal.getByLabel('Title').fill('New synthetic issue');await modal.getByLabel('Labels').fill('bug, accessibility');await modal.getByLabel('Add to queue').check();
  const startedWrite=page.waitForRequest(r=>r.method()==='POST'&&r.url().endsWith('/repos/atlas/issues'));
  let release;
  const held=new Promise(done=>{release=done;});
  state.beforeWrite=()=>held;
  const posting=send('Create issue','/repos/atlas/issues',modal);
  await startedWrite;
  try {
    assert(await modal.getByLabel('Title').isDisabled());
    assert(await modal.getByLabel('Add to queue').isDisabled());
    await outside();await page.keyboard.press('Escape');
    await wait(modal.getByText('Waiting for the current action to finish'));
    assert.equal(await modal.getByLabel('Title').inputValue(),'New synthetic issue');
  } finally {
    release();delete state.beforeWrite;
  }
  const posted=await posting;
  assert.equal(posted.enqueue,true);assert.deepEqual(posted.labels,['bug','accessibility']);
  await backlog();await modal.locator('select').selectOption('atlas');
  const plain=await send('Queue','/queue',modal);
  assert.equal(plain.spike,false);assert.equal(plain.spike_timebox_secs,undefined);
  await modal.getByLabel('Spike · 30 min').check();
  const spike=await send('Queue spike','/queue',modal);
  assert.equal(spike.spike,true);assert.equal(spike.spike_timebox_secs,1800);await click('‹ Back',modal);await close();
  await repos();await send('Pause','/repos/atlas/pause',modal);await send('Resume','/repos/beta/pause',modal);await close();
  await tab('Lanes');await send('Drive now','/drive');
  state.tail=output+'\n'+Array.from({length:100},(_,i)=>'Row '+i).join('\n');
  await working.click();await wait(modal.getByText('Row 99',{exact:true}));
  const log=modal.locator('#tail');
  await page.waitForFunction(()=>{const el=document.querySelector('#tail');return el.scrollTop>0&&el.scrollTop+el.clientHeight>=el.scrollHeight-2;});
  await log.evaluate(el=>{el.scrollTop=0;el.dispatchEvent(new Event('scroll'));});
  await wait(button('Follow latest',modal));await snap('tail-paused');await tick();assert.equal(await log.evaluate(el=>el.scrollTop),0);
  await click('Follow latest',modal);
  await send('Stop gracefully','/lanes/drv-atlas-1-fix/stop',modal);
  await send('Kill…','/lanes/drv-atlas-1-fix/kill',modal);
  state.board.lanes[0].exit=0;state.board.lanes[0].state='exited';await tick();
  await button('Kill…',modal).waitFor({state:'detached'});await wait(modal.getByText(/exited/i).first());await close();
  state.board.lanes[0].state='running';state.board.lanes[0].exit=null;await tick();await wait(main.locator('.phase-icon.moving'));
  await page.emulateMedia({reducedMotion:'reduce'});
  assert.equal(await main.locator('.phase-icon.moving').first().evaluate(el=>getComputedStyle(el).animationName),'none');
  await page.emulateMedia({reducedMotion:'no-preference'});
  await tab('Queue');await jobs();await fold('Fleet actions');
  for(const [label,action] of [[/^Drive/,'/drive'],[/^Housekeep/,'/ops/housekeep'],[/^Mirror sync/,'/ops/mirror-sync'],[/^Mirror watch/,'/ops/mirror-watch'],[/^Run due jobs/,'/ops/jobs-run']])await send(label,action,modal.locator('.ops'));
  await send('Run','/jobs/atlas/nightly/run',item('nightly',modal));
  assert(await button('Run',item('nightly',modal)).isDisabled());await close();
  assert(!await page.evaluate(()=>window.testFail));
  await tab('Lanes');state.fail.add('/status');await page.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));
  await wait(button('Retry'));assert.equal(await main.locator('.moving').count(),0);
  await snap('stale');state.fail.clear();await click('Retry');await wait(main.locator('.moving'));
  state.board.issues=[];state.board.lanes=[];state.board.events=[];state.board.queue=[];state.board.jobs=[];state.board.asks=[];state.board.recent_done=[];state.board.status.repos=[];
  await tick();for (const name of ['Fleet','Events','Lanes','Queue']){await tab(name);await snap('empty-'+name);}
  await jobs();await named('empty-Jobs');await close();
  await click('Settings');await tick();
  assert.equal(await button(/Update available/).count(),0);
  if (mobile)state.version='status-two';else state.header='header-two';
  await tick();await wait(modal);await close();await wait(button(/Update available/));
  assert.deepEqual(state.errors,[]);
};
const toasts=async()=>{
  const view=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,deviceScaleFactor:1});
  view.setDefaultTimeout(3000);
  const start=Date.now();
  await view.clock.install({time:start});await view.clock.pauseAt(start+1000);
  const s=await mock(view);
  s.accept=true;
  await view.addInitScript(()=>Object.defineProperty(navigator,'clipboard',{value:{writeText:async()=>{}}}));
  await view.goto(domain+'/#events');
  const open=view.locator('dialog[open]'),run=ms=>view.clock.runFor(ms);
  const toast=(text,root=view)=>root.locator('.toast').filter({hasText:text}).last();
  const shown=async(text,root)=>{for(let i=0;i<40&&!await toast(text,root).count();i++){await run(1);await view.waitForTimeout(5);}await wait(toast(text,root));};
  const gone=async()=>{assert.equal(await view.locator('.toast').count(),0,'the toast should be gone');};
  const stays=async(ms,text)=>{await run(ms-60);await wait(toast(text));await run(120);await gone();};
  const settle=async()=>{for(let i=0;i<20;i++){await run(1);await view.waitForTimeout(5);}};
  const live=async()=>{await view.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));await settle();};
  for(let i=0;i<40&&!await view.locator('main .item').count();i++){await run(5);await view.waitForTimeout(10);}
  await view.locator('main .item').first().click();
  await open.getByText('Raw JSON',{exact:true}).click();
  const copy=open.getByRole('button',{name:'Copy JSON'});
  await copy.click();await shown('Copied',open);
  await stays(4000,'Copied');
  await copy.click();await shown('Copied',open);await run(3000);
  await copy.click();await settle();await run(3000);
  await wait(toast('Copied'));await run(1200);await gone();
  await copy.click();await shown('Copied',open);
  const dismiss=toast('Copied',open).getByRole('button',{name:'Dismiss notice'});
  const box=await dismiss.boundingBox();
  if(mobile)assert(box.width>=44&&box.height>=44,'dismiss target '+box.width+'x'+box.height);
  await view.mouse.click(box.x+box.width-2,box.y+box.height/2);await gone();await wait(open);
  await open.getByRole('button',{name:'Close'}).click();
  const older=view.getByRole('button',{name:'Retry loading older events'});
  s.fail.add('/events');
  await view.getByRole('button',{name:'merges',exact:true}).click();await shown('Synthetic failure');await settle();
  await stays(7000,'Synthetic failure');
  await older.click();await shown('Synthetic failure');
  await live();await wait(toast('Synthetic failure'));
  s.fail.clear();await live();await gone();
  await tabButton(view,'Lanes').click();
  s.fail.add('/drive');
  await view.getByRole('button',{name:'Drive now'}).click();await shown('Synthetic failure');
  await live();await wait(toast('Synthetic failure'));
  assert.deepEqual(s.errors,[]);
  await view.close();
};
const repoFilter=async()=>{
  const view=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,deviceScaleFactor:1});
  view.setDefaultTimeout(3000);
  const s=await mock(view),b=s.board;
  const off={...b.status.repos[0],name:'vault',paused:true,queued:1};
  b.status.repos.push(off);
  b.queue.push({...b.queue[1],repo:'vault',issue:70,title:'Vault work'},{...b.queue[1],repo:'beta',issue:71,title:'Beta work'});
  b.lanes.push({...b.lanes[3],name:'drv-vault-70',repo:'vault',issue:70});
  b.events.unshift({...b.events[0],seq:3003,repo:'',issue:null,kind:'housekeep',data:{title:'Fleet cleanup'}},
    {...b.events[0],seq:3002,repo:'vault',issue:70,kind:'lane-failed',data:{title:'Vault failure'}},
    {...b.events[0],seq:3001,repo:'beta',issue:71,kind:'spawned',data:{title:'Beta event'}});
  b.asks.push({...b.asks[0],id:'q70',repo:'vault',issue:70,question:'Open the vault?'});
  const root=view.locator('main'),open=view.locator('dialog[open]');
  const go=(name,at=view)=>at.getByRole('button',{name,exact:typeof name==='string'}).first().click();
  const go_tab=async name=>{await tabButton(view,name).click();await wait(view.locator('header h1').getByText(name,{exact:true}));};
  const label=async want=>assert.equal((await root.locator('.repo-select span').innerText()).trim(),want);
  const live=async()=>{const done=view.waitForResponse(r=>r.url().includes('/api/v1/jobs'));await view.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));await done;await view.evaluate(()=>new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok))));};
  const rows={Queue:['Vault work','Beta work'],Lanes:['vault#70','beta#'],Events:['Vault failure','Beta event']};
  const shows=async(vault,beta)=>{
    for(const [name,[hidden,kept]] of Object.entries(rows)){
      await go_tab(name);
      for(const [text,want] of [[hidden,vault],[kept,beta]]){
        await root.locator('.item').filter({hasText:text}).first().waitFor({state:want?'visible':'detached'}).catch(()=>assert.fail(name+' '+text+' expected '+want));
      }
    }
    assert.equal(await root.locator('.item').filter({hasText:'Fleet cleanup'}).count(),Number(vault===0||beta===1));
    const overflow=await view.evaluate(()=>document.documentElement.scrollWidth-innerWidth);assert(overflow<=1,'overflow '+overflow);
  };
  const choose=async name=>{await go(/^Select repository/);await go(name,open);await open.waitFor({state:'detached'});};
  const note=root.locator('.hidden-repos');
  const shot=async name=>{if(process.env.CAPTURES)await view.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-'+name+'.png'});};
  await view.goto(domain+'/#queue');await wait(note);
  await label('Active repos');assert.equal(await note.innerText(),'1 paused repo hidden · Show all');await shot('repos-active');
  assert.match(await root.locator('.item').filter({hasText:'Beta work'}).innerText(),/Repo paused · Blocked by #1/);
  await shows(0,1);
  await go_tab('Queue');s.log={total:1000,event:seq=>({kind:'update-failed',repo:seq%10?'vault':'beta',data:{title:'Log '+seq}})};
  s.requests.length=0;await go_tab('Events');await view.waitForFunction(()=>document.querySelectorAll('main .item').length>=50);
  assert.equal(await root.locator('.item').filter({hasText:'vault'}).count(),0,'hidden repos must stay out of older events');
  assert(s.requests.filter(r=>r.includes('before_seq=')).every(r=>!r.includes('repo=')));await shot('repos-events');
  await go_tab('Lanes');delete s.log;assert.match(await root.locator('.item').filter({hasText:'beta#2'}).first().innerText(),/Repo paused/);
  await go(/needs you/i);await wait(open.getByText('Open the vault?'));assert.match(await view.locator('header .tools .need').first().innerText(),/2/);
  await go('Close',open);await open.waitFor({state:'detached'});
  await go_tab('Queue');await go('Show all');await label('All repos');assert.equal(await note.count(),0);
  await shows(1,1);await label('All repos');
  await go(/^Select repository/);assert.equal((await open.locator('[aria-current="true"]').innerText()).trim(),'All repos');await shot('repos-sheet');
  await open.locator('.item').filter({hasText:'vault'}).locator('.stretch').click();await open.waitFor({state:'detached'});
  await label('vault');await shows(1,0);
  await view.reload();await wait(note);await label('Active repos');
  off.paused=false;await live();await note.waitFor({state:'detached'});await shows(1,1);
  off.paused=true;await live();await wait(note);await shows(0,1);
  b.lanes.find(l=>l.name==='drv-vault-70').state='blocked';await live();await shows(1,1);
  b.lanes.find(l=>l.name==='drv-vault-70').state='exited';await live();await shows(0,1);
  await go_tab('Lanes');await go('Drive now');assert.match(s.dialogs.at(-1),/^Drive for All repos\?/);
  await go_tab('Queue');await go('Jobs',root);await open.locator('summary').filter({hasText:'Fleet actions'}).click();
  assert.match(await open.locator('.ops button').first().innerText(),/All repos/);
  s.accept=true;const sent=view.waitForRequest(r=>r.url().endsWith('/api/v1/drive'));await go(/^Drive/,open.locator('.ops'));
  assert.equal(JSON.parse((await sent).postData()||'{}').repo??null,null);
  await go('Close',open);await open.waitFor({state:'detached'});
  for(const repo of b.status.repos)repo.paused=true;
  b.lanes.length=0;await live();await wait(root.getByText(/^No active repos · 5 paused repos hidden/));await shot('repos-none');
  assert.equal(await root.getByText('No matching queue items').count(),0);
  await go('Show all');await label('All repos');await wait(root.locator('.item').filter({hasText:'Vault work'}));
  assert.deepEqual(s.errors,[]);
  await view.close();
};
const softLook=async()=>{
  const inks={Fixing:'--fix','Checking, running':'--model','Needs you':'--need'};
  await Promise.all(['light','dark'].map(async scheme=>{
    const view=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,colorScheme:scheme,deviceScaleFactor:1});
    view.setDefaultTimeout(5000);
    const s=await mock(view),bar=view.locator('nav.tabs'),height=()=>bar.evaluate(el=>el.offsetHeight);
    s.board.events=Array.from({length:60},(_,n)=>({...s.board.events[0],seq:5000-n}));
    s.board.lanes=Array.from({length:4},(_,n)=>s.board.lanes.map(lane=>({...lane,name:lane.name+'-'+n}))).flat();
    const settle=()=>view.waitForTimeout(450);
    for(const name of ['queue','lanes','events']){
      await view.goto(domain+'/#'+name);await view.reload();await wait(view.locator('main .item'));await settle();
      if(process.env.CAPTURES)await view.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-'+name+'-'+scheme+'.png'});
      if(name==='queue')for(const [text,ink] of Object.entries(inks)){
        const [seen,want]=await view.locator('main .item').getByRole('img',{name:text,exact:true}).first().evaluate((el,ink)=>{
          const probe=document.createElement('i');probe.style.color='var('+ink+')';el.append(probe);
          const colors=[getComputedStyle(el).color,getComputedStyle(probe).color];probe.remove();return colors;
        },ink);
        assert.equal(seen,want,text+' in '+scheme);
      }
      const full=await height(),scrolls=await view.evaluate(()=>document.documentElement.scrollHeight-innerHeight);
      if(name!=='queue')assert(scrolls>200,name+' must have enough rows to scroll');
      if(scrolls>120){
        await view.evaluate(()=>scrollTo(0,100));await settle();assert(await height()<full,name+' tab bar must shrink while scrolling down');
        await view.evaluate(()=>scrollTo(0,60));await settle();assert.equal(await height(),full,name+' tab bar must grow back');
      }
      await view.evaluate(()=>scrollTo(0,document.documentElement.scrollHeight));await settle();
      await view.evaluate(()=>scrollTo(0,document.documentElement.scrollHeight));await settle();
      const [end,top,extra]=await view.evaluate(()=>[Math.max(...[...document.querySelectorAll('main :is(.item,summary,button,p)')].filter(el=>el.checkVisibility()).map(el=>el.getBoundingClientRect().bottom)),
        document.querySelector('nav.tabs').getBoundingClientRect().top,document.documentElement.scrollWidth-innerWidth]);
      assert(end<=top,name+' last row ends at '+end+' under the tab bar at '+top);
      assert(extra<=0,name+' scrolls sideways by '+extra);
    }
    assert.deepEqual(s.errors,[]);await view.close();
  }));
};
const pet=name=>readFileSync('dist/pet-'+name+'.png');
const fleetView=async()=>{
  await Promise.all(['light','dark'].map(async scheme=>{
    const view=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,colorScheme:scheme,deviceScaleFactor:2});
    view.setDefaultTimeout(5000);
    const s=await mock(view),b=s.board,root=view.locator('main'),pets=root.locator('button.pet:not(.rest)'),open=view.locator('dialog[open]');
    const base=b.lanes[0],roles=['fix','impl','review','checks'],agents=['claude-acp','antigravity-acp','codex-acp'];
    const says=async(title,detail)=>{
      await wait(root.locator('.verdict h2').getByText(title,{exact:true}));
      assert.equal(await root.locator('.verdict p').innerText(),detail);
    };
    const live=async()=>{const done=view.waitForResponse(r=>r.url().includes('/api/v1/pets'));await view.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));await (await done).finished();await view.evaluate(()=>new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok))));};
    const drawn=n=>view.waitForFunction(n=>{const all=[...document.querySelectorAll('.pet .portrait')];
      return all.length===n&&all.every(el=>el.width===192&&el.getContext('2d').getImageData(0,0,192,208).data.some(v=>v));},n);
    const frames=()=>view.evaluate(()=>[...document.querySelectorAll('.pet .portrait')].map(el=>el.getContext('2d').getImageData(0,0,192,208).data.reduce((sum,v,n)=>(sum*31+v+n)>>>0,7)));
    const moves=async want=>{const first=await frames();await view.waitForTimeout(700);const next=await frames();assert.equal(first.some((sum,n)=>sum!==next[n]),want,'pets move: '+want);};
    const shot=async name=>{
      if(process.env.CAPTURES)await view.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-fleet-'+name+'-'+scheme+'.png'});
      const extra=await view.evaluate(()=>document.documentElement.scrollWidth-innerWidth);assert(extra<=0,name+' scrolls sideways by '+extra);
    };
    const crew=n=>Array.from({length:n},(_,i)=>({...base,name:'drv-atlas-'+(200+i),repo:'atlas',issue:200+i,role:roles[i%4],acp:agents[i%3],state:'working',exit:null}));
    const staff=async n=>{b.lanes=crew(n);await live();await drawn(Math.min(n,n>24?23:24));};
    const ask={...b.asks[0]};
    b.asks=[];b.queue=[];b.lanes=[];
    await view.goto(domain+'/');await wait(view.locator('header h1').getByText('Fleet',{exact:true}));
    assert.equal(await view.locator('nav button').first().innerText(),'Fleet');
    await says('All good','');await wait(root.getByText('No lanes working'));assert.equal(await pets.count(),0);await shot('0');
    await staff(1);await says('All good','1 lane working');await shot('1');
    b.asks=[{...ask,id:'q207',repo:'atlas',issue:207,question:'Keep the old import format?'}];
    await staff(8);await says('Needs a look','1 thing');await shot('8');
    assert.equal(await root.locator('.pet .call').count(),1);assert.match(await pets.nth(7).getAttribute('aria-label'),/atlas#207.*needs you/);
    await moves(true);
    const asked=root.locator('.need-row').first();assert.match(await asked.innerText(),/atlas#207\s+Keep the old import format\?/);
    await asked.click();await wait(open.getByText('Keep the old import format?'));await view.keyboard.press('Escape');await open.waitFor({state:'detached'});
    await pets.first().click();await wait(open.locator('#tail'));await view.keyboard.press('Escape');await open.waitFor({state:'detached'});
    await view.emulateMedia({colorScheme:scheme,reducedMotion:'reduce'});await staff(8);
    await view.waitForFunction(()=>true);await view.waitForTimeout(5200);await moves(false);await shot('still');
    await view.emulateMedia({colorScheme:scheme,reducedMotion:'no-preference'});await view.waitForTimeout(5200);await moves(true);
    const hide=on=>view.evaluate(on=>{Object.defineProperty(document,'hidden',{configurable:true,get:()=>on});document.dispatchEvent(new Event('visibilitychange',{bubbles:true}));},on);
    await hide(true);await moves(false);await hide(false);await moves(true);
    await staff(30);assert.equal(await pets.count(),23);assert.equal(await root.locator('.rest').innerText(),'+7');await says('Needs a look','1 thing');await shot('30');
    b.asks=Array.from({length:12},(_,n)=>({...ask,id:'q'+n,repo:'atlas',issue:200+n,question:'Question '+n}));
    await staff(12);await says('Needs a look','12 things');assert.equal(await root.locator('.need-row').count(),12);await shot('many');
    b.asks=[];await staff(8);
    const since=Math.floor(Date.now()/1000)-700,sheet=id=>({id,name:id,rows:9,sheet:'/api/v1/pets/'+id+'/sheet?v=1'});
    s.sheets={fox:pet('bunny')};s.pets={pets:[sheet('fox'),sheet('lost')],agents:{claude:'fox',codex:'lost'},default:'fox'};
    s.needs={ok:false,items:[{id:'stuck-lane:drv-atlas-201',kind:'stuck-lane',repo:'atlas',issue:201,pr:38,title:'Import old recipes',since,agent:'antigravity'},
      {id:'mirror:atlas:main:example.com',kind:'mirror',repo:'atlas',issue:null,pr:null,title:'The mirror refuses each push',since,agent:null}],unreadable:[{source:'lanes',repo:null,detail:'busy'}]};
    await live();await says('Needs a look','2 things · Could not read lanes');await drawn(8);
    assert.match(await root.locator('.need-row').first().innerText(),/Stuck\s+PR #38\s+11m/);assert.equal(await root.locator('div.need-row').count(),1);
    const stacked=await root.locator('.need-row .state-end').evaluateAll(all=>all.map(end=>{
      const [mark,age]=['.phase-icon','.age'].map(part=>end.querySelector(part).getBoundingClientRect());
      return age.top>=mark.bottom-1&&Math.abs(age.right-mark.right)<=2&&mark.width>=17;
    }));
    assert.deepEqual(stacked,[true,true],'the age must stay below the icon');await shot('server');
    s.needs={ok:true,items:[],unreadable:[]};await live();await says('All good','8 lanes working');
    s.fail.add('/status');await view.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));
    await wait(root.locator('.verdict h2').getByText('Out of date',{exact:true}));assert.match(await root.locator('.verdict p').innerText(),/^Last update/);
    assert.equal(await root.getByText('All good').count(),0);await moves(false);await shot('stale');
    assert.deepEqual(s.errors,[]);await view.close();
  }));
};
const petsView=async()=>{
  await Promise.all(['light','dark'].map(async scheme=>{
    const view=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,colorScheme:scheme,deviceScaleFactor:2});
    view.setDefaultTimeout(5000);
    const s=await mock(view),b=s.board,open=view.locator('dialog[open]'),cards=open.locator('.agent-pet'),tiles=open.locator('.shelf button');
    const go=(name,root=open)=>root.getByRole('button',{name,exact:typeof name==='string'}).first().click();
    const title=text=>wait(open.locator('#sheet-title').getByText(text,{exact:true}));
    const alarm=text=>wait(open.locator('[role=alert]').getByText(text));
    const live=async()=>{const done=view.waitForResponse(r=>r.url().endsWith('/api/v1/pets'));await view.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));await (await done).finished();};
    const writes=()=>s.writes.map(w=>w.method+' '+w.path);
    const shows=async(...want)=>{for(const [n,text] of want.entries())await wait(cards.nth(n).filter({hasText:text}));};
    const drawn=root=>view.waitForFunction(root=>{const all=[...document.querySelectorAll(root+' .portrait')];
      return all.length>0&&all.every(el=>el.width===192&&el.getContext('2d').getImageData(0,0,192,208).data.some(v=>v));},root);
    const shot=async name=>{
      if(process.env.CAPTURES)await view.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-pets-'+name+'-'+scheme+'.png'});
      const extra=await open.evaluate(el=>el.scrollWidth-el.clientWidth);assert(extra<=0,name+' scrolls sideways by '+extra);
    };
    b.asks=[];b.queue=[];b.lanes=[{...b.lanes[0],name:'drv-atlas-207',acp:'codex-acp',state:'working',exit:null}];
    await view.emulateMedia({colorScheme:scheme,reducedMotion:'reduce'});
    await view.goto(domain+'/');await go('Settings',view.locator('header'));await title('Settings');
    assert.equal(await open.getByRole('heading',{name:'Pets'}).count(),0,'an old server has no pets part');
    s.sheets=Object.fromEntries(['horse','sheepdog','drop','bunny','fox','owl'].map(id=>[id,pet({fox:'bunny',owl:'drop'}[id]??id)]));
    s.pets={pets:[...['horse','sheepdog','drop','bunny'].map(id=>listed(id,id[0].toUpperCase()+id.slice(1))),listed('aardvark','Aardvark')],agents:{antigravity:'drop',claude:'sheepdog',codex:'horse'},default:'horse'};
    s.sheets.aardvark=pet('sheepdog');
    await live();await wait(open.getByRole('heading',{name:'Pets'}));
    await go('Pick an agent or Drover, then its pet');await title('Pets');await shows(/Claude\s*Sheepdog/,/Codex\s*Horse/,/Antigravity\s*Drop/,/Drover\s*Sheepdog/);
    assert.deepEqual((await tiles.allInnerTexts()).map(t=>t.trim().split(/\s+/).at(-1)),['Horse','Sheepdog','Drop','Bunny','Aardvark','pet']);
    assert.match(await open.innerText(),/Added pets are made by other people\./);
    await drawn('dialog');await shot('shelf');

    const lane=()=>view.locator('.herd .portrait').first().evaluate(el=>el.getContext('2d').getImageData(0,0,192,208).data.reduce((sum,v,n)=>(sum*31+v+n)>>>0,7));
    await drawn('.herd');const before=await lane();
    await cards.nth(1).click();assert.equal(await cards.nth(1).getAttribute('aria-pressed'),'true');assert.equal(await tiles.nth(0).getAttribute('aria-pressed'),'true');
    await tiles.nth(3).click();await shows(/Claude\s*Sheepdog/,/Codex\s*Bunny/);assert.deepEqual(writes(),['PUT /pets/agents/codex']);
    assert.equal(await tiles.nth(3).getAttribute('aria-pressed'),'true');
    await view.waitForTimeout(100);assert.notEqual(await lane(),before,'the open Fleet screen must show the new pet');
    await cards.nth(3).click();await tiles.nth(2).click();await shows(/Claude\s*Sheepdog/,/Codex\s*Bunny/,/Antigravity\s*Drop/,/Drover\s*Drop/);
    assert.deepEqual(writes(),['PUT /pets/agents/codex','PUT /pets/agents/drover']);await cards.nth(1).click();
    s.pets.agents.claude='drop';await live();await shows(/Claude\s*Drop/);

    await tiles.last().click();await title('Add a pet');
    const link=open.getByLabel('Link'),file=open.locator('input[type=file]'),get='Get the pet';
    assert(await open.getByRole('button',{name:get}).isDisabled());
    await link.fill('https://example.com/page');await go(get);await alarm('the link did not answer with a file');assert.equal(await open.locator('.toast').filter({hasText:'did not answer'}).count(),0,'one reason is enough');assert(await file.isHidden());await shot('refused');
    await file.setInputFiles({name:'odd.zip',mimeType:'application/zip',buffer:zip([['a.txt',Buffer.from('a')]])});
    await alarm('the zip must hold exactly 2 files, and holds 1');
    await file.setInputFiles({name:'big.zip',mimeType:'application/zip',buffer:Buffer.alloc((16<<20)+1)});await alarm('larger than 16 MB');

    s.writes.length=0;
    const fox={name:'fox.zip',mimeType:'application/zip',buffer:petZip('fox','Fox',pet('bunny'))};
    await file.setInputFiles(fox);await wait(open.getByText('It is not added yet.'));await drawn('.offered');await shot('file');
    assert.deepEqual(writes(),[],'nothing is sent before you agree');
    await go('Cancel');await wait(link);assert.deepEqual(writes(),[]);
    await file.setInputFiles(fox);s.cutOff=true;await go('Add this pet');await title('Pets');s.cutOff=false;
    assert.deepEqual(writes(),['POST /pets']);assert(s.writes[0].body.equals(fox.buffer)&&s.writes[0].type==='application/zip');
    await wait(tiles.filter({hasText:'Fox'}));

    s.writes.length=0;await go(/Add a pet/);await title('Add a pet');
    await link.fill('https://codex-pets.net/#/pets/owl');await go(get);await wait(open.getByText('Keep it?'));await drawn('.offered');await shot('link');
    await go("Don't keep it");await wait(link);assert.deepEqual(writes(),['POST /pets','DELETE /pets/owl']);
    s.cutOff=true;await link.fill('https://codex-pets.net/#/pets/owl');await go(get);await alarm(/Drover may still have added the pet/);s.cutOff=false;
    s.pets.pets=s.pets.pets.filter(p=>p.id!=='owl');
    await go(get);await wait(open.getByText('Keep it?'));s.accept=false;await go('Close');await wait(open.getByText('Keep it?'));
    s.accept=true;await go('Close');await title('Pets');await view.waitForFunction(()=>true);
    for(let n=0;n<40&&s.pets.pets.some(p=>p.id==='owl');n++)await view.waitForTimeout(50);
    assert(!s.pets.pets.some(p=>p.id==='owl'),'leaving without a decision keeps nothing');
    await go(/Add a pet/);await link.fill('https://codex-pets.net/#/pets/owl');await go(get);await go('Keep it');await title('Pets');await wait(tiles.filter({hasText:'Owl'}));

    await cards.nth(0).click();await tiles.filter({hasText:'Fox'}).click();await shows(/Claude\s*Fox/);
    s.writes.length=0;s.accept=false;await go('Remove a pet');assert(await tiles.filter({hasText:'Horse'}).isDisabled());await shot('remove');
    await go('Remove Fox');assert.match(s.dialogs.at(-1),/^Remove Fox\?\s+Claude uses it now and goes back to its default pet\./);assert.deepEqual(writes(),[]);
    s.accept=true;await go('Remove Fox');await shows(/Claude\s*Horse/);await tiles.filter({hasText:'Fox'}).waitFor({state:'detached'});assert.deepEqual(writes(),['DELETE /pets/fox']);
    assert.deepEqual(s.errors,[]);await view.close();
  }));
};
const petRows=async()=>{
  await Promise.all(['light','dark'].map(async scheme=>{
    const view=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,colorScheme:scheme,deviceScaleFactor:2});
    view.setDefaultTimeout(8000);
    await view.addInitScript(()=>{
      const draw=CanvasRenderingContext2D.prototype.drawImage;window.decoded=[];
      CanvasRenderingContext2D.prototype.drawImage=function(image,...rest){if(image instanceof HTMLImageElement)window.decoded.push(new URL(image.src).pathname);return draw.call(this,image,...rest);};
    });
    const s=await mock(view),b=s.board,rows=view.locator('main .item'),lane=b.lanes[0],entry=b.queue[0];
    const agents=['claude-acp','antigravity-acp','codex-acp','somebody-new'],roles=['fix','impl','review','checks'],stages=['fix','impl','review','checking'];
    const live=async()=>{const done=view.waitForResponse(r=>r.url().includes('/api/v1/jobs'));await view.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));await done;await view.evaluate(()=>new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok))));};
    const fill=n=>{
      b.asks=[];b.issues=[];b.recent_done=[];
      b.lanes=Array.from({length:n},(_,i)=>({...lane,name:'drv-atlas-'+(200+i),repo:'atlas',issue:200+i,role:roles[i%4],acp:agents[i%4],account:null,state:'working',exit:null}));
      b.queue=Array.from({length:n+1},(_,i)=>({...entry,repo:'atlas',issue:200+i,position:i+1,title:'Row '+i,stage:i<n?stages[i%4]:'queued',lane:i<n?'drv-atlas-'+(200+i):null,blocked_by:[],waiting:null,pr_number:null}));
    };
    const slots=()=>rows.evaluateAll(all=>all.map(row=>{
      const slot=row.querySelector('.row-pet'),art=slot.querySelector('.portrait'),box=slot.getBoundingClientRect(),cell=art?.getBoundingClientRect();
      const inside=!cell||cell.width>10&&cell.left>=0&&cell.right<=row.querySelector('.headline').getBoundingClientRect().left+4;
      return {title:Math.round(row.querySelector('.headline').getBoundingClientRect().left),size:[box.width,box.height],agent:slot.getAttribute('aria-label'),inside,
        drawn:!!art&&art.width===192&&art.getContext('2d').getImageData(0,0,192,208).data.some(v=>v)};
    }));
    const drawn=n=>view.waitForFunction(n=>{const all=[...document.querySelectorAll('.row-pet .portrait')];return all.length===n&&all.every(el=>el.width===192&&el.getContext('2d').getImageData(0,0,192,208).data.some(v=>v));},n);
    fill(4);
    for(const [name,pets] of [['queue',4],['lanes',4]]){
      await view.goto('about:blank');await view.goto(domain+'/#'+name);await wait(rows);await drawn(pets);
      const seen=await slots();
      assert.equal(new Set(seen.map(row=>row.title)).size,1,name+' titles must line up '+JSON.stringify(seen));
      assert(seen.every(row=>row.inside&&row.size[0]===38&&row.size[1]===36),name+' pets must stay in their space '+JSON.stringify(seen));
      assert.deepEqual(seen.map(row=>row.agent).filter(Boolean).sort(),['Antigravity','Claude','Codex','Somebody new']);
      assert.equal(seen.filter(row=>!row.drawn).length,seen.length-pets);
      if(name==='queue')assert.equal(seen.length,5,'a row with no agent keeps its place');
      if(process.env.CAPTURES)await view.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-pets-'+name+'-'+scheme+'.png'});
      const extra=await view.evaluate(()=>document.documentElement.scrollWidth-innerWidth);assert(extra<=0,name+' scrolls sideways by '+extra);
    }
    fill(200);await view.goto('about:blank');await view.goto(domain+'/#queue');await wait(rows);await drawn(200);await live();
    const frames=await view.evaluate(async()=>{
      const gaps=[];let last=performance.now();
      for(let n=0;n<90;n++){await new Promise(ok=>requestAnimationFrame(ok));const now=performance.now();gaps.push(now-last);last=now;scrollBy(0,60);}
      return gaps.sort((a,b)=>a-b);
    });
    const decoded=await view.evaluate(()=>window.decoded);
    assert.deepEqual([...decoded].sort(),[...new Set(decoded)].sort(),'each picture must be decoded once for 200 rows');
    assert.deepEqual(decoded.map(path=>path.replace(/\D*pet-|\.png/g,'')).sort(),['drop','horse']);
    console.log(scheme+': 200 rows, '+decoded.length+' pictures decoded, frame '+frames[45].toFixed(1)+' ms (median), '+frames[85].toFixed(1)+' ms (95%)');
    b.lanes=[];for(const waiting of b.queue)Object.assign(waiting,{stage:'queued',lane:null});
    await live();if(!mobile)await wait(rows.locator('.rank').getByText('201',{exact:true}));
    const lefts=await rows.evaluateAll(all=>[...new Set(all.map(row=>Math.round(row.querySelector('.headline').getBoundingClientRect().left)))]);
    assert.equal(lefts.length,1,'titles must line up from rank 1 to 201, not at '+lefts);
    assert.deepEqual(s.errors,[]);await view.close();
  }));
};
const markRows=async()=>{
  await Promise.all(['light','dark'].map(async scheme=>{
    const view=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,colorScheme:scheme,deviceScaleFactor:2});
    view.setDefaultTimeout(8000);
    const s=await mock(view),b=s.board,rows=view.locator('main .item'),lane=b.lanes[0],entry=b.queue[0];
    const live=async()=>{const done=view.waitForResponse(r=>r.url().includes('/api/v1/jobs'));await view.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));await done;await view.evaluate(()=>new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok))));};
    const wants=[
      ['fix','lane working (fix)','Codex','',false,/^PR #300$/],
      ['checking','checks running','Drover','model',false,/^Checking\s+PR #301\s+Nimbus North$/],
      ['fix','heavy build slot busy','Drover','muted',true,/^PR #302\s+heavy build slot busy$/],
      ['review',null,'Drover, waiting','muted',true,/^PR #303$/],
      ['checking','held behind #9','Drover','muted',true,/^PR #304\s+held behind #9$/],
      ['waiting-ask',null,'Drover','need',false,/^Needs you\s+PR #305$/],
      ['parked','parked','Drover','muted',true,/^Parked\s+PR #306$/],
      ['queued','in-flight cap reached',null,'',false,/^PR #307\s+in-flight cap reached$/],
    ];
    b.asks=[];b.issues=[];b.recent_done=[];
    b.lanes=[{...lane,name:'drv-atlas-200',repo:'atlas',issue:200,role:'fix',acp:'codex-acp',account:null,state:'working',exit:null}];
    b.queue=wants.map(([stage,waiting],n)=>({...entry,repo:'atlas',issue:200+n,position:n+1,title:'Row '+n,stage,waiting,lane:n?null:'drv-atlas-200',blocked_by:[],pr_number:300+n,pr_draft:false,
      ...n===1&&{check:{runs_on:{name:'Nimbus North',place:'cloud'}}}}));
    b.status.queue_items=[];
    const drawn=n=>view.waitForFunction(n=>{const all=[...document.querySelectorAll('.row-pet .portrait')];return all.length===n&&all.every(el=>el.width===192&&el.getContext('2d').getImageData(0,0,192,208).data.some(v=>v));},n);
    const frames=()=>rows.evaluateAll(all=>all.map(row=>{const art=row.querySelector('.portrait');return art?art.getContext('2d').getImageData(0,0,192,208).data.reduce((sum,v,n)=>(sum*31+v+n)>>>0,7):0;}));
    const check=async name=>{
      await drawn(7);
      const seen=await rows.evaluateAll(all=>all.map(row=>{
        const slot=row.querySelector('.row-pet'),mark=slot.querySelector('.mark'),art=slot.querySelector('.portrait'),head=row.querySelector('.headline').getBoundingClientRect(),meta=row.querySelector('.meta'),box=mark?.getBoundingClientRect();
        return {says:slot.getAttribute('aria-label'),tone:mark?.className.replace('mark ','')??'',path:mark?.querySelector('path').getAttribute('d')??'',dim:!!art&&getComputedStyle(art).opacity==='0.55',
          text:meta.innerText.trim(),left:Math.round(head.left),clear:!box||box.right<=head.left&&box.width===16,line:meta.getBoundingClientRect().height};
      }));
      for(const [n,[,,says,tone,dim,text]] of wants.entries()){
        assert.deepEqual([seen[n].says,seen[n].tone,seen[n].dim],[says,tone,dim],name+' row '+n);assert.match(seen[n].text,text,name+' row '+n);
      }
      assert.equal(new Set(seen.map(row=>row.left)).size,1,name+' titles must line up');assert(seen.every(row=>row.clear),name+' a badge must stay beside the title '+JSON.stringify(seen));
      assert(new Set(seen.map(row=>row.line)).size===1,name+' rows must keep one line '+JSON.stringify(seen.map(row=>row.line)));
      assert.equal(new Set(seen.map(row=>row.path)).size,5,name+' each state needs its own badge');
      const extra=await view.evaluate(()=>document.documentElement.scrollWidth-innerWidth);assert(extra<=0,name+' scrolls sideways by '+extra);
      if(process.env.CAPTURES)await view.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-marks-'+name+'-'+scheme+'.png'});
    };
    await view.goto(domain+'/#queue');await wait(rows);await check('sheepdog');
    const first=await frames();
    await view.waitForFunction(()=>new Promise(ok=>setTimeout(()=>ok(true),700)));
    const later=await frames();
    assert.deepEqual([2,3,4,6].map(n=>first[n]===later[n]),[true,true,true,true],'a waiting or held pet keeps still');
    assert(first[4]===first[6]&&first[4]!==first[2],'a held pet closes its eyes');
    await view.emulateMedia({colorScheme:scheme,reducedMotion:'reduce'});await view.reload();await wait(rows);await drawn(7);
    const rest=await frames();await view.waitForTimeout(500);assert.deepEqual(await frames(),rest,'pets keep still with Reduce Motion');
    s.sheets=Object.fromEntries(['horse','bunny'].map(id=>[id,pet(id)]));
    s.pets={pets:[listed('horse','Horse'),listed('bunny','Bunny')],agents:{codex:'bunny',claude:'bunny',drover:'bunny'},default:'horse'};
    await live();await view.waitForResponse(r=>r.url().includes('/pets/bunny/sheet')).catch(()=>{});await check('same-pet');
    await view.evaluate(()=>{document.documentElement.style.fontSize='200%';});
    const wide=await view.evaluate(()=>document.documentElement.scrollWidth-innerWidth);assert(wide<=0,'large text scrolls sideways by '+wide);
    if(process.env.CAPTURES)await view.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-marks-large-'+scheme+'.png'});
    assert.deepEqual(s.errors,[]);await view.close();
  }));
};
const testRows=async()=>{
  await Promise.all(['light','dark'].map(async scheme=>{
    const view=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,colorScheme:scheme,deviceScaleFactor:2});
    view.setDefaultTimeout(8000);
    const s=await mock(view),b=s.board,root=view.locator('main'),lane=b.lanes[0],entry=b.queue[0],now=Math.floor(Date.now()/1000);
    const live=async()=>{const done=view.waitForResponse(r=>r.url().includes('/api/v1/jobs'));await view.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));await done;await view.evaluate(()=>new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok))));};
    const heads=()=>root.locator('h2').allInnerTexts(),tests=root.locator('.item.test'),tabs=view.locator('nav.tabs');
    const counts=async n=>{
      const text=n?String(n):null;
      await view.waitForFunction(text=>(document.querySelector('nav.tabs .count')?.textContent??null)===text,text);
      assert.equal(await tabs.locator('.count').count(),n?1:0,'only Lanes has a number');
      await wait(tabs.getByRole('button',{name:n?new RegExp('^Lanes\\s*'+n+' active$'):'Lanes',exact:true}));
    };
    const shot=async name=>{const extra=await view.evaluate(()=>document.documentElement.scrollWidth-innerWidth);assert(extra<=0,name+' scrolls sideways by '+extra);if(process.env.CAPTURES)await view.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-testing-'+name+'-'+scheme+'.png'});};
    const titles=['Nightly backup reads the new store','Sign in with the managed identity','Start a retried run by hand','An open tab keeps the old account after it changes in another tab','Field and daily report polish'];
    const row=(n,stage,waiting,title)=>({...entry,repo:'atlas',issue:200+n,position:n,title,stage,waiting,lane:null,blocked_by:[],last_verdict:null,pr_number:300+n,pr_draft:false,updated_at:now-60*(4+n*7)});
    b.asks=[];b.issues=[];b.recent_done=[];b.events=[];b.status.queue_items=[];b.status.active_lanes=[];
    b.lanes=[{...lane,name:'drv-atlas-100',repo:'atlas',issue:100,role:'impl',acp:'claude-acp',state:'working',exit:null,since:now-900}];
    b.queue=[{...row(-100,'impl','lane working (impl)','Import old recipes'),lane:'drv-atlas-100',pr_number:null},...titles.map((title,n)=>row(n+1,'checking','checks running',title)),
      row(11,'checking','heavy build slot busy','Waits for a slot'),row(12,'checking','held behind #161 (both PRs change lib.rs)','Held'),row(13,'parked','parked','Parked')];
    await view.goto(domain+'/#lanes');await wait(tests);
    assert.deepEqual(await heads(),['working · 1','testing · 5']);await counts(6);
    assert.match((await tests.first().innerText()).replace(/\s+/g,' '),/^atlas#201 Nightly backup reads the new store PR #301 11m$/);
    assert.equal(await tests.locator('.badge').count(),0,'an older server names no machine');
    assert.equal(await tests.locator('.phase-icon.stepped.moving').count(),5);await shot('five');
    b.status.queue_items=[{repo:'atlas',issue:201,check:{runs_on:{name:'Nimbus North',place:'cloud'},since:now-120}}];await live();
    await wait(tests.first().getByRole('img',{name:'Runs on Nimbus North, cloud machine',exact:true}));
    assert.equal(await tests.locator('.badge').count(),1);assert.equal(await tests.first().locator('.age').innerText(),'2m');await shot('machine');
    await view.locator('#search').fill('managed');await view.waitForFunction(()=>document.querySelectorAll('main .item').length===1);assert.deepEqual(await heads(),['testing · 1']);await view.locator('#search').fill('');
    await tests.first().click();await wait(view.locator('dialog[open] .issue-title').getByText(titles[0]));await view.keyboard.press('Escape');
    b.lanes=[];await live();await view.waitForFunction(()=>!document.querySelector('main .lane'));
    await counts(5);assert.deepEqual(await heads(),['testing · 5']);assert.equal(await root.getByText('No matching lanes').count(),0,'checks alone are not an empty page');await shot('no-agents');
    b.lanes=[{...lane,name:'drv-atlas-100',repo:'atlas',issue:100,role:'impl',acp:'claude-acp',state:'working',exit:null,since:now-900}];
    b.queue=b.queue.filter(q=>q.waiting!=='checks running');await live();await wait(root.locator('.lane'));
    assert.deepEqual(await heads(),['working · 1']);await counts(1);await shot('none');
    b.lanes=[];await live();await wait(root.getByText('No matching lanes'));await counts(0);
    const members=[204,201,203,202],retry=n=>{
      b.queue=members.map(issue=>({...row(issue-200,'checking','checks running'+(n<4?' on '+n+' of 4 PRs to find the failing one':'')+' (in batch b7f3)',titles[issue-201])}));
      b.status.queue_items=members.map(issue=>({repo:'atlas',issue,batch:{id:'b7f3',state:'checking',since:now-120,members:members.map(issue=>({issue,pr:issue+100}))}}));
    };
    for(const n of [2,4]){
      retry(n);await live();await counts(n);assert.deepEqual(await heads(),['testing · '+n]);
      assert.deepEqual((await tests.locator('strong').allInnerTexts()).sort(),members.slice(0,n).map(issue=>'atlas#'+issue).sort());
      await shot('batch-'+n);
    }
    assert.deepEqual(s.errors,[]);await view.close();
  }));
};
const only=process.argv[4];
try{if(!only)await actions();if(!only||only==='repos')await repoFilter();if(!only||only==='testing')await testRows();if(!only||only==='toasts')await toasts();if(!only||only==='look')await softLook();if(!only||only==='fleet')await fleetView();if(!only||only==='pets'){await petsView();await petRows();}if(!only||only==='pets'||only==='marks')await markRows();console.log('ok',mode,width);}
catch(err){console.log(String(err.stack||err).slice(0,1400),state.errors.slice(0,2),state.requests.slice(-11),(await page.locator('body').innerText()).slice(0,560));process.exitCode=1;}
finally{await browser.close();}
