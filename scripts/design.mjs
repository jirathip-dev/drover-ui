// Same contract for both applications. Rendering remains native on each surface.
import { readFileSync, writeFileSync } from "node:fs";
import { strict as assert } from "node:assert";
export const design = JSON.parse(readFileSync("design/ui.json", "utf8"));
export const modes = ["light","dark"];

function tokens(mode) {
  const colors = Object.entries(design[mode]).map(([name,value]) => "  --"+name+": #"+value+";").join("\n");
  return "{\n  color-scheme: "+mode+";\n"+colors+"\n}";
}
const sizes = [
  ...Object.entries(design.space).map(([name,value]) => "--"+name+"-gap:"+value+"px"),
  "--bar-cycle:"+design.activity.cycleMs+"ms",
].join(";");
export const css = [
  "/* Generated from design/ui.json by scripts/design.mjs */",
  ":root{"+sizes+"}",
  ":root "+tokens("light"),
  "@media(prefers-color-scheme:dark){:root:not([data-theme$=light]) "+tokens("dark")+"}",
  ":root[data-theme$=dark] "+tokens("dark"),
  "/* End tokens */\n",
].join("\n");
export function syncStyles(path) {
  const before = readFileSync(path,"utf8");
  const body = before.replace(/^\/\* Generated from design\/ui\.json[\s\S]*?\/\* End tokens \*\/\n/,"");
  if (process.argv.includes("--write")) writeFileSync(path,css+body);
  else assert.equal(before.slice(0,css.length),css,"Regenerate the token block with node scripts/design.mjs --write");
}
syncStyles("dist/board.css");

const rust = {bg:'background',card:'surface',edge:'edge',line:'line',fg:'text',mute:'muted',accent:'text',link:'reference',ok:'success',warn:'warning',bad:'error',purple:'role',cyan:'model'};
const swift = {bg:'background',card:'surface',edge:'edge',line:'line',fg:'text',mute:'muted',lead:'text',link:'reference',g:'success',a:'warning',r:'error',p:'role',c:'model'};
function native(path, pattern, roles) {
  const before=readFileSync(path,'utf8');
  const matched=new Set();
  const after=before.replace(pattern,(match,section)=>{
    const mode=section.toLowerCase().includes('dark')?'dark':'light';
    matched.add(mode);
    for(const [key,token] of Object.entries(roles)){
      const expr=new RegExp('(?:^|\\b)'+key+': (?:RgbaColor::rgb\\()?0x[0-9a-f]{6}');
      assert(expr.test(match), path+' missing '+mode+' '+key);
      match=match.replace(expr,prefix=>prefix.slice(0,-6)+design[mode][token]);
    }
    return match;
  });
  assert.equal(matched.size,2,path+' must have Light and Dark palettes');
  if(process.argv.includes('--write'))writeFileSync(path,after);
  else assert(before===after,path+' drifted from design/ui.json. Regenerate with node scripts/design.mjs --write');
}
native('crates/drover-desktop-assets/src/theme.rs',/const (PAL_CLEAN_\w+): Palette = Palette \{[^}]+\}/g,rust);
native('apple/Sources/DroverUI/Theme/Palette.swift',/case \.(clean\w+):\s*\.make\([^)]+\)/g,swift);
