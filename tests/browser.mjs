// Run against a local Chromium test profile (fake camera + remote debugging).
// node tests/browser.mjs http://127.0.0.1:9397 ROM short.mp4
import assert from 'node:assert/strict';
import {resolve} from 'node:path';
import {setTimeout as sleep} from 'node:timers/promises';
const [address,rom,video]=process.argv.slice(2);
const target=(await(await fetch(address+'/json')).json()).find(t=>t.type==='page' && t.title.startsWith('DQ9 AT'));
assert(target,'Open index.html in the test profile');
const ws=new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok,no)=>{ws.onopen=ok;ws.onerror=no;});
let id=0;const pending=new Map();
ws.onmessage=e=>{const m=JSON.parse(e.data);if(pending.has(m.id)){pending.get(m.id)(m);pending.delete(m.id);}};
async function send(method,params={}){
  const reply=new Promise(ok=>pending.set(++id,ok));ws.send(JSON.stringify({id,method,params}));
  const r=await reply;if(r.error)throw Error(JSON.stringify(r.error));return r.result;
}
async function js(expression){
  const r=await send('Runtime.evaluate',{expression,userGesture:true,awaitPromise:true,returnByValue:true});
  if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;
}
async function choose(selector,path){const {root}=await send('DOM.getDocument');const {nodeId}=await send('DOM.querySelector',{nodeId:root.nodeId,selector});await send('DOM.setFileInputFiles',{nodeId,files:[resolve(path)]});}
const click=id=>js(`document.getElementById('${id}').click()`);
const status=()=>js(`document.getElementById('progress').textContent`);
async function until(pred,max=15000){
  const t=Date.now();let last='';while(Date.now()-t<max){const line=await status();if(line.startsWith('エラー'))throw Error(line);if(pred(line))return;
    if(line!==last && Date.now()-t>3000){console.error(line);last=line;}await sleep(500);}
  throw Error('timeout: '+await status());
}
try{
  // A hard reload bypasses the COI service worker, unlike a normal visit.
  await send('Page.reload');await sleep(1200);
  if(process.env.COI)assert(await js('crossOriginIsolated && !!navigator.serviceWorker.controller'));
  if(process.env.CHECK_GPU){
    // Exercise the real WGSL pipeline even on a software WebGPU adapter.
    const check=async()=>{
      const {createScaler}=await import('./web/scale.js');
      const adapter=await navigator.gpu.requestAdapter();
      const device=await adapter.requestDevice();
      const scale=await createScaler(device);
      const ctx=new OffscreenCanvas(1024,576).getContext('2d');
      const frames=[];
      for(const color of ['red','blue','lime']){
        ctx.fillStyle='white';ctx.fillRect(0,0,1024,576);
        ctx.fillStyle=color;ctx.fillRect(0,0,1024,384);
        ctx.fillStyle='black';ctx.fillRect(0,0,1,2);
        frames.push(new VideoFrame(ctx.canvas,{timestamp:0}));
      }
      try{
        const pictures=await Promise.all(frames.map((f,i)=>scale(f,i===1)));
        return pictures.map((p,i)=>{
          const channel=[0,2,1][i];
          return p.length===(i===1?256*18:512*192)*4 && p.every((v,j)=>{
            const target=j%4===3?255:j%4!==channel?0:j<4?128:255;
            return Math.abs(v-target)<=1;
          });
        });
      }finally{for(const f of frames)f.close();device.destroy();}
    };
    assert.deepEqual(await js(`(${check})()`),[true,true,true]);
  }
  await choose('#rom',rom);await choose('#movie',video);
  await click('process');await sleep(150);await click('cancel');assert.equal(await status(),'停止しました');
  if(process.env.SHARE){
    await click('share');await until(x=>x.startsWith('ライブ '));await sleep(1000);
    assert(await js(`!document.getElementById('livePreview').hidden`));
    await click('cancel');assert.equal(await status(),'停止しました');
    console.error('OK: screen capture, preview and stop');
  }
  const live=process.env.LIVE_SEED;
  if(live)await js(`document.getElementById('initial').value=${JSON.stringify(live)}`);
  await click('camera');await until(x=>x.startsWith('ライブ '));await sleep(1200);
  console.error(await status());
  if(live){
    for(let i=0;i<(process.env.HALL?600:150);i++){
      if(await status()==='解析完了')break;
      if(!process.env.HALL && await js(`!document.getElementById('diagnostic').hidden`))break;
      if(i%10===0)console.error(await status(),await js(`document.getElementById('reading').textContent`));
      await sleep(500);
    }
    await click('cancel');
  }else{
    await click('cancel');assert.equal(await status(),'停止しました');
    const count=Number(process.env.VISITS);
    if(process.env.RETURNS){
      const gap=Number(process.env.GAP??64);
      assert.equal(await js(`document.getElementById('gap').value='${gap}';Number(document.getElementById('gap').value)`),gap);
    }
    if(count)await js(`{
      const Native=Worker;
      window.Worker=class extends Native {
        constructor(...args){
          super(...args);
          this.addEventListener('message',({data})=>{
            if(data.report?.observation && data.report.passage===${count}){
              window.testFinished=true;
              setTimeout(()=>document.getElementById('cancel').click(),0);
            }
          });
        }
      };
    }`);
    await click('process');await until(s=>s==='解析完了'||(count && s==='停止しました'),count?3600000:600000);
    if(count)assert(await js('window.testFinished'));
    assert.equal(await js(`document.getElementById('scaling')===null`),true);
    assert.match(await js(`document.getElementById('scaler').textContent`),/^縮小：(WebGPU|Canvas)/);
  }
  const reports=await js(`(async()=>{const text=await(await fetch(document.getElementById('download').href)).text();return text.trim().split('\\n').map(JSON.parse).filter(x=>x.type==='passage')})()`);
  assert(reports.length);
  if(process.env.VISITS){
    assert.equal(reports.length,Number(process.env.VISITS));
    for(const report of reports){
      const {rooms,exit}=report.observation;
      assert(rooms.length && rooms.every((r,i)=>r.first<=r.last && (!i||r.first>rooms[i-1].last)));
      if(exit)assert(exit.pts>rooms.at(-1).last);
    }
  }
  assert.equal(await js(`document.getElementById('choice').options.length`),reports.length);
  if(reports[0].F05){
    await js(`document.getElementById('choice').selectedIndex=0;document.getElementById('choice').dispatchEvent(new Event('change'))`);
    assert(await js(`!document.getElementById('chart').hidden && document.getElementById('scrub').max>0`));
    await js(`document.getElementById('scrub').value=0;document.getElementById('scrub').dispatchEvent(new Event('input'))`);
    await sleep(250);
    assert(await js(`document.getElementById('reading').textContent.includes('#')`));
  }
  if(process.env.RETURNS){
    const r=reports[0],t=r.returns?.[0];
    assert(t,'expected a post-battle report');
    console.error('return',t.status,t.reason,t.entry,t.count,t.return_count,t.delta_count,t.cuts);
    assert.equal(t.gap,Number(process.env.GAP??64));
    assert.equal(t.status,'SUPPORTED');
    assert(t.parents>0 && t.entry>=t.return_count && t.return_count>0);
    assert.equal(t.count,new Set(t.current).size);
    assert.equal(t.delta_count,t.deltas.length);
    assert(t.cuts.length>=2 && t.cuts.every((c,i)=>c.through>(t.cuts[i-1]?.through??t.returned)));
    assert.equal(t.cuts.at(-1).count,t.count);
    assert(await js(`!document.getElementById('returns').hidden && document.querySelector('#returnList strong').textContent.includes('${t.count.toLocaleString('ja-JP')} 件')`));
    const button=`document.querySelector('#returnList button:enabled')`;
    const point=await js(`${button}?.textContent.split('　')[0]`);
    assert(point);await js(`${button}.click()`);await sleep(250);
    assert(await js(`document.getElementById('frameTime').textContent.startsWith('${point}')`));
  }
  if(process.env.HALL){
    const h=(reports[0].axis_retry??reports[0]).hall;
    assert(h?.tracked && h?.dense,'expected a continuous hall observation');
    assert(await js(`!document.getElementById('hall').hidden && !document.getElementById('hallPlot').hidden`));
    const verdict=await js(`document.getElementById('verdict').textContent`);
    for(const mode of ['tracked','dense',...(h.label_probe?['label_probe']:[])]){
      await js(`{const m=document.getElementById('hallMode');m.value='${mode}';m.dispatchEvent(new Event('change'));}`);
      assert.equal(await js(`document.getElementById('verdict').textContent`),verdict);
      assert.equal(await js(`document.getElementById('hallMode').value`),mode);
      if(mode==='label_probe')assert(await js(`document.getElementById('hallNote').textContent.includes('保留')`));
      const button=`document.querySelector('#hallSteps button:enabled')`;
      const time=await js(`${button}?.textContent.split('　')[0]`);
      assert(time,mode);await js(`${button}.click()`);await sleep(300);
      assert(await js(`document.getElementById('frameTime').textContent.startsWith('${time}')`));
    }
    await send('Emulation.setDeviceMetricsOverride',{width:390,height:820,mobile:true,deviceScaleFactor:1});
    assert(await js(`document.documentElement.scrollWidth<=390`));
    await send('Emulation.clearDeviceMetricsOverride');
  }
  console.log(JSON.stringify(reports));
}finally{ws.close();}
