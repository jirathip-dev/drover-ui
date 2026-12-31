import assert from 'node:assert/strict';
import {page,state,button,click,snap,wait,close,tab,item,tick,repos,main,modal} from '../../../../../scripts/browser/kit.mjs';

export const history=async()=>{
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
