import init,{Engine} from '../pkg/dq9_at.js';
import {openMP4,decode} from './mp4.js';

// A dedicated worker per run. Terminating it also cancels a synchronous DAG
// search, releases the movie/ROM and prevents stale results on the next run.
let engine, source, live, seed, canvas, ctx, grid, visits=0, log=[], total=0, skipped=0;
const query=v=>JSON.parse(engine.query(JSON.stringify(v)));
const status=message=>postMessage({message});
function record(value){
  const line=JSON.stringify(value)+'\n';
  if(total+line.length<=32*1024*1024){log.push(line);total+=line.length;}else skipped++;
}
function publish(report,done=false,interim=false){
  // The download always contains the result, even when frame logging fills up.
  const line=JSON.stringify({type:'passage',...report})+'\n';
  const blob=new Blob([...log,line,JSON.stringify({type:'log',omitted:skipped})+'\n'],{type:'application/x-ndjson'});
  postMessage({report,done,blob});
  if(!interim)log.push(line);
}
function normalize(frame,band=false){
  // Side-by-side screens at the top of a capture, or an already cropped pair.
  // Keep the title band on precisely the same pixel grid as the full pass.
  const w=frame.displayWidth,h=Math.round(w*3/8);
  if(w<512 || h>frame.displayHeight)throw Error('左右に上・下画面が並ぶ、幅512px以上の映像を指定してください');
  ctx.drawImage(frame,0,0,w,h,0,0,512,192);
  return ctx.getImageData(0,0,band?256:512,band?18:192).data;
}
function start(start,anchor,shrine_visit='auto'){
  query({op:'passage_start',start,anchor,shrine_visit});
  grid={start,last:-1,active:false,gaps:0,frames:0,between:[],discontinuities:[]};
}
function west(){
  status('西ベクセリアの AT 候補を照合中…');
  const report=query({op:'passage_solve',continue_hall:true});
  report.source=live?'live':'movie';report.gaps=grid.gaps;
  report.discontinuities=grid.discontinuities.slice();
  report.passage=visits+1;
  return report;
}
function finish(){
  const report=grid.west??west();
  if(report.continue_hall){
    status('広間の敵と AT 候補を照合中…');
    const hall=query({op:'hall_solve'});
    (report.axis_retry??report).hall=hall;
    report.hallGaps=grid.gaps-report.gaps;
  }
  visits++;
  return report;
}
// At most one real picture per 30 Hz bin. Never manufacture missing images.
function measure(frame,pts){
  if(!grid)start(pts);
  // At 60 Hz the v6 fps=30 filter selects samples 0,2,4,... .
  const bin=()=>Math.floor((pts-grid.start)*30+0.49998);
  const i=bin();
  const previous=grid.previous;grid.previous=pts;
  if(!grid.west && pts>=grid.stop)return true;
  if(i<=grid.last)return false;
  if(i>grid.last+1){
    if(live && !grid.active)start(pts);
    else {
      if(grid.discontinuities.length<32)grid.discontinuities.push({previous,pts,missing:i-grid.last-1});
      grid.gaps+=i-grid.last-1;
    }
  }
  grid.last=bin();
  const pixels=live?frame:normalize(frame);
  const row=JSON.parse(engine.passage_frame(pts,new Uint8Array(pixels.buffer)));
  grid.frames++;
  if(!row){
    if(grid.west)grid.between.push({pixels,pts});
    return false;
  }
  // Release intervening pictures only when the room is confirmed through
  // the next sample. A 30 Hz label can land on either one of these frames.
  for(const [i,spots] of (row.between??[]).entries()){
    if(!spots.length)continue;
    const {pixels,pts}=grid.between[i];
    const detail={pts,f:row.f-2+i,map:'D04M02',spots,stage:'hall'};
    record(detail);postMessage({row:detail,pixels,seed,gaps:grid.gaps,passage:visits+1},[pixels.buffer]);
  }
  grid.between=[];
  if(row.map==='F05'||row.map==='F06')grid.active=true;
  if(grid.active || row.map || row.f%30===0)record(row);
  if(row.f%6===0 || row.ready || row.spots.length || row.map?.startsWith('D04')){
    postMessage({row,pixels,seed,gaps:grid.gaps,passage:visits+1},[pixels.buffer]);
  }
  if(row.ready && !grid.west){
    grid.west=west();
    if(grid.west.continue_hall){
      publish(grid.west,false,true);
      status('ふういんのほこらへの移動を確認中…');
      return false;
    }
  }
  return row.ready;
}
async function movie(file){
  source=await openMP4(file);
  const {duration}=source;
  let clips=[{window:[0,duration]}];
  if(duration>120){
    status('録画の地名を索引化中…');
    let last=-Infinity;
    await decode(file,source,{index:true},(frame,pts)=>{
      if(pts>last){engine.scan(pts,new Uint8Array(normalize(frame,true).buffer));last=pts;}
    },(i,n)=>{if(i===n || i%20===0)status(`地名を検索中 ${i} / ${n}`);});
    const scan=query({op:'scan_result'});record({type:'index',...scan});
    clips=scan.passages;
    if(!clips.length){publish({status:'UNRESOLVED',reason:'no_passage_window',scan,seed},true);return;}
  }
  for(const [j,clip] of clips.entries()){
    const [a,b,anchor]=clip.window;
    start(a,anchor,clip.shrine_visit);
    status(`通過区間 ${j+1} / ${clips.length} を解析中`);
    grid.stop=b;
    await decode(file,source,{start:a},measure);
    if(!grid.frames)throw Error('動画フレームを復号できませんでした');
    publish(finish(),j===clips.length-1);
  }
}
async function run({rom,file,initial}){
  status('ROM と地図・敵の色を読み込み中…');
  await init();
  if(!rom || rom.size!==256*1024*1024)throw Error('JPN ROM（256 MiB）を選択してください');
  engine=new Engine(new Uint8Array(await rom.arrayBuffer()));
  const info=query({op:'survey',video:file?.name??'',seed:initial||null});
  seed=info.seed;live=!file;
  canvas=new OffscreenCanvas(512,192);
  ctx=canvas.getContext('2d',{willReadFrequently:true,alpha:false});
  ctx.imageSmoothingQuality='high';
  postMessage({initialized:true,seed});
  if(file)await movie(file);
}
self.onmessage=async({data})=>{
  try{
    if(data.pixels){
      if(measure(data.pixels,data.pts)){
        publish(finish(),true);
        self.close();return;
      }
      postMessage({ack:true});
    }else if(data.end){
      if(grid?.frames)publish(finish(),true);
      else postMessage({done:true});
    }else await run(data);
  }catch(e){postMessage({error:String(e)});}
};
