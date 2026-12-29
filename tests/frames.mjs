// Differential helper: raw side-by-side 512x192 RGBA frames from stdin.
import {readFileSync} from 'node:fs';
import init,{Engine} from '../pkg/dq9_at.js';
await init({module_or_path:readFileSync(new URL('../pkg/dq9_at_bg.wasm',import.meta.url))});
const engine=new Engine(readFileSync(process.argv[2]));
engine.query(JSON.stringify({op:'vision',right_edge:[242,250]}));
const frames=readFileSync(0);
const size=512*192*4;
const times=process.argv.slice(3).map(Number);
if(frames.length!==size*times.length) throw Error('wrong byte count');
for(const [i,t] of times.entries()) console.log(engine.frame(t,frames.subarray(i*size,(i+1)*size)));
engine.free();
