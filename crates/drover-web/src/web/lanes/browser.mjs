import assert from 'node:assert/strict';
import {mock,domain} from '../../../../../scripts/mock-board.mjs';
import {mode,width,browser,mobile,page,state,snap,wait,close,item,tick,modal} from '../../../../../scripts/browser/kit.mjs';

export const models=async()=>{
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

export const parts={testing:[testRows]};
