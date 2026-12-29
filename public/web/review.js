const el=id=>document.getElementById(id);
const names={M03:'ベクセリア',F05:'東ベクセリア',F06:'西ベクセリア',D04:'ふういんのほこら'};
const mint='#80f2cf',gold='#ffd486';
const time=t=>`${Math.floor(t/60)}:${(t%60).toFixed(2).padStart(5,'0')}`;
const frame=document.createElement('canvas');frame.width=512;frame.height=192;
const paint=frame.getContext('2d',{alpha:false});
let shots=[],reports=[],selection=[],imageToken=0;
function show(row,image){
  const canvas=el('livePreview'),ctx=canvas.getContext('2d');
  el('guide').hidden=true;canvas.hidden=false;
  ctx.imageSmoothingEnabled=false;ctx.drawImage(image,0,0,1024,384);
  ctx.font='bold 18px system-ui';ctx.lineWidth=3;ctx.strokeStyle=mint;
  if(row.pin_screen){
    const [x,y]=row.pin_screen.map(v=>2*v);
    ctx.beginPath();ctx.arc(x,y,16,0,Math.PI*2);ctx.stroke();
    ctx.beginPath();ctx.moveTo(x,y-24);ctx.lineTo(x,y-11);ctx.stroke();
  }
  if(row.cue?.angle!=null){
    const a=row.cue.angle/4096;
    ctx.beginPath();ctx.moveTo(768,214);ctx.lineTo(768+70*Math.sin(a),214+70*Math.cos(a));ctx.stroke();
  }
  for(const s of row.spots){
    const x=512+2*s.x,y=2*s.y;
    ctx.strokeStyle=gold;ctx.strokeRect(x-19,y-19,38,38);
    const label='#'+s.bound.join(' / '),w=ctx.measureText(label).width+12;
    const l=Math.max(512,Math.min(1024-w,x-w/2)),t=y>52?y-48:y+21;
    ctx.fillStyle='#081520e8';ctx.fillRect(l,t,w,26);ctx.fillStyle=gold;ctx.fillText(label,l+6,t+20);
  }
  el('frameTime').textContent=`${time(row.pts)}　${row.title??names[row.map]??''}`;
  el('reading').textContent=row.spots.length?`敵 ${row.spots.length} 体の候補　${row.spots.map(s=>'#'+s.bound.join('/')).join(' ・ ')}`:'';
}
export function preview(row,pixels,passage){
  imageToken++;
  paint.putImageData(new ImageData(pixels,512,192),0,0);show(row,frame);
  // Keep compact review pictures only for accepted colour measurements.
  if(row.spots.length){
    shots.push({row,passage,url:frame.toDataURL('image/jpeg',.86)});
    if(shots.length>1200)shots.shift();
  }
}
function reviewShot(){
  const picked=selection[+el('scrub').value];if(!picked)return;
  const img=new Image(),token=++imageToken;
  img.onload=()=>{if(token===imageToken)show(picked.row,img);};img.src=picked.url;
}
function drawTrend(branch){
  const canvas=el('chart'),ctx=canvas.getContext('2d');
  const legs=[branch.F05?.cuts??[],branch.F06?.cuts??[]];
  const cuts=legs.flat();canvas.hidden=!cuts.length;el('trend').textContent='';if(!cuts.length)return;
  ctx.clearRect(0,0,900,210);ctx.font='19px system-ui';
  const start=cuts[0][0],duration=Math.max(1,cuts.at(-1)[0]-start);
  const x=f=>100+775*(f-start)/duration;
  const max=Math.ceil(Math.log10(Math.max(...cuts.map(c=>c[1]),1)+1));
  const y=n=>174-134*Math.log10(n+1)/max;
  ctx.textAlign='right';
  for(let i=0;i<=max;i++){
    const n=i?10**i:0,top=y(n);ctx.fillStyle='#a9c1d4';ctx.fillText(n.toLocaleString(),91,top+6);
    ctx.fillStyle='#33485a';ctx.fillRect(100,top,775,1);
  }
  ctx.textAlign='left';ctx.lineWidth=3;
  const labels=[];
  for(const [i,seq] of legs.entries()){
    if(!seq.length)continue;
    const color=i?gold:mint,label=i?'西':'東';
    ctx.fillStyle=ctx.strokeStyle=color;ctx.fillText(label+'の候補数',Math.min(770,x(seq[0][0])),22);
    ctx.beginPath();
    for(const [f,n] of seq)ctx.lineTo(x(f),y(n));ctx.stroke();
    const [f,n]=seq.at(-1);ctx.beginPath();ctx.arc(x(f),y(n),5,0,2*Math.PI);ctx.fill();
    labels.push(`${label} ${seq[0][1].toLocaleString()} → ${n.toLocaleString()} 件`);
  }
  ctx.fillStyle='#a9c1d4';ctx.fillText('最初の観測',100,202);ctx.fillText('最終観測',785,202);
  el('trend').textContent=labels.join('　／　');
}
const advice={
  no_passage_window:'町を出る前から西の通過までを含む短い録画を選んでください。',
  missing_seed:'このプレイの初期 seed を入力して、もう一度解析してください。',
  unconfirmed_east_entry:'町を出る前、またはルーラの行き先を選ぶ前から解析してください。',
  missing_video_tail:'西に入ってから18秒以上続く録画を選んでください。',
  capture_cadence:'欠測があります。同じ場面の録画で再確認してください。',
  no_rom_pin:'左側に上画面全体が入るように調整してください。',
  sighting_outside_motion:'敵の見える区間を振り返ってください。',
  ambiguous_reentry:'東から西への移動を1回だけ含む録画を選んでください。',
};
function resultText(r){
  if(r.status==='SUPPORTED')return `候補 ${r.count.toLocaleString()} 件`+(r.count<=32?'：'+r.current.join('、'):'');
  if(r.status==='CONTRADICTION')return `${names[r.failed]??'この区間'}で一致する候補なし`;
  return `判定保留　${advice[r.reason]??'東から西へ移動する場面を確認してください。'}`;
}
function selectPassage(){
  const r=reports[+el('choice').value];if(!r)return;
  const branch=r.axis_retry??r;
  el('verdict').textContent=resultText(r)+(r.axis_retry?'\n位置の一部を保留した参考結果：'+resultText(branch):'');
  el('diagnostic').hidden=false;
  const history=el('history');history.replaceChildren();
  for(const [name,f] of r.route??[]){const node=document.createElement('span');node.textContent=`${time(r.start+f/30)}　${names[name]??name}`;history.append(node);}
  drawTrend(branch);
  const trail=el('trail');trail.replaceChildren();
  const line=text=>{const li=document.createElement('li');li.textContent=text;trail.append(li);};
  if(r.entry?.kind)line(`東への進入：${r.entry.kind==='walk'?'町から歩いて移動':'ルーラ・キメラのつばさ'}`);
  if(r.seed!=null)line(`初期 seed：0x${r.seed.toString(16)}`);
  if(branch.handoff)line(`西の進入時：${branch.handoff.west_entry_count.toLocaleString()} 件`);
  if(branch.requery)line(`西の画面端を再確認：${branch.before_requery} → ${branch.requery.count} 件`);
  if(branch.retrospective?.F05)line(`西の観測とも一致する東の退出時の候補：${branch.retrospective.F05.count} 件`);
  if(r.gaps)line(`欠測 ${r.gaps} 枚`);
  if(r.axis_retry)line('グラフは位置の一部を保留した参考結果');
  selection=shots.filter(s=>s.passage===r.passage);
  el('review').hidden=!selection.length || el('choice').disabled;
  el('scrub').max=Math.max(0,selection.length-1);el('scrub').value=el('scrub').max;
  if(!el('review').hidden)reviewShot();
}
export function resetReview(){
  imageToken++;reports=[];shots=[];selection=[];
  el('choice').replaceChildren();el('choice').disabled=true;
  for(const id of ['reading','verdict','frameTime'])el(id).textContent='';
  for(const id of ['livePreview','review','diagnostic','download','choice'])el(id).hidden=true;
  el('guide').hidden=false;
}
export function report(r){
  reports.push(r);
  const select=el('choice');select.add(new Option(`区間 ${reports.length}　${time(r.start??0)}　${resultText(r).split('：')[0]}`,reports.length-1));
  select.hidden=reports.length<2;select.selectedIndex=reports.length-1;selectPassage();
}
export function finishReview(){el('choice').disabled=false;selectPassage();}
el('choice').onchange=selectPassage;el('scrub').oninput=reviewShot;
