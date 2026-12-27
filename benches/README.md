# Software renderer measurements

All inputs are built in memory by `scenes/mod.rs`. No example scripts, assets,
random OS seeds or network access are needed once Cargo dependencies are available.

```sh
cargo test --locked --test render_exact
cargo test --locked --release --test render_exact
cargo bench --locked --bench renderer -- 7 /tmp/atello-auto > auto.csv
ATELLO_RENDER_THREADS=1 cargo bench --locked --bench renderer -- 7 /tmp/atello-one > one.csv
diff -qr /tmp/atello-auto /tmp/atello-one
```

The first argument is the number of timed renders per workload. Zero only writes
reference PNGs. The second argument is an optional output directory. One warm-up
per fixture precedes timing. Every timed call to `render_png` includes texture
generation, instance baking, the shadow and camera passes, resolve and PNG
encoding. Scene construction, file I/O and comparison against the warm-up are
outside the timer. The extra small fixtures only exercise image equivalence.
Report medians by scene. CPU availability, cold caches and concurrent renders
can all affect these measurements.

* `small` is one plain box at 192×192.
* The 800×800 workloads are 8,192 instanced grass/leaf cards over textured
  ground, 3,072 overlapping boxes, a 320-segment sphere with an eight-segment
  beveled base, and a synthetic 91-part house using six textures.
* The other PNGs cover a mixed scene, vertex colors, clipping after wind,
  coplanar ties, a blank scene and the 1:1 path above the 1600px cutoff.
  The small golden files in `tests/render_golden` came from the original
  Cumulative3 renderer with this harness and the checked-in dependency versions.
  Floating-point library and PNG encoder differences across platforms or
  dependency versions can affect byte comparisons.

## Compare with the unmodified renderer

Extract Cumulative3 into a separate directory and give it the same harness.
Keep separate Cargo target directories to avoid reusing a binary from the
other copy. From the patched repo, set `OLD` to the **absolute** path of
that disposable baseline.

```sh
cp Cargo.toml "$OLD/"
cp -R benches "$OLD/"
(cd "$OLD" && cargo bench --locked --bench renderer -- 7 /tmp/atello-before) > before.csv
ATELLO_RENDER_THREADS=8 cargo bench --locked --bench renderer -- 7 /tmp/atello-after > after.csv
diff -qr /tmp/atello-before /tmp/atello-after
```

Only the benchmark target was added to Cargo.toml. To include stage timings,
use Python 3 and the same Rust toolchain. The script instruments source copies
in temporary directories. Its build cache is under `target/renderer-profile`.
It expects either of these two versions of render.rs.

```sh
python3 tools/profile_renderer.py before-stages.csv --source "$OLD/src/render.rs"
ATELLO_RENDER_THREADS=8 python3 tools/profile_renderer.py after-stages.csv
```

Use the median of the `full` records per scene and stage. The camera time
includes camera framing, projection, coverage and shading. To estimate the
shading contribution, subtract the median `coverage` camera time from the
full camera median. This second build stops after depth and alpha tests,
retaining writes via `black_box`. It includes visibility recording in the new
renderer. The difference includes final color writes and is sensitive to
compiler optimization and scheduling. Independent stage medians exclude setup
such as frame allocation, so use the uninstrumented bench for totals.

## Execution and storage

The camera auto-frames exported vertex extents. Instead of depending on whole
objects being off screen, each pass bins projected triangles into horizontal
strips (typically 32 rows, at most 128 strips). The lists preserve submission
order. A worker owns all depth and color writes for its strip. Coverage tests
use absolute coordinates and keep the last equal-depth winner. Only visible
samples proceed to shading. The light pass has independent bins and keeps
its original cutoff. Both passes use the original 2×2 sampling policy, PCF,
normal mapping, tone mapping and PNG settings.

By default each parallel pass uses at most eight available threads including
the caller. `ATELLO_RENDER_THREADS` selects a limit of 1–32. The number of
tasks can reduce it further. Worker scratch space is reused across strips.
Besides the original color and shadow buffers, storage scales with projected
vertices, surviving triangles, indices in intersected strips, and the number
of simultaneous strip samples. The two sets of bins are never live together.
For very wide images or large numbers of overlapping, tall triangles this
can use more memory than the old full-frame camera depth buffer. There is
no persistent thread pool or cross-render material cache.
