"""Compare v6 hybrid auto_passage with native and/or web Wasm, same pixels.
No RAM, state files, AT oracle or review patches. Clips below are test inputs only.
"""
import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile

p = argparse.ArgumentParser(description=__doc__)
for name in ('v6', 'rom', 'dev', 'movies'):
    p.add_argument(name, type=Path)
p.add_argument('--run', choices=['SaCQ', 'Qi6', 'xFM'], default='SaCQ')
p.add_argument('--window', type=int, default=60000)
p.add_argument('--wasm', action='store_true')
p.add_argument('--hall-bank', type=Path, help='ROM recognition bank for the Python reference only')
p.add_argument('--visit', type=int, help='1-based window from a fresh title scan instead of the published comparison clip')
p.add_argument('--horizon', type=int, help='optional 30 Hz hall endpoint, multiple of 3')
args = p.parse_args()
for name in ('v6', 'rom', 'dev', 'movies'):
    setattr(args, name, getattr(args, name).resolve())
sys.path.insert(0, str(args.v6))
from validation.prism.auto_passage import windows, decoder, RUNS, shrine_visit
from validation.prism.map_index import index as scan
import numpy as np

video, = [f for f in args.movies.glob('*.mp4') if f.stem.endswith(f'[{RUNS[args.run]}]')]
east, west = {'SaCQ': (5321, 5338), 'Qi6': (5871, 5888), 'xFM': (5152, 5170)}[args.run]
index = dict(video=video.name, bytes=video.stat().st_size, targets=['F05','F06'],
             visits=[dict(first=east, last=west-3, keys=['F05']), dict(first=west, last=west, keys=['F06'])])
visit = 'auto'
if args.visit is not None:
    assert args.visit > 0
    index = scan(args.rom, video, ['F05','F06','D04','D04M01','D04M02'])
    pairs = [(a,b) for a,b in zip(index['visits'],index['visits'][1:]) if list(windows([a,b]))]
    pair = pairs[args.visit-1]
    visit = shrine_visit('auto',args.visit-1,index['visits'],pair[1]['first'])
    index['visits'] = list(pair)
start, stop, anchor = next(windows(index['visits']))
extra,options = [],[]
if args.hall_bank:
    extra = ['--hall-bank',args.hall_bank.resolve(),'--shrine-visit',visit]
    options = [visit]
    if args.horizon:
        extra += ['--hall-horizon',str(args.horizon)]
        options += [str(args.horizon)]
print('clip',start,stop,anchor,visit,flush=True)
with tempfile.TemporaryDirectory() as folder:
    path = Path(folder)
    (path/'index.json').write_text(json.dumps(index))
    subprocess.run([sys.executable, '-B', '-m', 'validation.prism.auto_passage', args.rom,
                    args.dev/'enc.json', args.dev, video, path/'report.json', '--index', path/'index.json',
                    '--window', str(args.window), '--save-support',*extra], cwd=args.v6, check=True)
    expected = json.loads((path/'report.json').read_text())['passages'][0]
    # Convert the reference BGR24 without a second colour conversion.
    import cv2 as cv
    for exe in [['target/release/examples/passage']] + ([['node','tests/passage.mjs']] if args.wasm else []):
        # Decode from the movie on each run. Neither the expected masks nor
        # the time when the reference stopped are inputs to either engine.
        with tempfile.TemporaryFile() as stream:
            with subprocess.Popen(decoder(video,start,stop+(96 if extra else 0)),stdout=subprocess.PIPE) as proc:
                while raw := proc.stdout.read(192*512*3):
                    frame=np.frombuffer(raw,np.uint8).reshape(192,512,3)
                    stream.write(cv.cvtColor(frame,cv.COLOR_BGR2RGBA))
                assert proc.wait()==0
            stream.seek(0)
            out = subprocess.check_output(exe+[args.rom,video.name,str(start),str(anchor),str(args.window),*options], stdin=stream)
            actual = json.loads(out)
            # v6's batched title scan may already see D04 after the west
            # endpoint. In streaming mode it belongs to the hall report.
            recognized = [tuple(r) for r in expected['recognized']]
            west_route = [(k,round(start+f/30,3)) for k,f in actual['route']]
            assert west_route == [r for r in recognized if r[1] <= round(start+(actual['frames']-1)/30,3)], (west_route,recognized)
            if extra and len(recognized)>len(west_route):
                continuation=actual.get('axis_retry',actual)['hall']['route']
                assert recognized[len(west_route):]==[(k,round(start+f/30,3)) for k,f in continuation[:len(recognized)-len(west_route)]]
            assert actual['entry']['kind'] == expected['entry']['kind']
            for label in (None, 'axis_retry'):
                if label and label not in expected:
                    assert label not in actual
                    continue
                a, b = (actual[label], expected[label]) if label else (actual, expected)
                for key in ('status','failed','failed_stage','measurements','current','count','retrospective','handoff','before_requery'):
                    assert a.get(key)==b.get(key), (label,key,a.get(key),b.get(key))
                for name in ('F05','F06'):
                    if name not in b:
                        continue
                    assert a[name]['cuts']==b[name]['cuts'], (label,name,'counts')
                    for i,(x,y) in enumerate(zip(a[name]['cut_support'], b[name]['cut_support'], strict=True)):
                        assert int(x,16)==int(y,16), (label,name,i,'support')
                if 'requery' in b:
                    ra, rb = a['requery'], b['requery']
                    for key in ('removed','marginal_upper','patterns','split_count','count'):
                        assert ra[key]==rb[key], (label,key,ra[key],rb[key])
                    for x,y in zip(ra['probes'],rb['probes'],strict=True):
                        for key in ('track','f','axis','if_measured'):
                            assert x[key]==y[key], (x,y)
                        for key in ('earlier','later'):
                            assert (x['image'] or {}).get(key)==(y['image'] or {}).get(key), (x,y)
                        for key in ('node','f','separated'):
                            assert x.get('target',{}).get(key)==y.get('target',{}).get(key),(x,y)
                print(args.run,exe,label or 'strict',a['status'],a.get('count'), 'all cut masks agree',flush=True)
                if extra:
                    h, ref = a.get('hall',{}),b.get('hall',{})
                    # Includes positions, label evidence, pulse waveforms, ATs,
                    # all three projections, lane IDs and load widths per cut.
                    assert h==ref, (label, 'hall', [k for k in set(h)|set(ref) if h.get(k)!=ref.get(k)],h.get('reason'))
                    if h:
                        print('hall',h.get('route'),h.get('reason'),[(k,h[k]['status'],h[k].get('count')) for k in ('tracked','dense','label_probe','pulse') if k in h],flush=True)
