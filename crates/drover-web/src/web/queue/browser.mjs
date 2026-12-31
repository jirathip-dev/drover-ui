import assert from 'node:assert/strict';
import {bundles,current} from '../../../../../scripts/mock-board.mjs';
import {page,state,snap,wait,close,item,tick,motion,main,modal} from '../../../../../scripts/browser/kit.mjs';

export const phases=async()=>{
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
export const sharing=async()=>{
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
