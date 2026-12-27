//! Exercise the actual entry points, including the persistent MCP scene.
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

const CODE: &str = "ok = box(1,1,1) | bevel(edges=\"all\",width=0.1,segments=3) | mat(\"brickwork\", texture=\"brick\", texture_scale=2, seed=5)
bad = box(2,2,2) | add(box(2,2,2), at=(1,0.3,0.25))
_local = card(1)
";

fn run(args: &[&str], input: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_atello"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{:?}", out.status);
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn eval_keeps_stats_and_exposes_an_invalid_part() {
    let out = run(&["eval", "-"], CODE);
    let line = out.lines().next().unwrap();
    assert!(line.starts_with("OK [") && line.contains("ms] validation=INVALID"));
    for field in [
        "parts=2 verts=",
        " faces=",
        "bbox=[",
        "- ok: V=",
        " mat=brickwork",
        "validation part=bad status=INVALID",
        "self_intersection=",
        "validation total status=INVALID",
        "invalid_parts=1",
    ] {
        assert!(out.contains(field), "{field} missing in {out}");
    }
    assert!(!out.contains("part=_local"));
    // Compact report: valid parts get no detail line, only the total.
    assert!(!out.contains("validation part=ok"));
}

#[test]
fn inspect_json_and_explicit_local_part() {
    let all: Value = serde_json::from_str(&run(&["inspect", "-", "--json"], CODE)).unwrap();
    assert_eq!(all["valid"], false);
    assert_eq!(all["invalid_parts"], 1);
    assert_eq!(all["parts"].as_array().unwrap().len(), 2);
    let one = run(&["inspect", "-", "--part", "_local"], CODE);
    assert!(one.starts_with("_local: V=4 F=2"));
    assert!(one.contains("boundary_edge=4") && one.contains("status=INVALID"));
    assert!(!one.contains("part=ok"));
}

#[test]
fn mcp_eval_and_inspect_agree_on_geometry_and_preserve_text() {
    let calls = [
        ("eval", json!({"code": CODE})),
        ("inspect", json!({})),
        ("inspect", json!({"part":"bad"})),
        ("inspect", json!({"part":"missing"})),
    ];
    let requests = calls.iter().enumerate().map(|(id,(name,args))| {
        format!("{}\n",json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}}))
    }).collect::<String>();
    let output = run(&["mcp"], &requests);
    let replies: Vec<Value> = output
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap()["result"].clone())
        .collect();
    assert_eq!(replies.len(), 4);
    let v = &replies[0]["structuredContent"]["validation"];
    assert_eq!(v["valid"], false);
    assert_eq!(v, &replies[1]["structuredContent"]["validation"]);
    let one = &replies[2]["structuredContent"]["validation"];
    assert_eq!(one["parts"].as_array().unwrap().len(), 1);
    assert_eq!(
        one["parts"][0]["report"]["issues"][0]["kind"],
        "self_intersection"
    );
    assert!(one["self_intersections"].as_u64().unwrap() > 0);
    assert!(replies[2]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("roughness="));
    assert_eq!(replies[3]["isError"], true);
}

#[test]
fn separate_parts_do_not_form_a_boolean_union() {
    let code = "a = box(1,1,1)\nb = box(1,1,1)\n";
    let v: Value = serde_json::from_str(&run(&["inspect", "-", "--json"], code)).unwrap();
    assert_eq!(v["valid"], true);
    assert_eq!(v["shells"], 2);
    assert!((v["signed_volume"].as_f64().unwrap() - 2.).abs() < 1e-10);
}
