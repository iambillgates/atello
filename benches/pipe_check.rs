//! cargo bench --bench pipe_check -- 9
//! Times include parsing, checking, graph building and dropping the report.
//! Generating input and printing CSV are outside the timer.
use atello::script::{check, IncrementalEvaluator};
use std::{fmt::Write, hint::black_box, time::Instant};

fn main() {
    let rounds = std::env::args()
        .skip(1)
        .find(|s| s != "--bench")
        .map(|s| s.parse::<usize>().unwrap())
        .unwrap_or(9);
    println!("mode,assignments,run,ms,evaluated,reused,cache_bytes");
    for n in [1000, 10000, 50000] {
        let mut src = "v0=1\n".to_string();
        for i in 1..n {
            writeln!(&mut src, "v{i}=v{}+1", i - 1).unwrap();
        }
        let r = check(&src);
        assert!(r.valid && r.graph.edges == n - 1);
        drop(r);
        for run in 1..=rounds {
            let start = Instant::now();
            drop(black_box(check(black_box(&src))));
            let ms = start.elapsed().as_secs_f64() * 1000.;
            println!("check,{n},{run},{ms:.6},0,0,0");
        }
    }
    let mut cache = IncrementalEvaluator::new();
    let source = |root: usize, leaf: usize| {
        let mut s = format!(
            "r={root}\n_base=sphere(r,segs=48)\nfixed=box(1,1,1) | mat(\"m\",texture=\"brick\")\n"
        );
        for i in 0..96 {
            writeln!(&mut s, "part{i}=_base | move({i},0,0)").unwrap();
        }
        writeln!(&mut s, "tip=part95 | scale({leaf})").unwrap();
        s
    };
    let (mut root, mut leaf) = (1, 1);
    cache.eval(&source(root, leaf)).unwrap();
    for run in 1..=rounds {
        for (mode, expected) in [("hot", 0), ("leaf", 1), ("root", 99)] {
            if mode == "leaf" {
                leaf = 3 - leaf;
            }
            if mode == "root" {
                root = 3 - root;
            }
            let src = source(root, leaf);
            let start = Instant::now();
            let (scene, stats) = cache.eval(&src).unwrap();
            drop(black_box(scene));
            let ms = start.elapsed().as_secs_f64() * 1000.;
            assert_eq!(stats.evaluated.len(), expected);
            println!(
                "{mode},100,{run},{ms:.6},{},{},{}",
                stats.evaluated.len(),
                stats.reused.len(),
                stats.cached_bytes
            );
        }
    }
}
