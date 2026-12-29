"""Optional differential test. Use the original v6 environment, not a runtime dependency.
Usage: python tests/compare_v6.py ../dq9-AT-v6/dq9-at-engine /path/to/jpn.nds
"""
import json
from pathlib import Path
from random import Random
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
V6, ROM = map(Path, sys.argv[1:3])
sys.path.insert(0, str(V6.resolve()))
from dataclasses import asdict, replace
from consumers import ordinary_profiles
from field_slide import Slide, read_offsets
from live import Online
from map_load import Atlas
from micro_slide import MicroSlide, Observation, Segment, by_lane
from pickup_timer import quiet_window
from player.approach import route
from player.movement import Motion
from player.pin_motion import infer
from player.map_cues import Cue
from validation.prism.pin_passage import ticks as pin_ticks
from reaction import load_behaviours
from rom.rom_assets import Assets
from route_floor import analyze
from run import resources, solve, warp_traces
from shrine import Tape, numbers
from tests.test_field import GROUP12, RULES, NODES, P, Q, WEST, NORTH, step
from validation.prism.route_chain import compare_tracks
from field import Field
from field_slide import Support
import numpy as np


def example(name):
    return json.loads((ROOT / 'examples' / (name + '.json')).read_text())


proc = subprocess.Popen([ROOT / 'target/release/dq9-at', ROM], stdin=subprocess.PIPE,
                        stdout=subprocess.PIPE, text=True)


def query(v):
    print(json.dumps(v), file=proc.stdin, flush=True)
    return json.loads(proc.stdout.readline())


def equal(a, b, name):
    b = json.loads(json.dumps(b))
    if a != b:
        if isinstance(a,dict) and isinstance(b,dict) and a.keys()==b.keys():
            for key in a:
                if a[key]!=b[key]: equal(a[key],b[key],(name,key))
        if isinstance(a,list) and isinstance(b,list) and len(a)==len(b):
            for i,(x,y) in enumerate(zip(a,b)):
                if x!=y: equal(x,y,(name,i))
        raise AssertionError((name, str(a)[:200], str(b)[:200]))


def basic():
    src = {p.name: p.read_bytes() for p in (V6 / 'docs').glob('*')
           if p.name[:2].isdigit() and 32 <= int(p.name[:2]) <= 44}
    assert src == {p.name: p.read_bytes() for p in (ROOT / 'docs').glob('*.md')
                   if p.name[:2].isdigit() and 32 <= int(p.name[:2]) <= 44}
    cfg = example('conditional')
    maps = resources(ROM, [20001, 7402])
    for blocked in (None, 0, 4):
        if blocked is not None:
            cfg['warp_search']['blocked_updates'] = blocked
        equal(query(cfg), solve(cfg, maps, warp_traces(ROM, cfg['warp_search'])), 'conditional')
    evidence = example('route-evidence')
    for loads, atlas in ((False, None), (True, None), (False, Atlas())):
        equal(query(dict(evidence, op='route_floor', loads=loads, atlas_loads=bool(atlas))),
              analyze(ROM, evidence, loads, atlas=atlas), 'route_floor')
    timer = example('pickup-timer')
    window = quiet_window(ordinary_profiles(ROM, 0), timer)
    equal(query(dict(timer, op='pickup_timer')), dict(status='excluded', **asdict(window),
          safe_for_ms=window.safe_for_ms), 'pickup timer')
    steps = example('shrine-loads')
    equal(query(dict(op='load_route', steps=steps)), Atlas().route(steps), 'atlas')
    print('OK:', len(src), 'original documents, warp order, floors, timer, atlas')


def slides():
    rng = Random(937)
    for i in range(48):
        cfg = example('micro')
        cfg['zone']['groups'].append(dict(GROUP12, id=13, delay=2))
        clock = rng.choice((0, 800, 950))
        mask = rng.getrandbits(50)
        cfg.update(cap=512, origins={'x': dict(entries=list(numbers(mask)), clock=clock)})
        query(cfg)
        model = Slide(Tape(1, 512), NODES, cfg['zone']['groups'], RULES)
        dag = MicroSlide(model, {'x': (mask, clock)})
        steps = [replace(step(t, rng.choice((NORTH, WEST, (Q,0,0)))),
                         pickup=(0,2) if t in (1,21,39) else (0,), register=t%11 != 2)
                 for t in range(1, 125)]
        split = rng.randrange(1, 48)
        obs = Observation(1, (rng.choice((1,56)),), rng.choice(((-9*Q,-7*Q,-6*Q,-4*Q),
                                                              (-5*Q,-4*Q,2*Q,4*Q))))
        for start, end, frames in ((0,split,[()]), (split,48,[(obs,)]), (48,124,[()])):
            seg = Segment(tuple(steps[start:end]), P)
            expected = dag.update(end/20, {'x':seg}, frames)
            actual = query(dict(op='update', pts=end/20, segments={'x':asdict(seg)},
                                frames=[[asdict(o) for o in frame] for frame in frames]))
            equal(actual, expected, ('decision', i, end))
            cuts = [{k:list(numbers(v)) for k,v in by_lane(c).items()} for c in dag.feedback()]
            equal(query(dict(op='feedback')), cuts, ('feedback', i, end))
            if not dag.bits:
                break
    print('OK: 48 clocked, delayed and reconverging DAG cases')


def hall_test():
    cfg = example('micro')
    cfg.update(origins={'0':dict(entry_window=[1,39])},cap=256)
    query(cfg)
    slide = Slide(Tape(1,256), NODES, [GROUP12], RULES)
    root = {0:{Field():Support((1<<40)-2)}}
    ticks = {i:replace(step(i, WEST if i<=20 else NORTH), pts=i,
             generate=i<=26 or 227<=i<=240, move=i<=26 or 227<=i<=240,
             pickup=(2,) if i==249 else (0,)) for i in range(1,250)}
    for a,b in [(56,56),(99,56),(99,99)]:
        samples = {f:[dict(foot=[36,110],species=a)] for f in (20,23,26)}
        samples.update({f:[dict(foot=[94,110],species=b)] for f in (240,243,246)})
        expected = {}
        compare_tracks(expected,slide,root,{0:ticks},samples,{26:[]},0,0,
                       np.empty((250,0,0)),0,249)
        actual = query(dict(op='hall_tracks',ticks={'0':list(map(asdict,ticks.values()))},
                            samples=samples,checkpoints=[26,249]))
        for key in ('tracked','label_probe'):
            equal(actual.get(key),expected.get(key),('hall',a,b,key))
    print('OK: strict hall tracks, single-label probe, persistent contradiction')


def live():
    cfg = example('clocked')
    cfg['clocked']['sweep']['timer'] = example('pickup-timer')
    cfg['clocked'].update(phases=[0],cue_offsets=[0],foot_margin=20*Q,
                          profiles=[dict(true_ms=33,ticks=2)])
    cfg['clocked']['start_ms'] = dict(F05=[0,100], F06=[0,100])
    maps = resources(ROM, [20005,20006,7402])
    assets = Assets(ROM)
    # Mix pad/touch blocks, one suspended update and the 3-member follower trail.
    cues = [Cue(i, (30-i//6,64-i//10), None, None if i<22 else 19302) for i in range(48)]
    entry = next(e for e in assets.entries['F06'] if e['source']=='F05')
    paths, stats = infer(cues, entry, assets.configs['F06']['scale'], assets,
                         biases=[-32,0,32], width=3, beam=10, cadence={14:0,25:3})
    proposals=query(dict(op='pin_paths',map='F06',cues=list(map(asdict,cues)),
                         biases=[-32,0,32], width=3, beam=10, cadence={14:0,25:3},party_size=3))
    equal(proposals['stats'],stats,'pin pruning')
    model=Slide(Tape(1,512),*maps[20006],load_behaviours(ROM),motion=Motion(assets))
    for path,p in zip(paths,proposals['paths'],strict=True):
        equal(p['commands'],path.commands,'pin commands')
        seq=pin_ticks(model,path,entry,None,party_size=3,cadence={14:0,25:3})
        equal(p['ticks'],[asdict(t) for t in seq.values()],'pin ticks')
    print('OK: mixed pin controls and party trail')
    online = Online(maps,cfg,load_behaviours(ROM),motion=Motion(assets),
                    entries=route(ROM,assets),profiles=ordinary_profiles(ROM,0))
    query(dict(op='online',config=cfg))
    count = 0
    for i in range(900):
        now = i / 60
        name = 'F05' if i<450 else 'F06'
        target = 19302 if i<450 else 12868
        online.clocked.cue(now, target)
        objects = []
        if i in (240,420,690,870):
            # Synthetic, broad image-only probes. Neither side is supplied a true AT.
            objects = [dict(foot=[128,110],samples=2,species=51,track=i)]
        expected = online.observe(name, now, None, objects)
        actual = query(dict(op='observe',pts=now,map=name,cues=[[now,target]],objects=objects))
        if expected and expected['status']=='conditional':
            count += 1
            # BTreeMap and Python dict can pick different first witnesses. Check
            # every returned read jointly against the original graph at that A.
            witnesses = actual.pop('witnesses')
            equal([w['A'] for w in witnesses],[w['A'] for w in expected.pop('witnesses')], 'extrema')
            for w in witnesses:
                ages = (w['Y'], *(x['d'] for x in w['matched']))
                assert w['A'] == w['Z'] + w['Y']
                assert all(x['d']==w['A']-x['B'] for x in w['matched'])
                assert any(read_offsets(n,tuple(next(x.born for x in f.actors if t in x.tracks)
                               for t in actual['tracks']),include_entry=True).get(ages,0) >> w['A'] & 1
                           for l in online.clocked.lanes if asdict(l.walk.path)==w['path']
                           for f,n in l.rows.items()), w
        equal(actual,expected,('clocked',i))
        if online.blocked:
            break
    assert count >= 2 and i >= 690, (count, i, expected)
    print('OK: clocked approach through sample',i,'conditional cuts',count)


def vision(video, bank):
    from live import Route, Tracks, Configurations, encounter_species, load_font
    from player.approach import direction
    from monster_match import load_matcher
    assert video.stem.endswith('[SaCQBpX6PDA]')
    pts = [5331.567,5350,5368,5380.1,5382.7,5390]
    reader = Route(Assets(ROM),load_font(ROM))
    matcher = load_matcher(bank)
    allowed = encounter_species(resources(ROM,[20005,20006,7402]))
    tracks, configs, previous = Tracks(.50), Configurations(), None
    frames = bytearray()
    expected = []
    for t in pts:
        raw = subprocess.check_output(['ffmpeg','-v','error','-ss',str(t),'-i',str(video),
            '-frames:v','1','-an','-vf','crop=1920:720:0:0,scale=512:192:flags=area',
            '-pix_fmt','rgba','-f','rawvideo','-'])
        frames.extend(raw)
        im = np.frombuffer(raw,np.uint8).reshape(192,512,4)[:,:,2::-1].copy()
        top, bottom = im[:,:256], im[:,256:]
        name, marker = reader.locate(top,bottom,right_edge=(242,250))
        if previous != name:
            tracks.active.clear()
            previous = name
        objects = matcher.locate(bottom,allowed[name]) if name in allowed else []
        tracks.assign(t,objects)
        configs.mark(t,tracks.active,objects,marker is not None or name=='D04M02')
        expected.append(dict(pts=t,map=name,map_text=reader.title,player_xz=marker,
            objects=objects,target=direction(bottom),certified=False,at=None,shrine=None,
            shrine_sightings=[o['track'] for o in objects if o.get('new_configuration')]
                             if name=='D04M02' else []))
    stdout = subprocess.check_output(['node',ROOT/'tests/frames.mjs',ROM,*map(str,pts)],input=frames)
    equal(list(map(json.loads,stdout.splitlines())), expected, 'Wasm video')
    print('OK: 6 original video frames vs Wasm, including both same-title rooms')


try:
    basic()
    slides()
    hall_test()
    live()
    if len(sys.argv) > 3:
        vision(Path(sys.argv[3]),Path(sys.argv[4]))
finally:
    proc.stdin.close()
    proc.wait()
