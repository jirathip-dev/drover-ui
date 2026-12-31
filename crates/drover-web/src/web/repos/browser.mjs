import assert from 'node:assert/strict';
import {mock,domain} from '../../../../../scripts/mock-board.mjs';
import {mode,width,browser,mobile,wait,tabButton} from '../../../../../scripts/browser/kit.mjs';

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

export const parts={repos:[repoFilter]};
