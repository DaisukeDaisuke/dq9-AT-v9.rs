// Feed freshly decoded 10 Hz, 512x192 RGBA pictures on stdin. Compare two
// independently built Wasm packages on the same CPU thread (Node 24.6+).
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const [rom,baseline,current='public/pkg']=process.argv.slice(2);
const bytes=readFileSync(rom),pictures=readFileSync(0),size=512*192*4;
assert(pictures.length && pictures.length%size===0,'expected whole RGBA frames');
const runs=[];
for(const path of [baseline,current]){
  const {default:init,Engine}=await import(pathToFileURL(resolve(path,'dq9_at.js')));
  const {memory}=await init({module_or_path:readFileSync(resolve(path,'dq9_at_bg.wasm'))});
  const engine=new Engine(bytes);
  engine.query('{"op":"survey"}');engine.query('{"op":"prepare_hall"}');
  runs.push({engine,memory,micros:0});
}
let hall=0;
for(let i=0;i<pictures.length/size;i++){
  const frame=pictures.subarray(i*size,(i+1)*size);
  const results=[];
  for(const j of i%2?[1,0]:[0,1]){
    const run=runs[j],title=run.engine.watch_title(i/10,frame);
    const start=process.threadCpuUsage();
    const row=run.engine.watch(title,frame);
    const {user,system}=process.threadCpuUsage(start);
    run.micros+=user+system;
    results[j]={title,row};
  }
  assert.deepEqual(results[1],results[0],`recognition changed at frame ${i}`);
  if(JSON.parse(results[0].row).map==='D04M02')hall++;
}
assert(hall,'no hall templates exercised');
console.log('identical recognition results:',pictures.length/size,'hall:',hall);
for(const {engine,memory,micros} of runs){
  console.log('watch CPU ms:',micros/1000,'Wasm linear memory MiB:',memory.buffer.byteLength/2**20);
  engine.free();
}
