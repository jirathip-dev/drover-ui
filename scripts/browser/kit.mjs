import {createRequire} from 'node:module';
import {mkdirSync,readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import {mock} from '../mock-board.mjs';
const playwright=createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE||'playwright-core');
export const mode=process.argv[2]||'chromium';
export const width=Number(process.argv[3]||390);
export const browser=await playwright[mode].launch({headless:true});
export const mobile=width<760;
export const page=await browser.newPage({viewport:{width,height:mobile?844:900},isMobile:mobile,hasTouch:mobile,colorScheme:mobile?'dark':'light',deviceScaleFactor:1});
page.setDefaultTimeout(3000);
export const state=await mock(page);
export const button=(name,root=page)=>root.getByRole('button',{name,exact:typeof name==='string'});
export const click=(name,root=page)=>button(name,root).first().click();
export const snap=async name=>{
  if(process.env.CAPTURES){
    mkdirSync(process.env.CAPTURES,{recursive:true});
    await page.screenshot({path:process.env.CAPTURES+'/'+mode+width+'-'+name+'.png'});
  }
  assert.deepEqual(state.errors,[]);
  const overflow=await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth);
  assert(overflow<=1,name+' overflow '+overflow);
};
export const main=page.locator("main"),modal=page.locator('dialog[open]:not(.lightbox)'), nav=page.locator('nav');
export const wait=async(sel)=>sel.first().waitFor({state:'visible'});
export const close=async()=>{await click('Close',modal);await modal.waitFor({state:'detached'});};
export const named=async(id)=>{await wait(modal.locator('#sheet-title'));await snap(id);};
export const tabButton=(root,name)=>root.locator('nav button').filter({hasText:name});
export const tab=async(name)=>{await tabButton(page,name).click();await wait(page.locator('header h1').getByText(name,{exact:true}));};
export const item=(text,root=main)=>root.locator('.item').filter({hasText:text}).first();
export const tick=async()=>{const done=page.waitForResponse(r=>r.url().includes('/api/v1/jobs'));await page.evaluate(()=>window.mockStream.dispatchEvent(new Event('update')));await done;await page.evaluate(()=>new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok))));};
export const outside=async()=>{
  const point=await modal.evaluate(el=>{
    const r=el.getBoundingClientRect();
    return r.top>4 ? [innerWidth/2,2] : [1,1];
  });
  await page.mouse.click(...point);
};
export const repos=()=>click(/^Select repository/);
export const options=()=>click('View options');
export const backlog=async()=>{await options();await click('Backlog',modal);};
export const fold=async text=>modal.locator('summary').filter({hasText:text}).first().click();
export const top=async title=>wait(modal.locator('#sheet-title').getByText(title,{exact:true}));
export const jobs=()=>click('Jobs',main);
export const motion=async target=>target.evaluate(el=>{
  const style=getComputedStyle(el);
  return [style.animationName,Math.round(parseFloat(style.animationDuration)*1000)];
});
export const stateIcon=(row,label)=>row.getByRole('img',{name:label,exact:true});
export const pet=name=>readFileSync('dist/pet-'+name+'.png');
