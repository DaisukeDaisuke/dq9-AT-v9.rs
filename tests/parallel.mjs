// Run the browser worker scripts on real Node threads with a synthetic camera.
// Hold each synchronous AT search until the *other* workers have recognized
// later images. A serial pipeline deadlocks instead of passing by being fast.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {Worker} from 'node:worker_threads';
const source=name=>readFileSync(new URL(`../public/web/${name}.js`,import.meta.url),'utf8');
const gates=new Int32Array(new SharedArrayBuffer(8));
const engine=`
const init=async()=>{};
class Engine {
  query(text){
    const {op,pts,gap,frames,contact_f,next_f}=JSON.parse(text);
    if(op==='hall_floor'){
      const f=Math.round(pts*30);
      const event=({63:{kind:'battle',contact:2},120:{kind:'return'},135:{kind:'sighting'},150:{kind:'sighting'},
        303:{kind:'battle',contact:10},360:{kind:'return'},375:{kind:'sighting'}})[f];
      return JSON.stringify(event?{lower:2,events:[event]}:null);
    }
    if(op==='hall_resume'){
      if(!this.solved || gap!==256)throw Error('wrong solver ordering or gap');
      const f=frames.at(-1).f;
      const [contact,first,stop]=({135:[60,120],150:[60,138],297:[60,153,300],375:[300,360]})[f];
      if(contact!==contact_f || first!==frames[0].f || stop!==next_f || frames.some((row,i)=>row.f!==first+3*i))throw Error('lost or replayed return sample');
      return JSON.stringify({status:'SUPPORTED',f,through:f/30,count:1,current:[f]});
    }
    const gate=['passage_solve','hall_solve'].indexOf(op);
    if(gate<0)return '{}';
    if(Atomics.wait(workerData,gate,0,10000)==='timed-out')throw Error('recognition blocked by '+op);
    if(gate)this.solved=true;
    return JSON.stringify(gate?{status:'SUPPORTED'}:{continue_hall:true});
  }
  passage_frame(t){
    const f=Math.round(t*30);
    if(f%3)return 'null';
    return JSON.stringify({f,pts:t,map:f?'D04M02':'F06',spots:[],ready:f===0||f===60,
      between:f===6?[[{bound:[1]}],[]]:[]});
  }
  watch_title(t){
    const key=t>=65?'F06':t===2||t===10?'battle':t>=2&&t<4||t>=10&&t<12?null:'D04M02';
    return JSON.stringify(key?{keys:[key],title:key}:null);
  }
  watch(text){return JSON.stringify({map:JSON.parse(text)?.title,spots:[{bound:[1]}]});}
}`;
const script=name=>source(name).replace("import init,{Engine} from '../pkg/dq9_at.js';",engine);
const host=`
import {parentPort,workerData,Worker as Thread} from 'node:worker_threads';
globalThis.self=globalThis;
globalThis.postMessage=(message,transfer)=>parentPort.postMessage(message,transfer);
parentPort.on('message',data=>{
  if(data.rom?.mock)Object.defineProperty(data.rom,'arrayBuffer',{value:async()=>new ArrayBuffer(0)});
  self.onmessage({data});
});
`;
const url=body=>'data:text/javascript;base64,'+Buffer.from(body).toString('base64');
const compute=url(host+script('compute'));
const main=host+`
Object.defineProperty(globalThis,'navigator',{value:{hardwareConcurrency:8}});
class Worker extends Thread {
  constructor(){super(new URL('${compute}'),{workerData});this.on('message',data=>this.onmessage({data}));}
}
class OffscreenCanvas {getContext(){return {};}}
`+script('auto').replace("import {openMP4,decode} from './mp4.js';",'')
  .replace("import {gpuScaler} from './scale.js';",'')
  .replace("new URL('./compute.js',import.meta.url)","'compute'");
const worker=new Worker(new URL(url(main)),{workerData:gates});
try{
  const frames=[],archive=[];
  const report=await new Promise((resolve,reject)=>{
    worker.on('error',reject);
    worker.on('message',({error,row,pixels,initialized,done,report,archive:old})=>{
      if(error)return reject(Error(error));
      if(initialized){
        for(let f=0;f<=1953;f++)worker.postMessage({pts:f/30,pixels:new Uint8ClampedArray([f%256])});
      }
      if(row){
        if(pixels[0]!==row.f%256)return reject(Error('out-of-order pixels'));
        (old?archive:frames).push(row.f);
        if(row.f===30||row.f===1803){
          const i=+(row.f===1803);Atomics.store(gates,i,1);Atomics.notify(gates,i);
        }
      }
      if(done)resolve(report);
    });
    worker.postMessage({rom:{size:256*1024**2,mock:true},gap:256});
  });
  assert.equal(report.hall.status,'SUPPORTED');
  assert.deepEqual(archive,[4]);
  assert.equal(report.observation.rooms.length,3);
  assert(report.observation.rooms[2].last>64);
  assert.deepEqual(report.returns.map(r=>r.cuts.map(c=>c.f)),[[135,150,297],[375]]);
  assert.deepEqual(report.returns.map(r=>r.current),[[297],[375]]);
  assert.equal(report.observation.exit.title,'F06');
  assert(frames.every((n,i)=>!i||frames[i-1]<n));
  console.log('OK: concurrent west/hall solve, ordered frames, resume, >60 s and exit');
}finally{await worker.terminate();}
