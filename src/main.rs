//! Atello CLI.
//!
//!   atello spec                          print the compact Atello-Pipe spec
//!   atello eval script.atello [--out a.glb]   build + report (+ export)
//!   atello mcp                           start the stdio MCP server
//!   atello version                       print the version

use atello::export::write_file;
use atello::mcp::{run_stdio, scene_report};
use atello::script::eval_script;
use atello::SPEC;
use clap::{Parser, Subcommand};
use std::io::Read;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "atello", version = "0.1.0", about = "Atello — a Muse-native procedural 3D engine in Rust")]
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
    /// Start the stdio MCP server (tools: eval, export, inspect).
    Mcp,
    /// Print the version.
    Version,
}

fn main() {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Spec => {
            print!("{SPEC}");
        }
        Cmd::Version => {
            println!("atello 0.1.0");
        }
        Cmd::Mcp => {
            if let Err(e) = run_stdio() {
                eprintln!("mcp error: {e}");
                std::process::exit(1);
            }
        }
        Cmd::Eval { script, out } => {
            let src = if script.as_os_str() == "-" {
                let mut buf = String::new();
                match std::io::stdin().read_to_string(&mut buf) {
                    Ok(_) => buf,
                    Err(e) => {
                        eprintln!("stdin read: {e}");
                        std::process::exit(1);
                    }
                }
            } else {
                match std::fs::read_to_string(&script) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("cannot read {}: {e}", script.display());
                        std::process::exit(1);
                    }
                }
            };
            let t0 = Instant::now();
            let scene = match eval_script(&src) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("eval failed: {e}");
                    std::process::exit(1);
                }
            };
            println!("OK [{:.1}ms]", t0.elapsed().as_secs_f64() * 1000.0);
            println!("{}", scene_report(&scene));
            for p in &out {
                match write_file(&scene, p) {
                    Ok(()) => println!("exported {}", p.display()),
                    Err(e) => {
                        eprintln!("export {} failed: {e}", p.display());
                        std::process::exit(1);
                    }
                }
            }
        }
    }
}
