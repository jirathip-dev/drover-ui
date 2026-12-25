// Draws every app icon PNG from assets/logo with Chromium. Pass a private directory to also write review pictures.
// Usage: PLAYWRIGHT_CORE=<installed package> node scripts/icons.mjs [review-dir]
import {createRequire} from 'node:module';
import {mkdirSync,readFileSync as read,writeFileSync as write} from 'node:fs';
import {join} from 'node:path';

const playwright=createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE||'playwright-core');
const catalog='apple/App/Drover/Assets.xcassets/';
const targets={
  light:{1024:[catalog+'AppIcon.appiconset/icon-light.png',catalog+'AppIconLight.appiconset/icon-light.png'],
    512:['dist/icon-512.png'],192:['dist/icon-192.png'],180:['dist/icon-180.png'],32:['dist/favicon-light.png']},
  dark:{1024:[catalog+'AppIcon.appiconset/icon-dark.png',catalog+'AppIconDark.appiconset/icon-dark.png'],
    32:['dist/favicon-dark.png']},
};
const source=name=>'data:image/svg+xml;base64,'+read('assets/logo/drover-'+name+'.svg').toString('base64');
const browser=await playwright.chromium.launch({headless:true});
const page=await browser.newPage({deviceScaleFactor:1});
const image=(name,size,style='')=>`<img src="${source(name)}" width="${size}" height="${size}" style="display:block;${style}">`;
const shot=async(body,width,height)=>{
  await page.setViewportSize({width,height});
  await page.setContent('<body style="margin:0">'+body);
  await page.evaluate(()=>Promise.all([...document.images].map(i=>i.decode())));
  return page.screenshot();
};
for(const [mode,sizes] of Object.entries(targets)){
  for(const [size,files] of Object.entries(sizes)){
    const png=await shot(image(mode,size),Number(size),Number(size));
    for(const file of files) write(file,png);
  }
}
const review=process.argv[2];
if(review){
  mkdirSync(review,{recursive:true});
  for(const [ground,colour] of [['light','#f6f5f4'],['dark','#161616']]){
    const row=mode=>[1024,180,60,32,16].map(size=>image(mode,size,`border-radius:${size*.225}px`)).join('');
    const bar=[36,18].map(size=>image('menubar',size,ground==='dark'?'filter:invert(1)':'')).join('');
    const rows=['light','dark'].map(row).concat(bar)
      .map(cells=>`<div style="display:flex;align-items:end;gap:32px;padding:32px">${cells}</div>`).join('');
    write(join(review,'icons-on-'+ground+'.png'),await shot(`<div style="background:${colour}">${rows}</div>`,1536,2276));
  }
}
await browser.close();
