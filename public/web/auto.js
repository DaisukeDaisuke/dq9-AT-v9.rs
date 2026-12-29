import init,{Engine} from '../pkg/dq9_at.js';
import {openMP4,decode} from './mp4.js';
import {gpuScaler} from './scale.js';

// This worker owns decoding, timestamps and publication, never a DAG solve.
// Each child runs its own Rust/Wasm instance; terminating the run also tears
// down its children. The ordered solver mailbox preserves the original graph.
let engine,live,seed,gap,ctx,gpu,grid,solver,visits=0,log=[],total=0,skipped=0;
const readers=[];
const query=v=>JSON.parse(engine.query(JSON.stringify(v)));
const status=message=>postMessage({message});
const fail=e=>postMessage({error:String(e)});
function child(){
  const worker=new Worker(new URL('./compute.js',import.meta.url),{type:'module'});
  const mailbox=[];
  worker.onerror=e=>fail(e.message||'Worker failed');
  worker.onmessage=({data})=>{
    const {resolve,reject}=mailbox.shift();
    if(data.error)reject(Error(data.error));else resolve(data);
  };
  return (op,args={},transfer=[])=>new Promise((resolve,reject)=>{
    mailbox.push({resolve,reject});worker.postMessage({op,...args},transfer);
  });
}
function record(value){
  const line=JSON.stringify(value)+'\n';
  if(total+line.length<=32*1024*1024){log.push(line);total+=line.length;}else skipped++;
}
function publish(report,done=false,interim=false){
  const line=JSON.stringify({type:'passage',...report})+'\n';
  const blob=new Blob([...log,line,JSON.stringify({type:'log',omitted:skipped})+'\n'],{type:'application/x-ndjson'});
  postMessage({report,done,blob});
  if(!interim)log.push(line);
}
function prepareMovie(band=false){
  if(!gpu)return;
  let last=-Infinity;
  return (frame,pts)=>{
    const bin=band?pts:Math.floor((pts-grid.start)*30+0.49998);
    if(!gpu || bin<=last)return null;
    last=bin;
    if(!band && grid.west && (grid.closed || grid.replay) && bin%3!==0)return null;
    return gpu(frame,band).catch(()=>null);
  };
}
async function normalize(frame,band=false,prepared){
  const w=frame.displayWidth,h=Math.round(w*3/8);
  if(w<512 || h>frame.displayHeight)throw Error('左右に上・下画面が並ぶ、幅512px以上の映像を指定してください');
  if(gpu){
    const pixels=await (prepared??gpu(frame,band).catch(()=>null));
    if(pixels)return pixels;
    gpu=null;postMessage({scaler:'Canvas（WebGPU から切替）'});
  }
  // Crop before YUV conversion, not merely before getImageData. Leave
  // a filter margin around the title and preserve the exact scale on
  // both axes. Non-square pixels, rotation and odd crops use the full draw.
  const width=w*5/8,height=h/6,rect=frame.visibleRect;
  let strip;
  if(band && width%2===0 && height%2===0 && rect?.width===w && rect.height===frame.displayHeight && !frame.rotation && !frame.flip){
    try{strip=new VideoFrame(frame,{visibleRect:{x:rect.x,y:rect.y,width,height},displayWidth:width,displayHeight:height});}
    catch{/* Some decoder surfaces do not support a cropped view. */}
  }
  if(strip){
    try{ctx.drawImage(strip,0,0,width,height,0,0,320,32);}finally{strip.close();}
  }else ctx.drawImage(frame,0,0,w,h,0,0,512,192);
  return ctx.getImageData(0,0,band?256:512,band?18:192).data;
}
async function start(start,anchor,shrine_visit='auto'){
  await solver('query',{request:{op:'passage_start',start,anchor,shrine_visit}});
  query({op:'passage_start',start});
  grid={start,last:-1,active:false,gaps:0,frames:0,discontinuities:[],outstanding:[],runs:[],pending:0,returns:[]};
  // Frames can arrive well before the west/first hall solver catches up.
  // Only the AT mailbox waits. Recognition never waits for this promise.
  grid.after=new Promise(resolve=>{grid.beginReturns=resolve;});
}
function display(row,pixels,archive=false){
  if(grid.active || row.map || row.f%30===0)record(row);
  if(row.f%6===0 || row.ready || row.spots.length || row.map?.startsWith('D04')){
    postMessage({row,pixels,seed,gaps:grid.gaps,passage:visits+1,archive},[pixels.buffer]);
  }
}
function beginWest(){
  const gaps=grid.gaps,discontinuities=grid.discontinuities.slice();
  grid.west=solver('west').then(({result:r})=>{
    Object.assign(r,{source:live?'live':'movie',gaps,discontinuities,passage:visits+1,returns:grid.returns});
    if(!r.continue_hall)grid.closed=true;
    publish(r,false,true);
    return r;
  });
  grid.west.catch(fail);
}
function closeTail(){
  if(grid.hall)return;
  grid.closed=true;
  grid.hall=grid.west.then(async r=>{
    if(!r.continue_hall)return;
    const branch=r.axis_retry??r;
    branch.hall=grid.overflow?{status:'UNRESOLVED',reason:'capture_queue'}:
      (await solver('query',{request:{op:'hall_solve'}})).result;
    publish(r,false,true);
  });
  grid.hall.then(grid.beginReturns,fail);
}
// Bound the solver mailbox independently of the preview. For recorded input
// the original file is seekable, so a backlog needs only a timestamp.
function feedTail(pixels,pts,f){
  grid.pending++;
  const keep=f%3!==0;
  grid.lastTail=solver('tail',{pixels,pts,keep},keep?[pixels.buffer]:[]).then(({result:row,pixels:image})=>{
    grid.pending--;
    if(!row){
      if(!grid.closed && keep)grid.between.push({pixels:image,pts});
      return;
    }
    for(const [i,spots] of (row.between??[]).entries()){
      if(!spots.length)continue;
      const prior=grid.between[i];
      display({pts:prior.pts,f:row.f-2+i,map:'D04M02',spots,stage:'hall'},prior.pixels,true);
    }
    grid.between=[];
    if(row.progress){
      // The west response precedes every tail response in this mailbox.
      // Send snapshots without rebuilding the complete video log on each cut.
      grid.west.then(r=>{
        (r.axis_retry??r).hall=row.progress;
        postMessage({interim:r});
      }).catch(fail);
    }
    if(row.ready)closeTail();
  });
  grid.lastTail.catch(fail);
}
// Score each prefix independently when a new species is confirmed. At
// the next HUD include the remaining field interval before handing off.
function scoreReturn(next_f,seen){
  const segment=grid.segment, {index,contact,contact_f,returned}=segment;
  const frames=segment.frames;segment.frames=[];
  grid.after=grid.after.then(async()=>{
    const r=await grid.west;
    const previous=grid.returns[index],{cuts}=previous;
    const lastSupported=previous.status==='SUPPORTED'?previous:previous.lastSupported;
    const base={gap,contact,returned,cuts};
    grid.returns[index]={...base,status:'RUNNING',lastSupported};
    postMessage({interim:r});
    const request={op:'hall_resume',gap,contact_f,frames,next_f};
    const result=r.continue_hall && !grid.overflow ? (await solver('query',{request})).result :
      {status:'UNRESOLVED',reason:seed==null?'missing_seed':grid.overflow?'capture_queue':'missing_battle_support'};
    if(result.count!=null && cuts.at(-1)?.f!==result.f){
      const {f,through,count,labels}=result;
      cuts.push({f,through,count,labels,seen,return_count:result.return_count,delta_count:result.delta_count});
    }
    if(result.status!=='SUPPORTED' && lastSupported){
      // Never relabel the last successful prefix as a present estimate.
      base.lastSupported={through:lastSupported.through,current:lastSupported.current,count:lastSupported.count};
    }
    grid.returns[index]={...base,...result};
    postMessage({interim:r});
  });
  grid.after.catch(fail);
}
function returnFrame(row,event){
  if(event?.kind==='battle'){
    const contact=event.contact,contact_f=Math.floor((contact-grid.start)*30+0.49998);
    if(grid.segment)scoreReturn(contact_f);
    grid.segment=null;
    grid.battle={contact,contact_f};
    return;
  }
  if(event?.kind==='return' && grid.battle){
    const {contact,contact_f}=grid.battle,returned=row.pts;
    grid.segment={index:grid.returns.length,contact,contact_f,returned,frames:[]};
    grid.returns.push({contact,returned,gap,status:'WAITING',cuts:[]});
    grid.battle=null;
    grid.west.then(r=>postMessage({interim:r})).catch(fail);
  }
  const segment=grid.segment;
  if(!segment || row.map==='battle')return;
  const {f,map,pin,spots}=row,check=event?.kind==='sighting';
  segment.frames.push({f,map,pin,spots,check});
  if(check)scoreReturn(undefined,event.required?.at(-1));
}
async function flushOne(){
  const {job,pts,f,title}=grid.outstanding.shift();
  const {result,pixels}=await job;
  const row={...result,title,pts,f,stage:'shrine'};
  // Only the ordered 10 Hz stream. Never replay the solver's archived frames.
  const update=query({op:'hall_floor',pts,map:row.map,spots:row.spots});
  if(update?.events)grid.floor=update;
  returnFrame(row,update?.events?.at(-1));
  if(grid.floor)row.birthLower=grid.floor.lower;
  if(row.map==='D04M02'){
    if(!grid.room){grid.room={first:pts,last:pts,samples:0,detections:0};grid.runs.push(grid.room);}
    grid.room.last=pts;grid.room.samples++;grid.room.detections+=row.spots.length;
  }else grid.room=null;
  display(row,pixels);
}
// Resume from the first unqueued picture as soon as the solver catches up,
// not at the exit. Never pass the preview or read into the next visit.
async function catchUp(pts,f){
  await grid.lastTail;
  if(grid.closed)return;
  let last=f-1;
  await decode(grid.file,grid.source,{start:pts},async(frame,time)=>{
    const bin=Math.floor((time-grid.start)*30+0.49998);
    if(bin<=last)return false;
    while(bin>grid.last && !grid.finished)await new Promise(resolve=>{grid.resume=resolve;});
    if(bin>grid.last || grid.closed)return true;
    last=bin;
    feedTail(await normalize(frame),time,bin);
    await grid.lastTail;
    return grid.closed;
  });
}
async function watch(pixels,pts,f){
  grid.resume?.();grid.resume=null;
  if(!grid.closed && !grid.replay){
    if(grid.pending<512)feedTail(pixels,pts,f);
    else if(live){grid.overflow=true;closeTail();}
    else {grid.replay=catchUp(pts,f);grid.replay.catch(fail);}
  }
  if(f%3!==0)return false;
  const title=engine.watch_title(pts,new Uint8Array(pixels.buffer));
  const name=JSON.parse(title),keys=name?.keys??[];
  const inside=keys.some(key=>key.startsWith('D04'));
  if(inside)grid.entered=true;
  // A blank, battle or menu isn't an exit. Require a named destination,
  // allowing F06 while we are still approaching the shrine.
  const outside=keys.length && !inside && (grid.entered || !keys.includes('F06'));
  if(outside && grid.destination===name.title){grid.exit={title:name.title,pts};return true;}
  grid.destination=outside?name.title:null;
  const read=readers[grid.next++%readers.length];
  const job=read('watch',{pixels,title},[pixels.buffer]);
  job.catch(fail);
  grid.outstanding.push({job,pts,f,title:name?.title});
  if(grid.outstanding.length>=readers.length)await flushOne();
  return false;
}
async function finish(){
  grid.finished=true;grid.resume?.();
  while(grid.outstanding.length)await flushOne();
  if(!grid.west)beginWest();
  await grid.replay;
  await grid.lastTail;
  closeTail();
  await grid.hall;
  await grid.after;
  for(const item of grid.returns)if(item.status==='WAITING'){
    item.status='UNRESOLVED';item.reason=seed==null?'missing_seed':'no_repeated_hall_match';
  }
  const r=await grid.west;
  r.hallGaps=grid.gaps-r.gaps;
  r.observation={rooms:grid.runs,exit:grid.exit??null,floor:grid.floor};
  visits++;
  return r;
}
// At most one real picture per 30 Hz bin. Never manufacture missing images.
async function measure(frame,pts,prepared){
  if(!grid)await start(pts);
  const bin=()=>Math.floor((pts-grid.start)*30+0.49998);
  const i=bin(),previous=grid.previous;
  if(!grid.westMap && pts>=grid.stop)return true;
  if(i<=grid.last)return false;
  if(i>grid.last+1){
    if(live && !grid.active)await start(pts);
    else {
      if(grid.discontinuities.length<32)grid.discontinuities.push({previous,pts,missing:i-grid.last-1});
      grid.gaps+=i-grid.last-1;
    }
  }
  grid.previous=pts;grid.last=bin();grid.frames++;
  // Once only the 10 Hz observer needs pixels, still count all 30 Hz
  // bins and wake catchUp, but don't render the two unused pictures.
  if(!live && grid.west && (grid.closed || grid.replay) && grid.last%3!==0){
    grid.resume?.();grid.resume=null;
    return false;
  }
  const pixels=live?frame:await normalize(frame,false,prepared);
  if(grid.west)return watch(pixels,pts,grid.last);
  const {result:row,pixels:image}=await solver('frame',{pts,pixels},[pixels.buffer]);
  if(!row)return false;
  if(row.map==='F05'||row.map==='F06')grid.active=true;
  if(row.map==='F06')grid.westMap=true;
  display(row,image);
  if(!row.ready)return false;
  if(!grid.westMap)return true;
  grid.next=0;grid.between=[];
  beginWest();
  return false;
}
async function movie(file){
  const source=await openMP4(file);
  const {duration}=source;
  let clips=[{window:[0,duration]}];
  if(duration>120){
    status('録画の地名を索引化中…');
    let last=-Infinity;
    await decode(file,source,{index:true,prepare:prepareMovie(true)},async(frame,pts,prepared)=>{
      if(pts>last){engine.scan(pts,new Uint8Array((await normalize(frame,true,prepared)).buffer));last=pts;}
    },(i,n)=>{if(i===n || i%20===0)status(`地名を検索中 ${i} / ${n}`);});
    const scan=query({op:'scan_result'});record({type:'index',...scan});
    clips=scan.passages;
    if(!clips.length){publish({status:'UNRESOLVED',reason:'no_passage_window',scan,seed},true);return;}
  }
  for(const [j,clip] of clips.entries()){
    const [a,b,anchor]=clip.window;
    await start(a,anchor,clip.shrine_visit);
    status(`通過区間 ${j+1} / ${clips.length} を解析中`);
    grid.stop=b;grid.file=file;grid.source=source;
    await decode(file,source,{start:a,stop:clips[j+1]?.window[0],prepare:prepareMovie()},measure);
    if(!grid.frames)throw Error('動画フレームを復号できませんでした');
    publish(await finish(),j===clips.length-1);
  }
}
async function run({rom,file,initial,gap:limit=64,webgpu=false}){
  gap=limit;
  status('ROM と地図・敵の色を読み込み中…');
  await init();
  if(!rom || rom.size!==256*1024*1024)throw Error('JPN ROM（256 MiB）を選択してください');
  const bytes=new Uint8Array(await rom.arrayBuffer());
  engine=new Engine(bytes);
  const survey={op:'survey',video:file?.name??'',seed:initial||null};
  seed=query(survey).seed;live=!file;
  // Under COOP/COEP, share a single read-only ROM input across workers.
  // File/offline mode can use structured-cloned Blob handles instead.
  let input=rom;
  if(self.crossOriginIsolated){input=new SharedArrayBuffer(bytes.length);new Uint8Array(input).set(bytes);}
  solver=child();
  await solver('init',{rom:input,survey});
  const count=Math.max(1,Math.min(3,(navigator.hardwareConcurrency||4)-2));
  for(let i=0;i<count;i++)readers.push(child());
  await Promise.all(readers.map(read=>read('init',{rom:input,survey,matcher:true})));
  ctx=new OffscreenCanvas(512,192).getContext('2d',{willReadFrequently:true,alpha:false});
  ctx.imageSmoothingQuality='high';
  postMessage({initialized:true,seed});
  if(file){
    if(webgpu)gpu=await gpuScaler().catch(()=>null);
    postMessage({scaler:gpu?'WebGPU':webgpu?'Canvas（WebGPU 利用不可）':'Canvas'});
    await movie(file);
  }
}
let queue=Promise.resolve(),done=false;
self.onmessage=({data})=>{
  queue=queue.then(async()=>{
    if(done)return;
    if(data.pixels){
      if(await measure(data.pixels,data.pts)){
        done=true;publish(await finish(),true);return;
      }
      postMessage({ack:true});
    }else if(data.end){
      done=true;
      if(grid?.frames)publish(await finish(),true);
      else postMessage({done:true});
    }else await run(data);
  }).catch(e=>{done=true;fail(e);});
};
