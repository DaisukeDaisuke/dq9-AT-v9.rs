import init, {Engine} from '../pkg/dq9_at.js';

const ready = init();
let engine;
let stop = false;
const run = v => JSON.parse(engine.query(JSON.stringify(v)));

// Read one complete frame at a time, regardless of worker throughput. Never
// replace a missing capture sample with a duplicate or infer time from speed.
async function analyze({file, fps, start}) {
  const bytes = 512 * 192 * 4;
  if (!file?.size || file.size % bytes || !(fps > 0) || !Number.isFinite(start)) {
    throw Error('512×192 RGBA の完全なフレーム列と fps / PTS を指定してください');
  }
  stop = false;
  run({op:'vision',right_edge:[242,250]});
  const records = [];
  const frames = file.size / bytes;
  for (let i=0; i<frames && !stop; i++) {
    const buffer=await file.slice(i*bytes,(i+1)*bytes).arrayBuffer();
    const output=engine.frame(start+i/fps,new Uint8Array(buffer));
    if (output==='null') continue;
    records.push(output+'\n');
    self.postMessage({progress:`${i+1} / ${frames}`,buffer,output},[buffer]);
  }
  return {log:new Blob(records,{type:'application/x-ndjson'}),status:stop?'停止しました':'解析完了'};
}
self.onmessage = async ({data}) => {
  if (data.op==='stop') {stop=true; return;}
  try {
    await ready;
    if (data.op==='reset') {
      engine?.free(); engine=undefined;
      engine=new Engine(data.rom?new Uint8Array(await data.rom.arrayBuffer()):new Uint8Array());
      self.postMessage({status:data.rom?'ROM 読み込み完了':'ROM なし'});
    } else if (!engine) throw Error('初期化してください');
    else if (data.op==='analyze') self.postMessage(await analyze(data));
    else {
      const v=JSON.parse(data.request);
      const output=JSON.stringify(Array.isArray(v)?v.map(run):run(v));
      self.postMessage({output,status:'計算完了'});
    }
  } catch (error) { self.postMessage({status:'エラー',error:String(error)}); }
};
