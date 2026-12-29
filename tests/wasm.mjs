// Test the web target itself (not a separate nodejs build). No npm modules.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import init, {Engine} from '../pkg/dq9_at.js';
await init({module_or_path: readFileSync(new URL('../pkg/dq9_at_bg.wasm', import.meta.url))});
const example = name => JSON.parse(readFileSync(new URL(`../examples/${name}.json`,import.meta.url)));
const rom = process.argv[2];
const engine = new Engine(rom ? readFileSync(rom) : new Uint8Array());
const run = v => JSON.parse(engine.query(JSON.stringify(v)));
const q = 4096;
const mon = {track:1,species:[56],relative:[-5*q,-4*q,2*q,4*q]};
const other = {track:2,species:[56],relative:[-9*q,-7*q,-6*q,-4*q]};
function ticks(a,b,lane=0) {
  const xyz=[42*q,q,-8*q+lane];
  return Array.from({length:b-a},(_,i)=>({pts:(a+i+1)/20,home:0,tod:1,xyz,true_ms:50,effective_ms:50,
    facing:a+i<20?[-q,0,0]:[0,0,-q]}));
}
function update(a,b,objects,lanes) {
  const segments={};
  for(let i=0;i<lanes;i++){
    const steps=ticks(a,b,i);
    segments[i]={ticks:steps,xyz:steps.at(-1).xyz};
  }
  return run({op:'update',segments,pts:b/20,frames:[objects]});
}
assert.throws(()=>engine.query('{'));
assert.equal(run(example('micro')).distinct_A,24);
assert.equal(update(0,20,[],2).distinct_A,24);
assert.equal(update(20,40,[mon],2).distinct_A,7);
assert.equal(update(40,41,[other],1).current_AT,28);
assert.deepEqual(run({op:'feedback'}),[{'0':[23]},{'0':[25]},{'0':[28]},{'0':[28]}]);
assert.deepEqual(run({op:'explain',a:28}).births.map(b=>b.B),[25,28]);
assert.deepEqual(run({op:'load_route',steps:example('shrine-loads')}).load_draws,[32]);
const initial={...example('micro'),cap:256,origins:{0:{entry_window:[1,39]}}};
run(initial);
const seq=ticks(0,249).map((t,i)=>{const f=i+1,active=f<=26||(227<=f&&f<=240);return {...t,pts:f,generate:active,move:active,pickup:[f===249?2:0]}});
const samples={};
for (const f of [20,23,26]) samples[f]=[{foot:[36,110],species:99}];
for (const f of [240,243,246]) samples[f]=[{foot:[94,110],species:56}];
const hall=run({op:'hall_tracks',ticks:{0:seq},samples,checkpoints:[26,249]});
assert.equal(hall.tracked.failed_stage,'label');
assert.equal(hall.tracked.failed_at,26);
assert.equal(hall.label_probe.status,'SUPPORTED');
assert.deepEqual(hall.label_probe.cuts.map(c=>c.f),[20,23,26,240,243,246,249]);
for(const invalid of [{samples:{20:[{foot:[1e30,0],species:1}]}},{windows:{1:[9,8]}},{checkpoints:[-1]}]){
  assert.throws(()=>run({op:'hall_tracks',ticks:{0:seq},samples,checkpoints:[26,249],...invalid}));
}
assert.equal(run({op:'decision'}).distinct_A,39); // offline probe never mutates a live cut
console.log('OK: Wasm micro slide, feedback, witness, atlas and hall diagnostic');
if (rom) {
  const solution=run(example('conditional'));
  assert.deepEqual(solution.observations,[{zone:20001,current:[16],translations:320}]);
  assert.deepEqual(solution.shrine_entry,[34]);
  assert.deepEqual(solution.plans.map(p=>p.worst_ms),[3003,null,3003,null]);
  for(const [option,lower,gain] of [[{},180,131],[{loads:true},218,169],[{atlas_loads:true},295,266]]){
    const r=run({op:'route_floor',...example('route-evidence'),...option});
    assert.equal(r.lower,lower);assert.equal(r.minimum_gain,gain);
  }
  assert.equal(run({op:'pickup_timer',...example('pickup-timer')}).safe_for_ms,689399);
  const cfg=example('clocked');
  run({op:'online',config:cfg});
  assert.equal(run({op:'observe',map:'F05',pts:0,objects:[]}).status,'pickup_clock_unresolved');
  cfg.clocked.sweep.timer=example('pickup-timer');
  run({op:'online',config:cfg});
  assert.equal(run({op:'observe',map:'F05',pts:0,objects:[],cues:[[0,19302]]}),null);
  const bank=run({op:'vision',right_edge:[242,250]});
  assert.equal(bank.views,2304);assert.equal(bank.titles,208);
  assert.equal(JSON.parse(engine.frame(0,new Uint8Array(512*192*4))).map,'dark');
  console.log('OK: Wasm JPN ROM, conditional, route floor, pickup, clocked and ROM bank');
  for(const invalid of [{beam:1000000},{cues:[{f:0,pin:[1e17,0]}]}]){
    assert.throws(()=>run({op:'pin_paths',map:'F06',cues:[{f:0,pin:null}],...invalid}));
  }
  run({op:'survey',video:'unknown.mp4'});
  const blank=new Uint8Array(512*192*4);
  run({op:'passage_start',start:0});
  assert.throws(()=>engine.watch_title(0,blank.subarray(0,18)));
  assert.throws(()=>engine.watch('null',blank.subarray(0,18)));
  assert.equal(engine.watch_title(0,blank),'null');
  run({op:'prepare_hall'});
  assert.deepEqual(JSON.parse(engine.watch('null',blank)),{map:null,pin:null,pin_screen:null,spots:[]});
  engine.passage_frame(0,blank);
  engine.passage_frame(2/30,blank);
  assert.equal(run({op:'passage_solve',continue_hall:true}).reason,'capture_cadence');
  assert.throws(()=>run({op:'hall_solve',current:[1]}));
  run({op:'passage_start',start:5});
  assert.equal(JSON.parse(engine.passage_frame(5,blank)).f,0);
  const missing=run({op:'passage_solve',continue_hall:true});
  assert.equal(missing.reason,'no_west_map_match');
  assert(!missing.continue_hall);
  assert.equal(missing.seed,null);
  console.log('OK: missing picture and fresh passage without a west history');
}
engine.free();
