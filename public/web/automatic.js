import {preview,report,resetReview,finishReview} from './review.js';
const $=id=>document.getElementById(id);
const progress=t=>{$('progress').textContent=t;};
const controls=['rom','movie','scaling','initial','gap','camera','share','process'];
let session;
function halt(message){
  const s=session;session=null;
  s?.worker.terminate();
  s?.reader?.cancel().catch(()=>{});
  s?.stream?.getTracks().forEach(t=>t.stop());
  if(s?.video){s.video.pause();s.video.srcObject=null;}
  for(const id of controls)$(id).disabled=false;
  $('cancel').disabled=true;
  finishReview();progress(message);
}
function fail(e){
  console.error(e);
  const text=String(e?.message??e);
  const advice=/seed/i.test(text)?'初期 seed を確認してください。既知の録画では空欄にしてください。':
    /ROM|nds|nitro/i.test(text)?'日本版 ROM を選び直してください。':
    /MP4|codec|decod/i.test(text)?'Chrome または Edge で MP4 録画を選び直してください。':
    /NotAllowed|NotFound|permission/i.test(text)?'カメラまたは共有画面を選び、アクセスを許可してください。':
    /capture queue/.test(text)?'映像を録画して、同じ区間をもう一度解析してください。':
    /横並び|左右/.test(text)?'画面全体を左右に並べてください。':'入力を確認して、もう一度開始してください。';
  halt(`エラー：${advice}`);
}
function submit(s,frame){
  // Release the camera's surface before the worker does any recognition.
  // Holding even a few frames while registering a new map stalls capture.
  try {
    if(session!==s)return;
    const pts=frame.timestamp/1e6;
    s.epoch??=pts;
    const bin=Math.floor((pts-s.epoch)*30+0.49998);
    // Copy at most one real frame per bin. A west solve or a slow hall
    // match must not stop capture. Fail rather than imply a complete tail.
    if(bin<=s.last)return;
    if(s.pending>=1800)throw Error('capture queue full');
    s.last=bin;
    const w=frame.displayWidth,h=Math.round(w*3/8);
    if(w<512 || h>frame.displayHeight)throw Error('横並び2画面、幅512px以上の映像が必要です');
    s.ctx.drawImage(frame,0,0,w,h,0,0,512,192);
    const pixels=s.ctx.getImageData(0,0,512,192).data;
    s.pending++;
    s.worker.postMessage({pixels,pts:pts-s.epoch},[pixels.buffer]);
  }finally{frame.close();}
}
async function capture(s){
  const track=s.stream.getVideoTracks()[0];
  s.ctx=new OffscreenCanvas(512,192).getContext('2d',{willReadFrequently:true,alpha:false});
  s.ctx.imageSmoothingQuality='high';
  const end=()=>{if(session===s && !s.ending){s.ending=true;s.worker.postMessage({end:true});}};
  track.onended=end;
  if(track.readyState==='ended'){end();return;}
  if(globalThis.MediaStreamTrackProcessor){
    s.reader=new MediaStreamTrackProcessor({track,maxBufferSize:4}).readable.getReader();
    while(session===s){const {done,value}=await s.reader.read();if(done)break;submit(s,value);}
    end();return;
  }
  const video=s.video=document.createElement('video');
  video.muted=true;video.playsInline=true;video.srcObject=s.stream;
  await video.play();
  function frame(_,meta){
    if(session!==s || s.ending)return;
    try{submit(s,new VideoFrame(video,{timestamp:Math.round(meta.mediaTime*1e6)}));}catch(e){fail(e);return;}
    video.requestVideoFrameCallback(frame);
  }
  video.requestVideoFrameCallback(frame);
}
function message(s,data){
  if(session!==s)return;
  if(data.error){fail(data.error);return;}
  if(data.ack){s.pending--;return;}
  if(data.message)progress(data.message);
  if(data.scaler)$('scaler').textContent=`縮小：${data.scaler}`;
  if(data.initialized){
    const hint=data.seed===null?'初期 seed 不明・観測のみ':`初期 seed 0x${data.seed.toString(16)}`;
    $('reading').textContent=hint;
    if(s.stream){progress('ライブ入力を待っています');capture(s).catch(e=>{if(session===s)fail(e);});}
  }
  if(data.row){
    const r=data.row;
    if(!data.archive)progress(`${s.stream?'ライブ':'録画'} ${r.pts.toFixed(2)} 秒｜${r.title??(r.map==='dark'?'暗転':'地名を確認中')}${data.gaps?`｜欠測 ${data.gaps}`:''}`);
    preview(r,data.pixels,data.passage,data.archive);
  }
  if(data.interim)report(data.interim);
  if(data.report){
    report(data.report);
    const a=$('download');if(a.href)URL.revokeObjectURL(a.href);
    a.href=URL.createObjectURL(data.blob);a.hidden=false;
  }
  if(data.done)halt('解析完了');
}
async function begin(mode){
  const rom=$('rom').files[0],file=mode==='movie'?$('movie').files[0]:null;
  if(!rom)return progress('JPN ROM を選択してください。');
  if(mode==='movie' && !file)return progress('録画を選択してください。');
  if(!isSecureContext || (mode==='share' && !navigator.mediaDevices?.getDisplayMedia) || (mode==='camera' && !navigator.mediaDevices?.getUserMedia))return progress('Chrome または Edge で公開ページを開いてください。');
  const worker=new Worker(new URL('./auto.js',import.meta.url),{type:'module'});
  const s=session={worker,pending:0,last:-1};
  for(const id of controls)$(id).disabled=true;
  $('cancel').disabled=false;
  resetReview();$('scaler').textContent='';
  progress(file?'準備中…':'映像へのアクセス許可を待っています…');
  worker.onmessage=e=>message(s,e.data);
  worker.onerror=e=>{if(session===s)fail(e.message||'Worker を読み込めません');};
  try{
    if(!file){
      const video={frameRate:{ideal:30,max:60},width:{ideal:1920}};
      const stream=await (mode==='share'?navigator.mediaDevices.getDisplayMedia({video,audio:false}):navigator.mediaDevices.getUserMedia({video,audio:false}));
      if(session!==s){stream.getTracks().forEach(t=>t.stop());return;}
      s.stream=stream;
    }
    worker.postMessage({rom,file,webgpu:$('scaling').value==='gpu',initial:$('initial').value.trim(),gap:Number($('gap').value)});
  }catch(e){if(session===s)fail(e);}
}
$('process').onclick=()=>begin('movie');
$('share').onclick=()=>begin('share');
$('camera').onclick=()=>begin('camera');
$('cancel').onclick=()=>halt('停止しました');
addEventListener('pagehide',()=>{if(session)halt('停止しました');});
