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
  await send('Page.reload',{ignoreCache:true});await sleep(1200);
  await choose('#rom',rom);await choose('#movie',video);
  await click('process');await sleep(150);await click('cancel');assert.equal(await status(),'停止しました');
  const live=process.env.LIVE_SEED;
  if(live)await js(`document.getElementById('initial').value=${JSON.stringify(live)}`);
  await click('camera');await until(x=>x.startsWith('ライブ '));await sleep(1200);
  console.error(await status());
  if(live){
    for(let i=0;i<150;i++){
      if(await js(`!document.getElementById('diagnostic').hidden`))break;
      if(i%10===0)console.error(await status(),await js(`document.getElementById('reading').textContent`));
      await sleep(500);
    }
    await click('cancel');
  }else{
    await click('cancel');assert.equal(await status(),'停止しました');
    await click('process');await until(s=>s==='解析完了',600000);
  }
  const reports=await js(`(async()=>{const text=await(await fetch(document.getElementById('download').href)).text();return text.trim().split('\\n').map(JSON.parse).filter(x=>x.type==='passage')})()`);
  assert(reports.length);
  assert.equal(await js(`document.getElementById('choice').options.length`),reports.length);
  if(reports[0].F05){
    await js(`document.getElementById('choice').selectedIndex=0;document.getElementById('choice').dispatchEvent(new Event('change'))`);
    assert(await js(`!document.getElementById('chart').hidden && document.getElementById('scrub').max>0`));
    await js(`document.getElementById('scrub').value=0;document.getElementById('scrub').dispatchEvent(new Event('input'))`);
    await sleep(250);
    assert(await js(`document.getElementById('reading').textContent.includes('#')`));
  }
  console.log(JSON.stringify(reports));
}finally{ws.close();}
