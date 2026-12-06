//! Atello CLI.
//!
//!   atello spec                          print the compact Atello-Pipe spec
//!   atello eval script.atello [--out a.glb]   build + report (+ export)
//!   atello render script.atello --out preview.png  software PNG preview
//!   atello mcp                           start the stdio MCP server
//!   atello version                       print the version

use atello::export::write_file;
use atello::mcp::{run_stdio, scene_report};
use atello::render::render_png;
use atello::script::eval_script;
use atello::SPEC;
use clap::{Parser, Subcommand};
use std::io::Read;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "atello", version = "0.3.0", about = "Atello — a Muse-native procedural 3D engine in Rust")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print the compact Atello-Pipe language spec.
    Spec,
    /// Evaluate a script file (or stdin with `-`) and report stats.
    Eval {
        /// Script file, or `-` to read stdin.
        script: PathBuf,
        /// Export paths (.glb, .stl, .obj); repeatable.
        #[arg(long = "out", short = 'o')]
        out: Vec<PathBuf>,
    },
    /// Render a script file to a PNG preview (software renderer, no GPU).
    Render {
        /// Script file, or `-` to read stdin.
        script: PathBuf,
        /// Output PNG path.
        #[arg(long = "out", short = 'o')]
        out: PathBuf,
        /// Preview width in pixels.
        #[arg(long, default_value = "800")]
        width: u32,
        /// Preview height in pixels.
        #[arg(long, default_value = "800")]
        height: u32,
    },
    /// Start the stdio MCP server (tools: eval, export, inspect).
    Mcp,
    /// Print the version.
    Version,
}

/// Print a line to stdout; exit quietly (code 0) if the pipe is broken
/// (e.g. output piped to `head`), instead of panicking like `println!`.
/// (v1 wart, fixed in v2: `println!` panics on EPIPE.)
fn print_line(s: &str) {
    use std::io::Write;
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    if writeln!(lock, "{s}").is_err() {
        std::process::exit(0);
    }
}

/// Print without a trailing newline; exit quietly on a broken pipe.
fn print_raw(s: &str) {
    use std::io::Write;
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    if write!(lock, "{s}").is_err() || lock.flush().is_err() {
        std::process::exit(0);
    }
}

/// Read a script file, or stdin when the path is `-`. Exits(1) on error.
fn read_script(script: &PathBuf) -> String {
    if script.as_os_str() == "-" {
        let mut buf = String::new();
        match std::io::stdin().read_to_string(&mut buf) {
            Ok(_) => buf,
            Err(e) => {
                eprintln!("stdin read: {e}");
                std::process::exit(1);
            }
        }
    } else {
        match std::fs::read_to_string(script) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("cannot read {}: {e}", script.display());
                std::process::exit(1);
            }
        }
    }
}

fn main() {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Spec => {
            print_raw(SPEC);
        }
        Cmd::Version => {
            print_line("atello 0.3.0");
        }
        Cmd::Mcp => {
            if let Err(e) = run_stdio() {
                eprintln!("mcp error: {e}");
                std::process::exit(1);
            }
        }
        Cmd::Eval { script, out } => {
            let src = read_script(&script);
            let t0 = Instant::now();
            let scene = match eval_script(&src) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("eval failed: {e}");
                    std::process::exit(1);
                }
            };
            print_line(&format!("OK [{:.1}ms]", t0.elapsed().as_secs_f64() * 1000.0));
            print_line(&scene_report(&scene));
            for p in &out {
                match write_file(&scene, p) {
                    Ok(()) => print_line(&format!("exported {}", p.display())),
                    Err(e) => {
                        eprintln!("export {} failed: {e}", p.display());
                        std::process::exit(1);
                    }
                }
            }
        }
        Cmd::Render {
            script,
            out,
            width,
            height,
        } => {
            let src = read_script(&script);
            let t0 = Instant::now();
            let scene = match eval_script(&src) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("eval failed: {e}");
                    std::process::exit(1);
                }
            };
            match render_png(&scene, width, height) {
                Ok(png) => match std::fs::write(&out, &png) {
                    Ok(()) => print_line(&format!(
                        "rendered {} ({}x{}, {:.1}ms, {} bytes)",
                        out.display(),
                        width,
                        height,
                        t0.elapsed().as_secs_f64() * 1000.0,
                        png.len()
                    )),
                    Err(e) => {
                        eprintln!("write {} failed: {e}", out.display());
                        std::process::exit(1);
                    }
                },
                Err(e) => {
                    eprintln!("render failed: {e}");
                    std::process::exit(1);
                }
            }
        }
    }
}
