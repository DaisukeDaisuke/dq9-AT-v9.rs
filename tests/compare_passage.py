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
args = p.parse_args()
for name in ('v6', 'rom', 'dev', 'movies'):
    setattr(args, name, getattr(args, name).resolve())
sys.path.insert(0, str(args.v6))
from validation.prism.auto_passage import windows, decode, RUNS

video, = [f for f in args.movies.glob('*.mp4') if f.stem.endswith(f'[{RUNS[args.run]}]')]
east, west = {'SaCQ': (5321, 5338), 'Qi6': (5871, 5888), 'xFM': (5152, 5170)}[args.run]
index = dict(video=video.name, bytes=video.stat().st_size, targets=['F05','F06'],
             visits=[dict(first=east, last=west-3, keys=['F05']), dict(first=west, last=west, keys=['F06'])])
start, stop, anchor = next(windows(index['visits']))
with tempfile.TemporaryDirectory() as folder:
    path = Path(folder)
    (path/'index.json').write_text(json.dumps(index))
    subprocess.run([sys.executable, '-B', '-m', 'validation.prism.auto_passage', args.rom,
                    args.dev/'enc.json', args.dev, video, path/'report.json', '--index', path/'index.json',
                    '--window', str(args.window), '--save-support'], cwd=args.v6, check=True)
    expected = json.loads((path/'report.json').read_text())['passages'][0]
    # Convert the reference BGR24 without a second colour conversion.
    import cv2 as cv
    with tempfile.TemporaryFile() as stream:
        for frame in decode(video, start, stop):
            stream.write(cv.cvtColor(frame, cv.COLOR_BGR2RGBA))
        for exe in [['target/release/examples/passage']] + ([['node','tests/passage.mjs']] if args.wasm else []):
            stream.seek(0)
            out = subprocess.check_output(exe+[args.rom,video.name,str(start),str(anchor),str(args.window)], stdin=stream)
            actual = json.loads(out)
            assert [(k, round(start+f/30,3)) for k,f in actual['route']] == [tuple(r) for r in expected['recognized']]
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
                print(args.run,exe,label or 'strict',a['status'],a.get('current'), 'all cut masks agree',flush=True)
