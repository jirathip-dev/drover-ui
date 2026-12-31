import assert from 'node:assert/strict';
import {mock,domain,listed} from '../../../../../scripts/mock-board.mjs';
import {mode,width,browser,mobile,wait,pet} from '../../../../../scripts/browser/kit.mjs';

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

export const parts={pets:[petRows,markRows],marks:[markRows]};
