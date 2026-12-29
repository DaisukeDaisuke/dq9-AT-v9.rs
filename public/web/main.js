const $=id=>document.getElementById(id);
const worker=new Worker(new URL('./worker.js',import.meta.url),{type:'module'});
const example=async key=>{
  const r=await fetch(`./examples/${key}.json`);
  if (!r.ok) throw Error(`${key}: HTTP ${r.status}`);
  return r.json();
};
function micro(config) {
  const q=4096;
  function update(a,b,lanes,obs) {
    const segments={};
    for (let i=0;i<lanes;i++) {
      const xyz=[42*q,q,-8*q+i];
      const ticks=Array.from({length:b-a},(_,j)=>({pts:(a+j+1)/20,xyz,home:0,tod:1,
        true_ms:50,effective_ms:50,facing:a+j<20?[-q,0,0]:[0,0,-q]}));
      segments[i]={xyz,ticks};
    }
    return {op:'update',pts:b/20,segments,frames:[obs]};
  }
  return [config, update(0,20,2,[]),
    update(20,40,2,[{track:1,species:[56],relative:[-5*q,-4*q,2*q,4*q]}]),
    update(40,41,1,[{track:2,species:[56],relative:[-9*q,-7*q,-6*q,-4*q]}]),
    {op:'feedback'},{op:'explain',a:28}];
}
async function select(){
  const key=$('example').value;
  const data=await example(key);
  let v=data;
  switch(key){
    case 'micro': v=micro(data);break;
    case 'route-evidence': v={op:'route_floor',...data};break;
    case 'shrine-loads': v={op:'load_route',steps:data};break;
    case 'pickup-timer': v={op:'pickup_timer',...data};break;
    case 'clocked': data.clocked.sweep.timer=await example('pickup-timer');v={op:'online',config:data};break;
  }
  $('request').value=JSON.stringify(v,null,2);
}
function busy(on,analyzing=false){
  for (const id of ['run','reset','analyze']) $(id).disabled=on;
  $('stop').disabled=!analyzing;
}
function send(data){
  busy(true,data.op==='analyze');
  $('status').textContent='処理中…';
  $('result').textContent='';
  $('pair').hidden=true;$('counts').textContent='';
  worker.postMessage(data);
}
worker.onmessage=({data})=>{
  $('status').textContent=data.progress??data.status;
  if(data.output){
    const result=JSON.parse(data.output);
    $('result').textContent=JSON.stringify(result,null,2);
    const counts=(Array.isArray(result)?result:[result]).map(r=>r?.distinct_A??r?.at?.count??r?.count).filter(Number.isFinite);
    if(counts.length)$('counts').textContent=`候補数：${counts.join(' → ')}`;
    if(data.buffer){
      const canvas=$('pair');canvas.hidden=false;
      const ctx=canvas.getContext('2d');ctx.putImageData(new ImageData(new Uint8ClampedArray(data.buffer),512,192),0,0);
      ctx.strokeStyle='#ffd486';ctx.fillStyle='#ffd486';ctx.lineWidth=2;
      for(const hit of result.objects){const [x,y,w,h]=hit.xywh;ctx.strokeRect(256+x,y,w,h);ctx.fillText('#'+(hit.species??'?'),256+x,Math.max(10,y-2));}
      $('counts').textContent=`${result.pts.toFixed(2)} 秒　${result.map_text?.title??''}　敵候補 ${result.objects.length} 体`+(result.at?.count!=null?`　AT ${result.at.count} 件`:'');
    }
  }
  if(data.error) $('result').textContent=data.error;
  if(data.log){const a=$('save');if(a.href) URL.revokeObjectURL(a.href);a.href=URL.createObjectURL(data.log);a.hidden=false;}
  if(!data.progress) busy(false);
};
worker.onerror=e=>{$('status').textContent=e.message||'Wasm の読み込みに失敗しました';busy(false);};
$('reset').onclick=()=>send({op:'reset',rom:$('rom').files[0]});
$('example').onchange=select;
$('run').onclick=()=>send({op:'query',request:$('request').value});
$('analyze').onclick=()=>send({op:'analyze',file:$('raw').files[0],fps:$('fps').valueAsNumber,start:$('pts').valueAsNumber});
$('stop').onclick=()=>worker.postMessage({op:'stop'});
await select();
send({op:'reset'});
