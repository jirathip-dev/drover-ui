// Synthetic board shared with the native renderer smoke tests. Never connects to a forge.
import {readFileSync as read} from 'node:fs';
import {crc32,deflateRawSync} from 'node:zlib';
export const board = JSON.parse(read('design/board.json','utf8'));
export const bundles = JSON.parse(read('design/bundles.json','utf8'));
export const eventKinds = JSON.parse(read('design/event-kinds.json','utf8'));
export const output = read('design/output.txt','utf8');
export const patch='diff --git a/main.rs b/main.rs\n--- a/main.rs\n+++ b/main.rs\n@@ -3 +3 @@\n-let hidden = true;\n+let visible = false;\n';
export const largePatch=Array.from({length:100},(_,n)=>`diff --git a/${n}.rs b/${n}.rs\n--- a/${n}.rs\n+++ b/${n}.rs\n@@ -1 +1,95 @@\n--- old\n`
  +`+let long = "${'x'.repeat(300)}";\n`+'+++ new\n'.repeat(94)).join('');
export const domain = 'https://drover.invalid';
const newer={'/needs-you':'needs','/pets':'pets'}, mime={html:'text/html',js:'text/javascript',css:'text/css',wasm:'application/octet-stream',png:'image/png',svg:'image/svg+xml',txt:'text/plain',webmanifest:'application/manifest+json'};
const earlier={seq:1024,kind:'older-event',repo:'atlas',data:{title:'Loaded earlier activity'}};
function olderEvents(state,params) {
  const first=state.board.events[0], before=Number(params.get('before_seq')), kinds=params.get('kind')?.split(',');
  const wanted=e=>e.seq<before&&(!kinds||kinds.includes(e.kind))&&(!params.has('repo')||e.repo===params.get('repo'));
  const rows=[], limit=Math.min(Number(params.get('limit')||50),500);
  for (let seq=Math.min(state.log?.total??0,before-1);seq>0&&rows.length<limit;seq--) {
    const row={...first,seq,ts:first.ts-(state.log.total-seq)*10,...state.log.event(seq)};
    if (wanted(row)) rows.push(row);
  }
  return state.log?rows:[{...first,...earlier}].filter(wanted);
}
export function boardResponse(state,path,params) {
  const b=state.board;
  if (path==='/status') return {...b.status,ui_build:state.version??'status-one',now:Math.floor(Date.now()/1000)};
  if (path==='/queue') return {items:b.queue,recent_done:b.recent_done,done_hours:Number(params.get('done_hours')||24)};
  if (path==='/events'&&params.has('before_seq')) return olderEvents(state,params);
  if (/^\/(?:issues|stats|jobs|lanes|asks|events|setup)$/.test(path)) return b[path.slice(1)];
  if (path.endsWith('/tail')) return {name:path.split('/')[2],tail:state.tail};
  if (path.endsWith('/diff')) return {diff:state.patch??patch};
  if (path.endsWith('/issues')) return b.issues;
  if (path.endsWith('/prs')) return [14,69].map(number=>({number,title:'Build a diff preview',state:'open',head_branch:'topic',base_branch:'staging',body:'Changes **with** tests'}));
  if (path==='/push/vapid-key') return {enabled:false,key:''};
  return null;
}
function mutation(state,path,data) {
  const b=state.board;
  if (path==='/drive')return [{repo:'atlas',actions:['scheduled']}];
  if (path.endsWith('/answer')) return {...b.asks[0],status:'answered',answer:data.choice};
  if (path.endsWith('/issues'))return {number:121,...data};
  if (path.endsWith('/pause'))return {...b.status.repos[0],paused:data.paused};
  if (/^\/lanes\/[^/]+\/(stop|kill)$/.test(path))return {name:path.split('/')[2],action:path.split('/')[3],ok:true};
  if (path==='/queue'||path==='/queue/add')return {...b.queue[0],...data,stage:'queued'};
  if (path.endsWith('/park')) return {ok:true,changed:true,parked:data.parked};
  return {ok:true,removed:true};
}
export function zip(files) {
  const body=[],central=[];let at=0;
  for (const [name,data,packed=data] of files) {
    const shared=Buffer.alloc(26);
    shared.writeUInt16LE(20,0);shared.writeUInt16LE(packed===data?0:8,4);shared.writeUInt32LE(crc32(data),10);
    shared.writeUInt32LE(packed.length,14);shared.writeUInt32LE(data.length,18);shared.writeUInt16LE(name.length,22);
    const tail=Buffer.alloc(14);tail.writeUInt32LE(at,10);
    central.push(Buffer.from('PK\x01\x02\x14\x03','latin1'),shared,tail,Buffer.from(name));
    body.push(Buffer.from('PK\x03\x04','latin1'),shared,Buffer.from(name),packed);
    at+=30+name.length+packed.length;
  }
  const end=Buffer.alloc(22);end.write('PK\x05\x06',0,'latin1');
  end.writeUInt16LE(files.length,8);end.writeUInt16LE(files.length,10);
  end.writeUInt32LE(Buffer.concat(central).length,12);end.writeUInt32LE(at,16);
  return Buffer.concat([...body,...central,end]);
}
export const petZip=(id,name,picture)=>zip([['pet.json',Buffer.from(JSON.stringify({id,displayName:name}))],['sheet.png',picture,deflateRawSync(picture)]]);
export const listed=(id,name=id)=>({id,name,rows:9,sheet:'/api/v1/pets/'+id+'/sheet?v=1'});
const builtIn=['horse','sheepdog','drop','bunny'];
function changePets(state,path,method,type,body) {
  const list=state.pets,id=path.split('/').at(-1),refuse=(status,error)=>({status,json:{error}});
  if (method==='PUT') {
    const {pet}=JSON.parse(body);
    if (!list.pets.some(p=>p.id===pet)) return refuse(404,`no pet \`${pet}\``);
    list.agents[id]=pet;
    return {json:list};
  }
  if (method==='DELETE') {
    if (builtIn.includes(id)) return refuse(409,`\`${id}\` comes with Drover`);
    list.pets=list.pets.filter(p=>p.id!==id);
    for (const [agent,pet] of Object.entries(list.agents)) if (pet===id) list.agents[agent]=agent==='antigravity'?'drop':'horse';
    return {json:list};
  }
  let pet;
  if (type==='application/zip') {
    const text=body.toString('latin1'),about=text.match(/{"id":"([a-z]+)","displayName":"([^"]+)"}/);
    if (!about||body.readUInt16LE(body.length-12)!==2) return refuse(400,'the zip must hold exactly 2 files, and holds 1');
    pet=listed(about[1],about[2]);
  } else {
    const link=JSON.parse(body).url,found=link.match(/^https:\/\/codex-pets\.net\/#\/pets\/([a-z]+)$/);
    if (!found) return refuse(502,'the link did not answer with a file');
    pet=listed(found[1],found[1][0].toUpperCase()+found[1].slice(1));
  }
  if (list.pets.some(p=>p.id===pet.id)) return refuse(409,`a pet \`${pet.id}\` is already there`);
  list.pets.push(pet);
  return state.cutOff?null:{json:pet};
}
export function current(fixture) {
  const shift=Math.floor(Date.now()/1000)-fixture.status.now;
  return JSON.parse(JSON.stringify(fixture),(key,value)=>
    Number.isInteger(value)&&value>0&&/^(?:now|ts|since|\w+_at)$/.test(key)?value+shift:value);
}
export async function mock(page) {
  const state={board:current(board),tail:output,requests:[],writes:[],fail:new Set(),errors:[],dialogs:[],accept:false};
  page.on('pageerror',err=>state.errors.push(err.message+'\n'+err.stack));
  page.on('dialog',async d=>{state.dialogs.push(d.message());await (state.accept?d.accept():d.dismiss());});
  await page.addInitScript(()=>{
    window.EventSource=class extends EventTarget{
      constructor(url) {
        super();
        window.mockStream=this;window.streamUrl=url;
        setTimeout(()=>this.onopen?.(new Event('open')),5);
      }
      close(){}
    };
  });
  await page.route('**/*',async route=>{
    const r=route.request(),u=new URL(r.url());
    if(u.origin!==domain){state.errors.push('unexpected outbound request '+u.origin);return route.abort();}
    const p=u.pathname;
    if (p.includes('/images/')){
      const first=p.endsWith('one.png');
      const data=first?'M0 99 22 78 55 86 96 59 122 67 176 31 215 39 260 12':'M0 25 22 56 55 28 96 80 122 62 176 78 215 50 260 70';
      const base=first?'#95c8ef':'#8ed8b9';
      return route.fulfill({contentType:'image/svg+xml',body:`<svg xmlns="http://www.w3.org/2000/svg" width="260" height="125"><rect width="260" height="125" fill="#242d38"/><path d="${data}V125H0Z" fill="${base}" fill-opacity=".17"/><path d="${data}" fill="none" stroke="${base}" stroke-width="5"/></svg>`});
    }
    if (p.startsWith('/api/v1/')){
      const path=p.slice(7);
      state.requests.push(p+u.search);
      if (state.fail.has(path)) return route.fulfill({status:500,json:{error:'Synthetic failure'}});
      if (r.method()!=='GET'&&path.startsWith('/pets')){
        const body=r.postDataBuffer(),type=r.headers()['content-type'];
        state.writes.push({path,method:r.method(),type,body});
        await state.beforeWrite?.(path);
        const answer=changePets(state,path,r.method(),type,body);
        return answer?route.fulfill(answer):route.abort('connectionreset');
      }
      if (r.method()!=='GET'){
        const data=JSON.parse(r.postData()||'{}');
        state.writes.push({path,method:r.method(),data});
        await state.beforeWrite?.(path);
        return route.fulfill({json:mutation(state,path,data)});
      }
      if (path==='/events'&&u.searchParams.has('before_seq')) await state.holdEvents;
      if(path in newer){
        const answer=state[newer[path]];
        return route.fulfill(answer?{json:answer}:{status:404,json:{error:'Not found'}});
      }
      if(/^\/pets\/[a-z]+\/sheet$/.test(path)){
        await state.holdSheets;
        const body=state.sheets?.[path.split('/')[2]];
        return route.fulfill(body?{contentType:'image/png',body}:{status:404,json:{error:'Not found'}});
      }
      const json=boardResponse(state,path,u.searchParams);
      if(json!==null)return route.fulfill({json,headers:{'x-build':state.header??'header-one'}});
      state.errors.push('unexpected read '+path);
      return route.fulfill({status:404,json:{error:'Unknown route'}});
    }
    const name=p==='/'?'index.html':p.slice(1);
    if (!/^[a-z0-9_.-]+$/.test(name)||name.includes('..'))return route.abort();
    try{return await route.fulfill({contentType:mime[name.split('.').at(-1)],body:read('dist/'+name)});}
    catch{return route.fulfill({status:404,body:'Not found'});}
  });
  return state;
}
