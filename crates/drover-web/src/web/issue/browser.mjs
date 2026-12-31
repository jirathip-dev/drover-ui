import assert from 'node:assert/strict';
import {largePatch} from '../../../../../scripts/mock-board.mjs';
import {page,state,click,snap,wait,modal} from '../../../../../scripts/browser/kit.mjs';

export const largeDiff=async()=>{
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
