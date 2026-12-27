//! Minimal stdio JSON-RPC 2.0 MCP server for Atello.
//!
//! Handles `initialize`, `tools/list`, `tools/call` and `ping`.
//! Tools: `check` (static analysis), `eval` (run an Atello-Pipe script), `export` (write the
//! current scene to .glb/.stl/.obj), `inspect` (list parts + stats).
//! The server keeps one persistent scene across calls, like forma-mcp.

use crate::export::write_file;
use crate::mesh::{Part, Scene};
use crate::script::{analysis, CheckReport, IncrementalEvaluator};
use crate::validate::{validate_scene, SceneReport};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;
use std::time::Instant;

const PROTOCOL_VERSION: &str = "2024-11-05";

/// Preserve the original stats lines, then append validation.
pub fn scene_report(scene: &Scene) -> String {
    scene_text(scene, &validate_scene(scene))
}

fn scene_text(scene: &Scene, validation: &SceneReport) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "parts={} verts={} faces={}",
        scene.exported().len(),
        scene.total_vertices(),
        scene.total_faces()
    ));
    if scene.effective_vertices() != scene.total_vertices() {
        lines.push(format!(
            "instanced: effective verts={} faces={} (drawn, not stored)",
            scene.effective_vertices(),
            scene.effective_faces()
        ));
    }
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
    lines.push(validation_text(validation));
    lines.join("\n")
}

fn status(valid: bool) -> &'static str {
    if valid {
        "VALID"
    } else {
        "INVALID"
    }
}

/// Compact by default: detail lines only for INVALID parts, plus one total
/// line. Full per-part data stays in structuredContent / inspect --json,
/// so a 560-part scene does not pay ~80 tokens per valid part per eval.
fn validation_text(v: &SceneReport) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for part in v.parts.iter().filter(|part| !part.report.valid) {
        let r = &part.report;
        let _ = write!(text,
            "validation part={} status={} complete={} triangles={}/{} watertight={} manifold_edges={} manifold_vertices={} indices_valid={} positions_finite={} normals_valid={} shells={} euler={} area={:.6e} signed_volume={:.6e} orientation_checked={} self_intersections={}",
            part.name, status(r.valid), r.complete, r.checked_triangles, r.triangles, r.watertight,
            r.manifold_edges, r.manifold_vertices, r.indices_valid, r.positions_finite, r.normals_valid,
            r.shells, r.euler_characteristic, r.surface_area, r.signed_volume, r.orientation_checked, r.self_intersections);
        for issue in &r.issues {
            let kind = json!(issue.kind);
            let _ = write!(
                text,
                " {}={}@{}",
                kind.as_str().unwrap_or("issue"),
                issue.count,
                json!(issue.examples[0])
            );
        }
        text.push('\n');
    }
    let _ = write!(text,
        "validation total status={} complete={} parts={} invalid_parts={} issues={} shells={} euler={} area={:.6e} signed_volume={:.6e} self_intersections={} scope=per_part",
        status(v.valid), v.complete, v.parts.len(), v.invalid_parts, v.issues, v.shells, v.euler_characteristic,
        v.surface_area, v.signed_volume, v.self_intersections);
    text
}

/// OK means evaluation succeeded. Expose invalid geometry on that same
/// line and in the appended diagnostics, without blocking export of cards.
pub fn eval_report(scene: &Scene, eval_ms: f64) -> (String, SceneReport) {
    let v = validate_scene(scene);
    let text = format!(
        "OK [{eval_ms:.1}ms] validation={}\n{}",
        status(v.valid),
        scene_text(scene, &v)
    );
    (text, v)
}

fn part_text(part: &Part) -> String {
    let m = &part.mesh;
    let (lo, hi) = m.bbox().unwrap_or(([0.0; 3], [0.0; 3]));
    format!(
        "{}: V={} F={} bbox=[{:.3},{:.3},{:.3}]..[{:.3},{:.3},{:.3}] mat={} color=({:.2},{:.2},{:.2}) metallic={:.2} roughness={:.2}",
        part.name, m.vertex_count(), m.face_count(), lo[0], lo[1], lo[2], hi[0], hi[1], hi[2],
        part.material.name, part.material.color[0], part.material.color[1], part.material.color[2],
        part.material.metallic, part.material.roughness
    )
}

/// Inspect exported parts, or one named part including a local.
pub fn inspect_report(scene: &Scene, name: Option<&str>) -> Result<(String, SceneReport), String> {
    if let Some(name) = name {
        let part = scene
            .get(name)
            .ok_or_else(|| format!("no part named '{name}'"))?;
        let v = SceneReport::from_parts([part]);
        Ok((format!("{}\n{}", part_text(part), validation_text(&v)), v))
    } else {
        let v = validate_scene(scene);
        Ok((scene_text(scene, &v), v))
    }
}

fn validated_content(text: String, validation: &SceneReport) -> Value {
    let mut result = text_content(text);
    result["structuredContent"] = json!({ "validation": validation });
    result
}

fn text_content(text: String) -> Value {
    json!({ "content": [{ "type": "text", "text": text }] })
}

fn error_content(text: String) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

fn check_content(report: &CheckReport) -> Value {
    let mut result = text_content(report.to_string());
    result["structuredContent"] = json!(report);
    if !report.valid {
        result["isError"] = json!(true);
    }
    result
}

fn tools_list() -> Value {
    json!({
        "tools": [
            {
                "name": "check",
                "description": "Analyze an Atello-Pipe script without building geometry or changing the current scene. Return diagnostics and the dependency graph.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "code": { "type": "string" } },
                    "required": ["code"]
                }
            },
            {
                "name": "eval",
                "description": "Run Atello-Pipe code into the persistent scene and return stats and per-part closed-solid validation. Pass out: [\"part.glb\"] to export in the same call.",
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
                "description": "List parts, stats and closed-solid validation, or drill into one part by name.",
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
    cache: IncrementalEvaluator,
}

impl Server {
    fn new() -> Self {
        Server {
            scene: Scene::new(),
            cache: IncrementalEvaluator::new(),
        }
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> Value {
        match name {
            "check" | "eval" => {
                let Some(code) = args.get("code").and_then(Value::as_str) else {
                    return error_content("expected a string in 'code'".into());
                };
                let t0 = Instant::now();
                let program = analysis::prepare(code, 1.0);
                if name == "check" || !program.report.valid {
                    return check_content(&program.report);
                }
                match self.cache.run(&program) {
                    Ok((new_scene, stats)) => {
                        self.scene = new_scene;
                        let (mut report, validation) =
                            eval_report(&self.scene, t0.elapsed().as_secs_f64() * 1000.0);
                        if let Some(outs) = args.get("out").and_then(|v| v.as_array()) {
                            for o in outs {
                                if let Some(p) = o.as_str() {
                                    match write_file(&self.scene, Path::new(p)) {
                                        Ok(()) => report.push_str(&format!("\nexported {p}")),
                                        Err(e) => {
                                            report.push_str(&format!("\nexport {p} failed: {e}"));
                                            let mut result = validated_content(report, &validation);
                                            result["isError"] = json!(true);
                                            return result;
                                        }
                                    }
                                }
                            }
                        }
                        let mut result = validated_content(report, &validation);
                        result["structuredContent"]["incremental"] = json!(stats);
                        result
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
                match inspect_report(&self.scene, args.get("part").and_then(Value::as_str)) {
                    Ok((text, validation)) => validated_content(text, &validation),
                    Err(e) => error_content(e),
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
