import init,{Engine} from '../pkg/dq9_at.js';

// One instance owns the entire AT history. The other instances are stateless
// image matchers: they never receive an AT, a saved answer or a route guess.
let engine,tail=false;
const query=v=>JSON.parse(engine.query(JSON.stringify(v)));
async function compute({op,rom,survey,matcher,pts,pixels,title,request}){
  switch(op){
  case 'init':
    await init();
    engine=new Engine(new Uint8Array(rom instanceof Blob?await rom.arrayBuffer():rom));
    query(survey);
    if(matcher)query({op:'prepare_hall'});
    return;
  case 'watch':return JSON.parse(engine.watch(title,new Uint8Array(pixels.buffer)));
  case 'west':{
    const result=query({op:'passage_solve',continue_hall:true});
    tail=!!result.continue_hall;
    return result;
  }
  case 'tail':
    if(!tail)return;
    // The solver's continuous interval ends at a break. Do not attach a
    // post-battle observation to the pre-battle graph.
    {
      const row=JSON.parse(engine.passage_frame(pts,new Uint8Array(pixels.buffer)));
      if(row?.ready)tail=false;
      return row;
    }
  case 'frame':return JSON.parse(engine.passage_frame(pts,new Uint8Array(pixels.buffer)));
  case 'query':return query(request);
  default:throw Error('unknown compute operation');
  }
}
self.onmessage=async({data})=>{
  try{
    const result=await compute(data);
    const pixels=data.op==='frame'||data.op==='watch'||data.keep?data.pixels:null;
    postMessage({result,pixels},pixels?[pixels.buffer]:[]);
  }catch(e){postMessage({error:String(e)});}
};
