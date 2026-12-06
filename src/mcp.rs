//! Minimal stdio JSON-RPC 2.0 MCP server for Atello.
//!
//! Handles `initialize`, `tools/list`, `tools/call` and `ping`.
//! Tools: `eval` (run an Atello-Pipe script), `export` (write the
//! current scene to .glb/.stl/.obj), `inspect` (list parts + stats).
//! The server keeps one persistent scene across calls, like forma-mcp.

use crate::export::write_file;
use crate::mesh::Scene;
use crate::script::eval_script;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;
use std::time::Instant;

const PROTOCOL_VERSION: &str = "2024-11-05";

/// Format a one-line stats report for a scene (compact, token-light).
pub fn scene_report(scene: &Scene) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "parts={} verts={} faces={}",
        scene.exported().len(),
        scene.total_vertices(),
        scene.total_faces()
    ));
    if let Some((lo, hi)) = scene.bbox() {
        lines.push(format!(
            "bbox=[{:.3},{:.3},{:.3}]..[{:.3},{:.3},{:.3}] size=[{:.3},{:.3},{:.3}]",
            lo[0], lo[1], lo[2], hi[0], hi[1], hi[2], hi[0] - lo[0], hi[1] - lo[1],
            hi[2] - lo[2]
        ));
    }
    for part in scene.exported() {
        let m = &part.mesh;
        let (lo, hi) = m
            .bbox()
            .unwrap_or(([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]));
        lines.push(format!(
            "- {}: V={} F={} bbox=[{:.3},{:.3},{:.3}]..[{:.3},{:.3},{:.3}] mat={}",
            part.name,
            m.vertex_count(),
            m.face_count(),
            lo[0],
            lo[1],
            lo[2],
            hi[0],
            hi[1],
            hi[2],
            part.material.name
        ));
    }
    lines.join("\n")
}

fn text_content(text: String) -> Value {
    json!({ "content": [{ "type": "text", "text": text }] })
}

fn error_content(text: String) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

fn tools_list() -> Value {
    json!({
        "tools": [
            {
                "name": "eval",
                "description": "Run Atello-Pipe code into the persistent scene and return a stats report. Pass out: [\"part.glb\"] to export in the same call.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "code": { "type": "string", "description": "Atello-Pipe script" },
                        "out": { "type": "array", "items": { "type": "string" }, "description": "Export paths (.glb, .stl, .obj)" }
                    },
                    "required": ["code"]
                }
            },
            {
                "name": "export",
                "description": "Export the current scene to file paths (.glb, .stl, .obj).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "paths": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["paths"]
                }
            },
            {
                "name": "inspect",
                "description": "List parts + stats of the current scene, or drill into one part by name.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part": { "type": "string", "description": "Part name to drill into" }
                    }
                }
            }
        ]
    })
}

struct Server {
    scene: Scene,
}

impl Server {
    fn new() -> Self {
        Server {
            scene: Scene::new(),
        }
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> Value {
        match name {
            "eval" => {
                let code = args
                    .get("code")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let t0 = Instant::now();
                match eval_script(&code) {
                    Ok(new_scene) => {
                        self.scene = new_scene;
                        let mut report =
                            format!("OK [{:.1}ms]\n{}", t0.elapsed().as_secs_f64() * 1000.0, scene_report(&self.scene));
                        if let Some(outs) = args.get("out").and_then(|v| v.as_array()) {
                            for o in outs {
                                if let Some(p) = o.as_str() {
                                    match write_file(&self.scene, Path::new(p)) {
                                        Ok(()) => report.push_str(&format!("\nexported {p}")),
                                        Err(e) => {
                                            return error_content(format!(
                                                "eval ok, but export {p} failed: {e}"
                                            ))
                                        }
                                    }
                                }
                            }
                        }
                        text_content(report)
                    }
                    Err(e) => error_content(format!("eval failed: {e}")),
                }
            }
            "export" => {
                let mut done: Vec<String> = Vec::new();
                let empty: Vec<Value> = Vec::new();
                let paths = args
                    .get("paths")
                    .and_then(|v| v.as_array())
                    .unwrap_or(&empty);
                if paths.is_empty() {
                    return error_content("export needs paths: [\"out.glb\"]".to_string());
                }
                for p in paths {
                    if let Some(p) = p.as_str() {
                        match write_file(&self.scene, Path::new(p)) {
                            Ok(()) => done.push(p.to_string()),
                            Err(e) => return error_content(format!("export {p} failed: {e}")),
                        }
                    }
                }
                text_content(format!("exported {}", done.join(", ")))
            }
            "inspect" => {
                if let Some(name) = args.get("part").and_then(|v| v.as_str()) {
                    match self.scene.get(name) {
                        Some(part) => {
                            let m = &part.mesh;
                            let (lo, hi) = m
                                .bbox()
                                .unwrap_or(([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]));
                            text_content(format!(
                                "{}: V={} F={} bbox=[{:.3},{:.3},{:.3}]..[{:.3},{:.3},{:.3}] mat={} color=({:.2},{:.2},{:.2}) metallic={:.2} roughness={:.2}",
                                part.name,
                                m.vertex_count(),
                                m.face_count(),
                                lo[0], lo[1], lo[2], hi[0], hi[1], hi[2],
                                part.material.name,
                                part.material.color[0], part.material.color[1], part.material.color[2],
                                part.material.metallic, part.material.roughness
                            ))
                        }
                        None => error_content(format!("no part named '{name}'")),
                    }
                } else {
                    text_content(scene_report(&self.scene))
                }
            }
            _ => error_content(format!("unknown tool '{name}'")),
        }
    }
}

/// Run the MCP server on stdio until stdin closes.
pub fn run_stdio() -> Result<(), String> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::new(stdout.lock());
    let mut server = Server::new();

    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("stdin read: {e}"))?;
        if n == 0 {
            break; // EOF
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => continue, // ignore malformed lines
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        // Notifications have no id: never reply.
        if id.is_none() {
            continue;
        }
        let id = id.unwrap();
        let result: Option<Value> = match method {
            "initialize" => Some(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "atello", "version": "0.3.0" }
            })),
            "tools/list" => Some(tools_list()),
            "tools/call" => {
                let params = req.get("params").cloned().unwrap_or(json!({}));
                let name = params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or(json!({}));
                Some(server.call_tool(&name, &args))
            }
            "ping" => Some(json!({})),
            _ => None,
        };
        let resp = match result {
            Some(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            None => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {method}") }
            }),
        };
        let text = serde_json::to_string(&resp).map_err(|e| e.to_string())?;
        writer
            .write_all(text.as_bytes())
            .and_then(|_| writer.write_all(b"\n"))
            .and_then(|_| writer.flush())
            .map_err(|e| format!("stdout write: {e}"))?;
    }
    Ok(())
}
