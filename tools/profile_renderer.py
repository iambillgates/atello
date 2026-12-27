"""Run release stage timings on a disposable source copy. See benches/README.md."""
import argparse
import csv
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def instrument(source, skip_shading):
    def insert(marker, code, after=False):
        nonlocal source
        assert source.count(marker) == 1, marker
        source = source.replace(marker, marker + '\n' + code if after else code + '\n' + marker)

    start = 'let timer = std::time::Instant::now();'

    def stop(stage):
        return 'eprintln!("STAGE,' + stage + ',{:.6}", timer.elapsed().as_secs_f64()*1000.0);'

    def measure_line(marker, name):
        pos = source.index(marker)
        line = source[pos:source.index(';', pos)+1]
        insert(line, start)
        insert(line, stop(name), True)

    measure_line('let textures = build_tex_cache(', 'textures')
    insert('let baked;', start)
    insert('let w = width as usize;', stop('bake'))
    measure_line('let shadow = ShadowMap::build(', 'shadow')
    insert('// Project every exported vertex', start)
    insert('    }\n\n    Ok((pixels, w, h))', stop('camera'))
    insert('let (w, h) = (width as usize, height as usize);', start)
    insert('return encode_png(&out, width, height);', stop('downsample'))
    insert('let mut out = Vec::new();', start)
    insert('    Ok(out)\n}', stop('png'))

    if skip_shading and 'struct Scratch {' in source:
        lo = source.index('// Only the final visible fragment')
        hi = source.index('\n            },\n        );', lo)
        source = source[:lo] + 'std::hint::black_box(&*scratch);' + source[hi:]
    elif skip_shading:
        # Save depth after coverage + alpha testing, exactly as in a normal run.
        lo = source.index('let texel = tex.map(')
        hi = source.index('pixels[o + 2] = rgb[2];', lo) + len('pixels[o + 2] = rgb[2];')
        source = source[:lo] + 'depth[idx] = d;' + source[hi:]
        insert(stop('camera'), 'std::hint::black_box(&depth);')
    return source


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    parser.add_argument('--source', type=Path, default=ROOT/'src/render.rs')
    parser.add_argument('--runs', type=int, default=7)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp, args.output.open('w') as output:
        dst = Path(tmp)
        for f in ('Cargo.toml', 'Cargo.lock'):
            shutil.copy(ROOT/f, dst)
        for folder in ('src', 'benches'):
            shutil.copytree(ROOT/folder, dst/folder)
        writer = csv.writer(output, lineterminator='\n')
        writer.writerow(['mode', 'scene', 'run', 'stage', 'ms'])
        for skip in (False, True):
            (dst/'src/render.rs').write_text(instrument(args.source.read_text(), skip))
            result = subprocess.run(
                ['cargo', 'bench', '--locked', '--bench', 'renderer', '--', str(args.runs)],
                cwd=dst, env=dict(os.environ, CARGO_TARGET_DIR=str(ROOT/'target'/'renderer-profile')),
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            if result.returncode:
                raise RuntimeError(result.stdout)
            records = 0
            stages = {}
            for line in result.stdout.splitlines():
                if line.startswith('STAGE,'):
                    _, stage, ms = line.split(',')
                    if stage == 'textures':
                        stages.clear()
                    stages[stage] = ms
                elif line.count(',') == 7 and line.split(',')[5].isdigit():
                    records += 1
                    name, _, _, _, _, run, _, _ = line.split(',')
                    assert len(stages) == 6, stages
                    for key, value in stages.items():
                        if not skip or key == 'camera':
                            writer.writerow(['coverage' if skip else 'full', name, run, key, value])
                    output.flush()
            assert records == 5 * args.runs
            assert result.stdout.count('STAGE,png,') == 5 * args.runs + 12


if __name__ == '__main__':
    main()
