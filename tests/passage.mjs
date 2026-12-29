// Same normalized frame input as examples/passage.rs; no npm packages.
import init,{Engine} from '../pkg/dq9_at.js';
import {readFileSync,readSync} from 'node:fs';
const wasm=await init({module_or_path:readFileSync(new URL('../pkg/dq9_at_bg.wasm',import.meta.url))});
const [rom,video,start,anchor,width]=process.argv.slice(2);
const e=new Engine(readFileSync(rom));
const query=q=>JSON.parse(e.query(JSON.stringify(q)));
query({op:'survey',video});
query({op:'passage_start',start:+start,anchor:+anchor});
const a=Buffer.alloc(512*192*4);
let done=false;
const begin=performance.now();
for(let i=0;;i++){
  let k=0;
  while(k<a.length){const n=readSync(0,a,k,a.length-k);if(!n)break;k+=n;}
  if(!k)break;
  if(k!==a.length)throw Error('short frame');
  if(done)continue;
  const row=JSON.parse(e.passage_frame(+start+i/30,a));
  if(i%150===0)console.error(i,Math.round(performance.now()-begin),row?.map);
  done=row?.ready;
}
const tick=performance.now();
const result=query({op:'passage_solve',measurements:true,save_support:true,entry_window:[0,+width-1]});
console.error('measure ms',tick-begin,'solve ms',performance.now()-tick,'Wasm bytes',wasm.memory.buffer.byteLength);
console.log(JSON.stringify(result));
e.free();
