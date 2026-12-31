import assert from 'node:assert/strict';
import {mock,domain} from '../../../../../scripts/mock-board.mjs';
import {mode,width,browser,mobile,wait,tabButton,top} from '../../../../../scripts/browser/kit.mjs';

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

export const parts={toasts:[toasts],look:[softLook]};
