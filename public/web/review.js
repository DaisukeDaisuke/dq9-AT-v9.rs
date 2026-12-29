const el=id=>document.getElementById(id);
const names={M03:'ベクセリア',F05:'東ベクセリア',F06:'西ベクセリア',D04:'ふういんのほこら',D04M01:'ほこら・入口',D04M02:'ほこら・広間',D04M03:'ほこら・地下1階'};
const time=t=>`${Math.floor(t/60)}:${(t%60).toFixed(2).padStart(5,'0')}`;
const frame=document.createElement('canvas');frame.width=512;frame.height=192;
const paint=frame.getContext('2d',{alpha:false});
let shots=[],reports=[],selection=[],imageToken=0;
const species=s=>s.bound.length?'#'+s.bound.join(' / '):'種族未定';
function show(row,image){
  const canvas=el('livePreview'),ctx=canvas.getContext('2d');
  el('guide').hidden=true;canvas.hidden=false;
  ctx.imageSmoothingEnabled=false;ctx.drawImage(image,0,0,1024,384);
  ctx.font='bold 18px system-ui';ctx.lineWidth=3;ctx.strokeStyle='#80f2cf';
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
    const [u,v,w,h]=s.xywh??[s.x-10,s.y-10,20,20];
    ctx.strokeStyle='#ffd486';ctx.strokeRect(512+2*u,2*v,2*w,2*h);
    if(s.xywh){ctx.beginPath();ctx.arc(x,y,4,0,Math.PI*2);ctx.fillStyle='#ffd486';ctx.fill();}
    const label=species(s),width=ctx.measureText(label).width+12;
    const l=Math.max(512,Math.min(1024-width,x-width/2)),t=v>16?2*v-29:2*(v+h)+3;
    ctx.fillStyle='#081520e8';ctx.fillRect(l,t,width,26);ctx.fillStyle='#ffd486';ctx.fillText(label,l+6,t+20);
  }
  el('frameTime').textContent=`${time(row.pts)}　${names[row.map]??row.title??''}`;
  const enemies=row.spots.length?`敵 ${row.spots.length} 体の候補　${row.spots.map(species).join(' ・ ')}`:'';
  el('reading').textContent=row.birthLower==null?enemies:`広間進入後の AT 増加（条件付き下限）+${row.birthLower}　${enemies}`;
}
export function preview(row,pixels,passage,archive){
  paint.putImageData(new ImageData(pixels,512,192),0,0);
  if(!archive){imageToken++;show(row,frame);}
  if(row.spots.length){
    shots.push({row,passage,url:frame.toDataURL('image/jpeg',.86)});
    if(shots.length>2400)shots.shift();
  }
}
function reviewShot(){
  const picked=selection[+el('scrub').value];if(!picked)return;
  const img=new Image(),token=++imageToken;
  img.onload=()=>{if(token===imageToken)show(picked.row,img);};img.src=picked.url;
}
function trend(id,series){
  const canvas=el(id),ctx=canvas.getContext('2d');
  const cuts=series.flatMap(s=>s.cuts);canvas.hidden=!cuts.length;if(!cuts.length)return;
  ctx.clearRect(0,0,900,210);ctx.font='19px system-ui';
  const start=cuts[0][0],duration=Math.max(1,cuts.at(-1)[0]-start);
  const x=f=>100+775*(f-start)/duration;
  const max=Math.max(1,Math.ceil(Math.log10(Math.max(...cuts.map(c=>c[1]),1)+1)));
  const y=n=>174-134*Math.log10(n+1)/max;
  ctx.textAlign='right';
  for(let i=0;i<=max;i++){
    const n=i?10**i:0,top=y(n);ctx.fillStyle='#536575';ctx.fillText(n.toLocaleString(),91,top+6);
    ctx.fillStyle='#d7e0e4';ctx.fillRect(100,top,775,1);
  }
  ctx.textAlign='left';ctx.lineWidth=3;
  for(const {color,label,cuts} of series){
    if(!cuts.length)continue;
    ctx.fillStyle=ctx.strokeStyle=color;ctx.fillText(label+'の候補数',Math.min(760,x(cuts[0][0])),22);
    ctx.beginPath();for(const [f,n] of cuts)ctx.lineTo(x(f),y(n));ctx.stroke();
    for(const [f,n,labelled] of cuts){
      if(!labelled && f!==cuts.at(-1)[0])continue;
      ctx.fillStyle=n?(labelled?'#a35a00':color):'#ad392a';
      ctx.beginPath();ctx.arc(x(f),y(n),6,0,2*Math.PI);ctx.fill();
    }
  }
  ctx.fillStyle='#536575';ctx.fillText('最初の観測',100,202);ctx.fillText('最終観測',785,202);
}
const advice={
  no_passage_window:'町を出る前から西の通過までを含む録画を選んでください。',
  missing_seed:'このプレイの初期 seed を入力して、もう一度解析してください。',
  unconfirmed_east_entry:'町を出る前、またはルーラの行き先を選ぶ前から解析してください。',
  missing_video_tail:'西に入ってから18秒以上続く録画を選んでください。',
  capture_cadence:'欠測があります。同じ場面の録画で再確認してください。',
  no_rom_pin:'左側に上画面全体が入るように調整してください。',
  sighting_outside_motion:'敵の見える区間を振り返ってください。',
  ambiguous_reentry:'東から西への移動を1回だけ含む録画を選んでください。',
  missing_hall_transfer:'広間まで続く映像を選んでください。',
  no_repeated_hall_match:'広間で敵が続けて映る区間を選んでください。',
  capture_queue:'AT 照合に遅れが出ました。録画で再確認してください。',
  image_memory_budget:'出現時刻用の画像を保持できませんでした。',
  missing_battle_support:'戦闘前の AT 候補が得られませんでした。',
  missing_return_pin:'復帰後の主人公の位置を確認できませんでした。',
  missing_return_movement:'復帰後の移動を確認できませんでした。',
  branch_budget:'候補の分岐数が処理上限を超えました。',
  route_feedback_budget:'経路の再照合が処理上限を超えました。',
  mask_memory_budget:'照合に使うメモリの上限を超えました。',
  interrupted_return:'復帰後の照合が途中で中断されました。',
};
function resultText(r,place=''){
  if(r.status==='SUPPORTED')return `候補 ${r.count.toLocaleString()} 件`+(r.count<=12?'：'+r.current.join('、'):'');
  if(r.status==='CONTRADICTION')return `${names[r.failed]??(place||'この区間')}で一致する候補なし`;
  return `判定保留　${advice[r.reason]??(place?'ほこらに入る前後の場面を確認してください。':'東から西へ移動する場面を確認してください。')}`;
}
const modes={online:'逐次照合 · 戦闘まで',tracked:'敵を追う · 毎秒10枚',dense:'敵を追う · 毎秒30枚',control:'各種族の初見のみ',label_probe:'参考 · 種族1件を保留',pulse:'参考 · 出現時刻で絞る'};
function drawSignals(h,start){
  const area=el('signals');area.replaceChildren();
  const signals=Object.values(h.pulse?.evidence??{}).flatMap(p=>Object.values(p.signals));
  el('hallPulse').textContent=signals.length?'出現前後の色の変化':'';
  for(const hit of signals){
    const figure=document.createElement('figure'),caption=document.createElement('figcaption');
    caption.textContent=`${time(start+hit.t/30)}　位置 ${hit.xy.join('、')}`;
    const chart=document.createElement('canvas');chart.width=360;chart.height=90;
    const ctx=chart.getContext('2d'),lo=Math.min(...hit.wave),span=Math.max(1,Math.max(...hit.wave)-lo);
    ctx.fillStyle='#fff0cf';ctx.fillRect(70,2,12,86);ctx.strokeStyle='#006b5d';ctx.lineWidth=4;
    ctx.beginPath();hit.wave.forEach((v,i)=>ctx.lineTo(10+i*22,80-70*(v-lo)/span));ctx.stroke();
    figure.append(chart,caption);area.append(figure);
  }
  const windows=Object.values(h.pulse?.evidence??{}).filter(p=>p.status==='candidate');
  if(windows.length)el('hallPulse').textContent='出現の目安：'+windows.map(p=>p.window.map(f=>time(start+f/30)).join('〜')).join('、');
}
function stepButton(cut,text){
  const button=document.createElement('button');button.textContent=text;
  if(cut.count===0)button.dataset.conflict='';
  const index=el('choice').disabled?-1:selection.findIndex(s=>s.row.f===cut.f);
  button.disabled=index<0;
  button.onclick=()=>{el('scrub').value=index;reviewShot();el('stage').scrollIntoView({block:'center'});};
  return button;
}
function drawHall(){
  const r=reports[+el('choice').value],branch=r.axis_retry??r,h=branch.hall;
  const mode=el('hallMode').value,t=mode==='control'?h:h[mode];
  el('hallTitle').textContent=h.stop?.kind==='battle'||r.returns?.length?'広間での AT 候補（戦闘前）':'広間での AT 候補';
  const notes=[];
  if(r.axis_retry)notes.push('参考：東の位置の一部を保留');
  if(h.conditional_pause)notes.push('地図のない間は進行停止と仮定');
  if(mode==='online' && t.withheld)notes.push(`参考：一致しない観測を ${t.withheld} 時点で保留。厳密な結果は「敵を追う」で確認`);
  if(h.stop?.kind==='battle')notes.push(`${time(r.start+h.stop.f/30)} 戦闘開始（この欄は戦闘前まで）`);
  if(mode==='label_probe')notes.push(`参考：${time(r.start+t.withheld_at/30)} の種族 #${t.observed} を保留`);
  if(mode==='pulse')notes.push('参考：映像から推定した出現時刻を使用');
  el('hallNote').textContent=notes.join(' ／ ');
  el('hallEntry').textContent=h.entry?`広間に入った時点：${h.entry.count} 件`+(h.entry.count<=8?'（'+h.entry.values.join('、')+'）':''):'';
  const cuts=t.cuts??[],end=cuts.at(-1);
  const point=(t.failed_at??end?.f)!=null?`${time(r.start+(t.failed_at??end.f)/30)}　`:'';
  const floor=mode==='online' && t.min_at!=null && t.status==='SUPPORTED'?`モデル内 AT 下限 ${t.min_at.toLocaleString()}　` : '';
  el('hallVerdict').textContent=point+floor+resultText(t,'広間');
  el('hallAt').hidden=!(t.current?.length>12);el('hallAt').open=false;
  el('hallAt').querySelector('p').textContent=t.current?.join('、')??'';
  trend('hallPlot',[{color:'#006b5d',label:'広間',cuts:cuts.map(c=>[c.f,c.count,c.labels?.length||c.species?.length])}]);
  const retro=t.status==='SUPPORTED' && end?.retrospective?.west_cut;
  el('hallDelta').textContent=retro?`この観測とも一致する西の18秒時点の候補：${branch.count} → ${retro.count} 件`+(retro.count<=8?'（'+retro.values.join('、')+'）':''):'';
  const steps=el('hallSteps');steps.replaceChildren();
  for(const cut of cuts){
    const observations=cut.labels?.map(a=>a.observed)??cut.species??[];
    const held=cut.held?.map(k=>({position:'位置',association:'対応',label:'種族'}[k])).join('・');
    if(!observations.length && cut.count && !held)continue;
    const before=cut.before_label==null?'':`${cut.before_label} → `;
    const button=stepButton(cut,`${time(r.start+cut.f/30)}　${observations.length?'#'+observations.join(' / '):'位置'}　${before}${cut.count} 件`);
    if(held){button.textContent+=`（${held}保留）`;button.dataset.conflict='';}
    steps.append(button);
  }
  const compare=el('hallCompare');compare.textContent='';
  if(t.failed_stage==='label' && end?.labels.length===1){
    const [{observed,predicted}]=end.labels;
    compare.textContent=`映像の種族：#${observed}　位置に合う種族：${Object.keys(predicted).map(k=>'#'+k).join('、')||'なし'}`;
  }
  if(steps.querySelector('button:enabled'))compare.textContent+=' 時刻を選ぶと、その場面を見返せます。';
  drawSignals(h,r.start);
}
const returnStatus={WAITING:'観測待ち',RUNNING:'照合中',SUPPORTED:'条件内で一致',CONTRADICTION:'条件内で一致する候補なし',UNRESOLVED:'判定保留'};
function drawReturns(r){
  const list=el('returnList'),passage=el('choice').value;
  const expanded=list.dataset.passage===passage?Array.from(list.children,item=>item.querySelector('details')?.open):[];
  list.replaceChildren();list.dataset.passage=passage;
  el('returns').hidden=!r.returns?.length;
  if(!r.returns?.length)return;
  for(const [i,t] of r.returns.entries()){
    const item=document.createElement('div');list.append(item);
    function add(tag,text,style=''){
      const node=document.createElement(tag);node.textContent=text;node.className=style;item.append(node);return node;
    }
    const heading=[`戦闘復帰 ${i+1} 回目`];
    if(t.contact!=null)heading.push(`接触 ${time(t.contact)}`);
    if(t.returned!=null)heading.push(`復帰 ${time(t.returned)}`);
    if(t.gap!=null)heading.push(`総消費の上限 ${t.gap}`);
    add('h3',heading.join('　'));
    if(r.axis_retry)add('p','参考：東の位置の一部を保留','note');
    if(t.source==='online')add('p','参考：初戦前の追跡が不成立のため逐次照合を使用。一致しない観測を保留した可能性があります。','note');
    if(t.conditional_pause)add('p','地図が消えた間は進行停止と仮定','note');
    const counts=[];
    if(t.parents!=null)counts.push(`戦闘前${t.source==='tracked'?'（敵を追う）':''} ${t.parents.toLocaleString()} 件`);
    if(t.entry!=null)counts.push(`復帰後の位置を初めて確認した時点 ${t.entry.toLocaleString()} 件`);
    if(counts.length)add('p',counts.join(' ／ '),'dim');
    const status=[returnStatus[t.status]??'判定保留'];
    if(t.through!=null)status.push(`${time(t.through)} 時点`);
    if(t.count!=null)status.push(`AT 候補 ${t.count.toLocaleString()} 件`);
    add('strong',status.join('　'));
    if(t.reason)add('p',advice[t.reason]??t.reason,'note');
    if(t.lastSupported)add('p',`直前の成立結果（${time(t.lastSupported.through)} 時点）：${t.lastSupported.count.toLocaleString()} 件。現在の候補ではありません。`,'note');
    const values=(t.lastSupported??t).current;
    if(values?.length>12){
      const details=add('details',''),summary=document.createElement('summary');
      details.open=!!expanded[i];summary.textContent=t.lastSupported?'直前の AT 候補を見る':'AT 候補をすべて見る';details.append(summary,values.join('、'));
    }else if(values?.length)add('p',`AT：${values.join('、')}`);
    const remaining=[];
    if(t.return_count!=null)remaining.push(`復帰時に遡って残る候補 ${t.return_count.toLocaleString()} 件`);
    if(t.delta_count!=null)remaining.push(`残る総差 ${t.delta_count.toLocaleString()} 件`);
    if(remaining.length)add('p',remaining.join(' ／ '));
    if(!t.cuts?.length)continue;
    const steps=add('div','','steps');
    for(const cut of t.cuts){
      const point=cut.through??(r.start+cut.f/30);
      const labels=cut.labels?.map(a=>a.observed)??[];
      const count=cut.count==null?'':`　${cut.count.toLocaleString()} 件`;
      const trigger=cut.seen!=null?`#${cut.seen} 確認`:labels.length?'#'+labels.join(' / '):'位置';
      steps.append(stepButton(cut,`${time(point)}　${trigger}${count}`));
    }
    if(steps.querySelector('button:enabled'))add('small','時刻を選ぶと、その場面を見返せます。');
  }
}
function selectPassage(){
  const r=reports[+el('choice').value];if(!r)return;
  const branch=r.axis_retry??r;
  el('verdict').textContent=resultText(r)+(r.axis_retry?'\n位置の一部を保留した参考結果：'+resultText(branch):'');
  el('diagnostic').hidden=false;
  const history=el('history');history.replaceChildren();
  for(const [name,f] of [...r.route??[],...branch.hall?.route??[]]){
    const node=document.createElement('span');node.textContent=`${time(r.start+f/30)}　${names[name]??name}`;history.append(node);
  }
  const legs=[{cuts:branch.F05?.cuts??[],label:'東',color:'#006b5d'},{cuts:branch.F06?.cuts??[],label:'西',color:'#965600'}];
  trend('chart',legs);
  el('trend').textContent=legs.filter(l=>l.cuts.length).map(({label,cuts})=>`${label} ${cuts[0][1].toLocaleString()} → ${cuts.at(-1)[1].toLocaleString()} 件`).join('　／　');
  const trail=el('trail');trail.replaceChildren();
  const line=text=>{const li=document.createElement('li');li.textContent=text;trail.append(li);};
  if(r.entry?.kind)line(`東への進入：${r.entry.kind==='walk'?'町から歩いて移動':'ルーラ・キメラのつばさ'}`);
  if(r.seed!=null)line(`初期 seed：0x${r.seed.toString(16)}`);
  if(branch.handoff)line(`西の進入時：${branch.handoff.west_entry_count.toLocaleString()} 件`);
  if(branch.requery)line(`西の画面端を再確認：${branch.before_requery} → ${branch.requery.count} 件`);
  if(branch.retrospective?.F05)line(`西の観測とも一致する東の退出時の候補：${branch.retrospective.F05.count} 件`);
  if(r.gaps)line(`欠測 ${r.gaps} 枚`);
  if(r.axis_retry)line('グラフは位置の一部を保留した参考結果');
  if(r.hallGaps)line(`ほこらでの欠測 ${r.hallGaps} 枚`);
  const rooms=r.observation?.rooms??[];
  if(rooms.length){
    line(`広間の観測：${time(rooms[0].first)} 〜 ${time(rooms.at(-1).last)}　連続区間 ${rooms.length} 件`);
    const floor=r.observation.floor;
    if(floor){
      line(`広間進入後の AT 増加：少なくとも +${floor.lower}（通常敵の認識と戦闘復帰時の初期化が正しい場合。戦闘中の消費は不明）`);
      for(const e of floor.events)if(e.kind==='battle')line(`${time(e.contact)} 戦闘前まで +${e.gain}（累計 +${e.lower}）`);
    }
  }
  if(r.observation?.exit)line(`退出：${time(r.observation.exit.pts)}　${r.observation.exit.title}`);
  selection=shots.filter(s=>s.passage===r.passage).sort((a,b)=>a.row.pts-b.row.pts);
  el('review').hidden=!selection.length || el('choice').disabled;
  el('scrub').max=Math.max(0,selection.length-1);el('scrub').value=el('scrub').max;
  if(!el('review').hidden)reviewShot();
  const h=branch.hall;
  el('hall').hidden=!h;
  if(h){
    const menu=el('hallMode');menu.replaceChildren();
    for(const [key,title] of Object.entries(modes)){
      if(key==='control'?h.status: (h[key] && h[key].status!=='NO_EVIDENCE'))menu.add(new Option(title,key));
    }
    menu.hidden=menu.options.length===1;drawHall();
  }
  drawReturns(r);
}
export function resetReview(){
  imageToken++;reports=[];shots=[];selection=[];
  el('choice').replaceChildren();el('choice').disabled=true;
  el('returnList').replaceChildren();
  for(const id of ['reading','verdict','frameTime'])el(id).textContent='';
  for(const id of ['livePreview','review','diagnostic','download','choice','hall','returns'])el(id).hidden=true;
  el('guide').hidden=false;
}
export function report(r){
  const i=(r.passage??1)-1;
  reports[i]=r;
  const select=el('choice');
  select.options[i]=new Option(`区間 ${i+1}　${time(r.start??0)}　${resultText(r).split('：')[0]}`,i);
  select.hidden=reports.length<2;select.selectedIndex=i;selectPassage();
}
export function finishReview(){el('choice').disabled=false;selectPassage();}
el('choice').onchange=selectPassage;el('scrub').oninput=reviewShot;el('hallMode').onchange=drawHall;
