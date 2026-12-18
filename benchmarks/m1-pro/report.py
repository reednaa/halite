"""Summarize saved short trials without running any miners."""
from pathlib import Path
import re
from statistics import median

root = Path(__file__).resolve().parent


def rates(path):
    log = path.read_text()
    assert 'VALID END' in log and 'AC False' not in log, path
    points = {int(k): (int(t), int(n)) for k, t, n in
              re.findall(r'POINT (\d+) (\d+) (\d+)', log)}
    assert set(points) == {0, 10, 20, 30, 60}, path
    points[10] = (0, points[10][1])

    def rate(a, b):
        ns = points[b][0] - points[a][0]
        count = points[b][1] - points[a][1]
        assert ns > 0 and count > 0
        return count * 1000 / ns

    return rate(20, 30), rate(10, 60)


lines = [
    'Rates are in MH/s. The 30-second column shows the median rate over seconds '
    '20–30 after warmup. Each trial column averages the full 60 seconds.',
    '',
    '| Miner | Backend | 30 s | Trial 1 | Trial 2 | Trial 3 | 60 s median [min–max] |',
    '| --- | --- | ---: | ---: | ---: | ---: | ---: |',
]
medians = {}
checkpoints = {}
for mode, label in [('cpu', 'CPU'), ('gpu', 'Metal'), ('both', 'CPU + Metal'), ('opencl', 'OpenCL')]:
    for miner in ['Halite', 'Saltmill', 'Vanity', '1miner']:
        paths = [root / f'{miner.lower()}-{mode}-{i}.log' for i in (1, 2, 3)]
        if not all(p.exists() and 'VALID END' in p.read_text() for p in paths):
            continue
        marks, trials = zip(*(rates(p) for p in paths))
        medians[miner, mode] = median(trials)
        checkpoints[miner, mode] = median(marks)
        values = ' | '.join(f'{v:.2f}' for v in trials)
        lines.append(f'| {miner} | {label} | {median(marks):.2f} | {values} | '
                     f'{median(trials):.2f} [{min(trials):.2f}–{max(trials):.2f}] |')

summary = [
    'Each miner searched for the same CREATE2 prefix `deadbeefcafebabe` on an Apple M1 Pro '
    '(10 CPU cores, 16 GPU cores). Rates are medians of three trials in **MH/s** after a '
    '10-second warmup. The 30 s reading covers seconds 20–30. The 60 s reading averages the entire trial.',
    '',
    '| Miner | CPU 30 s | CPU 60 s | Metal 30 s | Metal 60 s | CPU + Metal 30 s | CPU + Metal 60 s |',
    '| --- | ---: | ---: | ---: | ---: | ---: | ---: |',
]
for miner in ('Halite', 'Saltmill', 'Vanity', '1miner'):
    cells = []
    for mode in ('cpu', 'gpu', 'both'):
        key = (miner, mode)
        if key in medians:
            cells.extend([f'{checkpoints[key]:.2f}', f'{medians[key]:.2f}'])
        else:
            cells.extend(['—' if mode == 'both' and miner in ('Vanity', '1miner') else 'Pending'] * 2)
    summary.append('| ' + ' | '.join([miner, *cells]) + ' |')

summary.extend(['', 'Vanity and 1miner run CPU and GPU searches separately.'])
key = ('1miner', 'opencl')
if key in medians:
    summary[-1] += (f' On OpenCL, 1miner reached {checkpoints[key]:.2f} MH/s at 30 s '
                    f'and averaged {medians[key]:.2f} MH/s over 60 s.')
if len(medians) == 11:
    changes = []
    for miner in ('Halite', 'Saltmill'):
        gain = (medians[miner, 'both'] / medians[miner, 'gpu'] - 1) * 100
        changes.append(f'{gain:+.1f}% for {miner}')
    summary.extend(['', 'Adding ten CPU workers changed the 60-second Metal median by '
                    + ' and '.join(changes) + '.'])

result = '\n'.join(lines) + '\n'
overview = '\n'.join(summary) + '\n'
(root / 'PROGRESS.md').write_text('# Short trials\n\n' + overview + '\n' + result + '\n[Run details](README.md)\n')
repo = root.parents[1]
doc = repo / 'BENCHMARKS.md'
old = doc.read_text()
method = old[old.index('## Software and configurations'):].split('## Results')[0]
doc.write_text('# CREATE2 benchmarks on Apple Silicon\n\n' + overview +
               '\n[Individual trials and ranges](#results) · [Run details and raw logs](benchmarks/m1-pro/README.md)\n\n'
               + method + '## Results\n\n' + result)

if len(medians) == 11:
    readme = repo / 'README.md'
    text = readme.read_text()
    anchor = '### Benchmarked on Apple M1 Pro\n\n'
    start = text.index(anchor) + len(anchor)
    stop = text.index('| Configuration | Specification |', start)
    section = ('#### CREATE2 prefix search\n\n' + overview +
               '\nSee [benchmark inputs, revisions and individual trials](BENCHMARKS.md).\n\n'
               '#### Earlier Halite measurements with the default benchmark input\n\n')
    readme.write_text(text[:start] + section + text[stop:])
