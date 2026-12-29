// Local, bounded MP4 demux for WebCodecs. Never seek a playing <video> to
// estimate a frame number: decode from a sync sample, use presentation times.
// Classic sample tables and the sidx/moof layout of the reference recordings.
const bad = message => { throw Error(`MP4: ${message}`); };
const u32=(b,i)=>b.getUint32(i);
const u64=(b,i)=>{
  const n=Number(b.getBigUint64(i));
  if (!Number.isSafeInteger(n)) bad('64 bit offset');
  return n;
};
const tag=(b,i)=>String.fromCharCode(...new Uint8Array(b.buffer,b.byteOffset+i,4));
const sub=(b,i,n)=>{
  if (i<0 || n<0 || i+n>b.byteLength) bad('ボックスの範囲外');
  return new DataView(b.buffer,b.byteOffset+i,n);
};
const bytes=async(file,offset,size)=>{
  if(offset<0 || size<0 || offset+size>file.size || size>128*1024**2) bad('読み取り範囲外');
  return new DataView(await file.slice(offset,offset+size).arrayBuffer());
};
function header(b,i,left){
  const size=u32(b,i), len=size===1?u64(b,i+8):size||left, head=size===1?16:8;
  if(len<head || len>left) bad('不正なサイズ');
  return {type:tag(b,i+4),len,head};
}
function* boxes(b,i=0){
  while (i<b.byteLength){
    const {len,type,head}=header(b,i,b.byteLength-i);
    yield {type,data:sub(b,i+head,len-head)};
    i+=len;
  }
}
function get(b,type,i=0){for(const box of boxes(b,i)) if(box.type===type) return box.data;}
function list(b,type){return [...boxes(b)].filter(x=>x.type===type).map(x=>x.data);}
const clock=b=>u32(b,b.getUint8(0)?20:12);
function track(moov){
  for(const t of list(moov,'trak')){
    const mdia=get(t,'mdia');
    if(tag(get(mdia,'hdlr'),8)!=='vide') continue;
    const tk=get(t,'tkhd'), id=u32(tk,tk.getUint8(0)?20:12);
    const scale=clock(get(mdia,'mdhd'));
    if(!scale) bad('時刻単位なし');
    const table=get(get(mdia,'minf'),'stbl');
    const sample=[...boxes(get(table,'stsd'),8)][0];
    const {type,data}=sample;
    const codecBox={avc1:'avcC',avc3:'avcC',vp09:'vpcC',av01:'av1C'}[type];
    if(!codecBox) bad(`未対応のコーデック ${type}`);
    const b=get(data,codecBox,78);
    const config={codedWidth:data.getUint16(24),codedHeight:data.getUint16(26)};
    if(type.startsWith('avc')){
      config.codec='avc1.'+[1,2,3].map(i=>b.getUint8(i).toString(16).padStart(2,'0')).join('');
      config.description=b;
    }else if(type==='vp09'){
      config.codec='vp09.'+[b.getUint8(4),b.getUint8(5),b.getUint8(6)>>4].map(n=>String(n).padStart(2,'0')).join('.');
    }else config.codec=`av01.${b.getUint8(1)>>5}.${String(b.getUint8(1)&31).padStart(2,'0')}M.${b.getUint8(2)&64?'10':'08'}`;
    let offset=0;
    const edits=get(t,'edts'), elst=edits && get(edits,'elst');
    if(elst){
      const wide=elst.getUint8(0), count=u32(elst,4);
      for(let j=0;j<count;j++){
        const i=8+j*(wide?20:12), media=wide?Number(elst.getBigInt64(i+8)):elst.getInt32(i+4);
        if(u32(elst,i+(wide?16:8))!==65536) bad('変速編集は未対応');
        if(media===-1) offset+=(wide?u64(elst,i):u32(elst,i))/clock(get(moov,'mvhd'));
        else {if(j!==count-1) bad('複数編集区間は未対応');offset-=media/scale;}
      }
    }
    const mvex=get(moov,'mvex');
    const trex=mvex && list(mvex,'trex').find(b=>u32(b,4)===id);
    return {id,scale,table,config,offset,trex};
  }
  bad('映像トラックがありません');
}
function classic({table,scale,offset}){
  const stsz=get(table,'stsz'), common=u32(stsz,4), count=u32(stsz,8);
  if(!count || count>6_000_000) bad('未対応のサンプル数');
  const co=get(table,'co64'), chunks=co||get(table,'stco'), stsc=get(table,'stsc');
  const sync=get(table,'stss'), pos=new Float64Array(count), pts=new Float64Array(count);
  const size=i=>common||u32(stsz,12+4*i);
  let slot=0,i=0;
  for(let c=1;c<=u32(chunks,4);c++){
    if(slot+1<u32(stsc,4) && u32(stsc,20+slot*12)===c) slot++;
    let p=co?u64(co,c*8):u32(chunks,4+4*c);
    if(u32(stsc,16+slot*12)!==1) bad('複数の映像形式');
    for(let j=0;j<u32(stsc,12+slot*12);j++){
      if(i>=count) bad('stsc');pos[i]=p;p+=size(i++);
    }
  }
  if(i!==count) bad('stsz');
  let time=0;
  for(const type of ['stts','ctts']){
    const b=get(table,type);if(!b) continue;
    i=0;
    for(let j=0;j<u32(b,4);j++){
      const k=8+8*j, n=u32(b,k), d=b.getUint8(0)?b.getInt32(k+4):u32(b,k+4);
      if(i+n>count) bad(type);
      for(let m=0;m<n;m++,i++){
        if(type==='stts'){pts[i]=time;time+=d;}else pts[i]+=d;
      }
    }
    if(i!==count) bad(type);
  }
  const groups=[];
  let next=0;
  for(i=0;i<count;i++){
    if(sync && (next>=u32(sync,4) || u32(sync,8+4*next)!==i+1)) continue;
    next++;
    const start=i,end=!sync?i+1:next<u32(sync,4)?u32(sync,8+4*next)-1:count;
    if(end<=start || end>count || end-start>10000) bad('stss');
    groups.push({time:pts[i]/scale+offset, samples:async onlyKey=>{
      const rows=[];
      for(let j=start;j<(onlyKey?start+1:end);j++)rows.push({pos:pos[j],size:size(j),pts:pts[j]/scale+offset,key:j===start});
      return rows;
    }});
  }
  return {groups,duration:time/scale+offset};
}
async function fragment(file,at,length,{id,scale,offset,trex},onlyKey){
  let p=at;
  while(p<at+length){
    const h=header(await bytes(file,p,16),0,at+length-p);
    if(h.type!=='moof'){p+=h.len;continue;}
    const moof=await bytes(file,p+h.head,h.len-h.head);
    for(const traf of list(moof,'traf')){
      const hd=get(traf,'tfhd');if(u32(hd,4)!==id)continue;
      const tfdt=get(traf,'tfdt');let t=tfdt.getUint8(0)?u64(tfdt,4):u32(tfdt,4);
      const flags=u32(hd,0);let k=8;
      const base=flags&1?u64(hd,k):p;
      if(flags&1) k+=8;
      if(flags&2) k+=4;
      const def=(bit,i)=>{if(!(flags&bit))return trex?u32(trex,i):0;k+=4;return u32(hd,k-4);};
      const duration=def(8,12),size=def(16,16),state=def(32,20);
      let pos=base;
      const rows=[];
      for(const run of list(traf,'trun')){
        const mode=u32(run,0);let j=8;
        const value=(bit,fallback)=>{if(!(mode&bit))return fallback;j+=4;return u32(run,j-4);};
        if(mode&1)pos=base+(value(1,0)|0);
        const first=value(4,state);
        for(let i=0;i<u32(run,4);i++){
          const d=value(256,duration), n=value(512,size), flags=value(1024,i?state:first), comp=value(2048,0);
          if(!n || !d || rows.length>=10000) bad('trun');
          rows.push({pos,size:n,pts:(t+(mode>>>24?comp|0:comp))/scale+offset,key:!(flags&65536)});
          if(onlyKey) return rows;
          pos+=n;t+=d;
        }
      }
      return rows;
    }
    p+=h.len;
  }
  bad('moof に映像がありません');
}
function fragmented(file,index,end,tr){
  const scale=u32(index,8),wide=index.getUint8(0);
  let at=end+(wide?u64(index,20):u32(index,16)),time=wide?u64(index,12):u32(index,12);
  const k=wide?30:22,groups=[];
  for(let i=0;i<index.getUint16(k);i++){
    const j=k+2+12*i,length=u32(index,j),p=at;
    if(length>>>31 || p+length>file.size) bad('sidx');
    groups.push({time:time/scale,samples:only=>fragment(file,p,length,tr,only)});
    at+=length;time+=u32(index,j+4);
  }
  return {groups,duration:time/scale};
}
export async function openMP4(file){
  let tr,index,end;
  for(let at=0;at<file.size;){
    const {head,type,len}=header(await bytes(file,at,Math.min(16,file.size-at)),0,file.size-at);
    if(type==='moov')tr=track(await bytes(file,at+head,len-head));
    if(type==='sidx'){index=await bytes(file,at+head,len-head);end=at+len;}
    if(tr && (!tr.trex || index))break;
    if(type==='moof' && !index)bad('索引なしの分割 MP4');
    at+=len;
  }
  if(!tr)bad('moov がありません');
  const {groups,duration}=index && tr.trex?fragmented(file,index,end,tr):classic(tr);
  if(!groups.length || !Number.isFinite(duration) || duration<=0)bad('空の映像');
  return {groups,duration,config:tr.config};
}
// Back pressure includes already decoded VideoFrames, not just decodeQueueSize.
// Deliver in presentation order. Frame ownership only lasts for the callback.
export async function decode(file,source,{start=0,stop=Infinity,index=false,prepare},consume,progress){
  const {groups,config}=source;
  if(!globalThis.VideoDecoder || !(await VideoDecoder.isConfigSupported(config)).supported)bad(`このブラウザは ${config.codec} の WebCodecs 非対応です。HTTPS または localhost の Chrome / Edge をお試しください`);
  let failure,done=false;
  const frames=[],ready=[];
  const decoder=new VideoDecoder({output:f=>frames.push(f),error:e=>{failure=e;}});
  decoder.configure(config);
  async function drain(){
    while(frames.length && !done){
      // Overlap GPU readbacks only for pictures already delivered by the
      // decoder. Never wait for future frames or reorder presentation.
      if(prepare)while(ready.length<Math.min(3,frames.length)){
        const next=frames[ready.length],time=next.timestamp/1e6;
        ready.push(time>=start-1e-6 && time<stop?prepare(next,time):null);
      }
      const frame=frames.shift(),prepared=prepare?ready.shift():null;
      try{
        const pts=frame.timestamp/1e6;
        if(pts>=stop){done=true;return;}
        if(pts>=start-1e-6 && await consume(frame,pts,prepared)){done=true;return;}
      }finally{frame.close();}
    }
    if(failure)throw failure;
  }
  try{
    let i=0;while(i+1<groups.length && groups[i+1].time<=start)i++;
    for(;i<groups.length && !done;i++){
      if(groups[i].time>=stop)break;
      const rows=await groups[i].samples(index);
      if(!rows[0]?.key)bad('同期サンプルなし');
      const a=rows[0].pos,b=rows.at(-1).pos+rows.at(-1).size;
      const payload=await bytes(file,a,b-a);
      for(const r of rows){
        if(failure)throw failure;
        decoder.decode(new EncodedVideoChunk({type:r.key?'key':'delta',timestamp:Math.round(1e6*r.pts),data:sub(payload,r.pos-a,r.size)}));
        while(decoder.decodeQueueSize>8 && !done){
          await new Promise(resolve=>setTimeout(resolve,0));await drain();
        }
        if(frames.length)await drain();
        if(done)break;
      }
      if(index)progress(i+1,groups.length);
    }
    if(!done){await decoder.flush();await drain();}
  } finally {
    if(decoder.state!=='closed')decoder.close();
    for(const f of frames)f.close();
  }
}
