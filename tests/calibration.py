"""Recompute non-spatial PRISM calibration counts from v6's eight dev files.
Usage: python3 tests/calibration.py DIR > data/prism-counts.json (not needed at runtime).
No images, coordinates, time series, ROM data, labels, or inference results.
"""
import json
from pathlib import Path
import sys
import subprocess
import numpy as np

# validation/prism/README.md dev, not HOLD or a measured AT cut.
dev = {'SaCQ': ('SaCQBpX6PDA', 5320), 'Qi6': ('Qi6UnPUTap8', 5871),
       'D-uw': ('D-uw5B9n3_8', 9027), 'xFM': ('_xFMGe-sMAA', 5152)}
root = Path(sys.argv[1])
counts = {}
for key, (ident, east) in dev.items():
    hist = np.zeros(32768, np.int64)
    for prefix, start, seconds in (('east-', east, 17), ('', east + 17, 22)):
        if '--movies' in sys.argv:
            movie, = [p for p in root.glob('*.mp4') if p.stem.endswith(f'[{ident}]')]
            raw = subprocess.check_output(['ffmpeg', '-v', 'error', '-threads', '2', '-ss', str(start),
                                           '-i', str(movie), '-t', str(seconds), '-an', '-vf',
                                           'crop=960:720:960:0,scale=256:192:flags=area,fps=30',
                                           '-pix_fmt', 'bgr24', '-f', 'rawvideo', '-'])
            data = np.frombuffer(raw, 'uint8')
        else:
            data = np.memmap(root / f'{prefix}{key}.bin', 'uint8', 'r')
        frames = data.reshape(seconds * 30, 192, 256, 3)
        for frame in frames[35:-40:10]:
            bins = (frame.astype(np.uint16) >> 3) @ [1024, 32, 1]
            hist += np.bincount(bins.ravel(), minlength=len(hist))
    assert hist.sum() == 103 * 192 * 256
    counts[key] = hist.tolist()
print(json.dumps(counts, separators=(',', ':')))
