import assert from 'node:assert/strict';
import {mock,domain,listed,petZip,zip} from '../../../../../scripts/mock-board.mjs';
import {mode,width,browser,mobile,wait,pet} from '../../../../../scripts/browser/kit.mjs';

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

export const parts={pets:[petsView]};
