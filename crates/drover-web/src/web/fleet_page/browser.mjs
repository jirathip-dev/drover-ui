import assert from 'node:assert/strict';
import {mock,domain} from '../../../../../scripts/mock-board.mjs';
import {mode,width,browser,mobile,wait,pet} from '../../../../../scripts/browser/kit.mjs';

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

export const parts={fleet:[fleetView]};
