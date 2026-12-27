use atello::script::{
    check, check_lod, eval_script, eval_script_lod, IncrementalEvaluator, Severity,
};
use atello::{export::write_glb, render::render_png, Scene};
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

// Inline diagnostic fixtures: .atello files are never published, so the
// public test suite must not depend on tests/pipe/*.atello existing.
const MIXED: &str = r#"width = 2
height = sqrt(4)
_offset = (width,0,0)
_palette = [(1,0.5,0.25),(0.2,0.5,1)]
_centers = [(0,0,height),_offset]
_base = box(width,2,height) | bevel("all",0.12,segments=3)
wall = _base | mat("wall", texture="brick", seed=19, texture_scale=0.8)
plate = box(3,3,0.3) | cut(cyl(0.3,2,segs=12) | move(0.7,0,0)) | move(0,0,-1.2)
posts = cyl(0.1,1,segs=8) | array(3,step=_offset,colors=_palette)
leaves = card(0.4) | scatter3d(5, centers=_centers, seed=4, instances=true) | mat("leaf",texture="leaf")
"#;
const BROKEN: &str = r#"width = 2
_unused = 4
wall = box(width, 2, 3)
roof = box(wdith, 2, 1) | mvoe(0, 0, 3)
tile = wall | mat("clay", texture_scale=0, rougness=0.4)
post = cyl(1, segs=2)
a = b + 1
b = a + 1
width = 3
cap = sphere("wide")
"#;

#[test]
fn reports_many_independent_problems_and_suggests_names() {
    let r = check(BROKEN);
    assert!(!r.valid);
    for (code, line, col, name, hint) in [
        ("unused_local", 2, 1, "_unused", ""),
        ("undefined_variable", 4, 12, "wdith", "width"),
        ("unknown_operation", 4, 27, "mvoe", "move"),
        ("invalid_constant", 5, 41, "mat.texture_scale", ""),
        ("unknown_argument", 5, 44, "rougness", "roughness"),
        ("missing_argument", 6, 8, "cyl", ""),
        ("invalid_constant", 6, 20, "cyl.segs", ""),
        ("forward_reference", 7, 5, "b", ""),
        ("cycle", 8, 5, "a", ""),
        ("duplicate_assignment", 9, 1, "width", ""),
        ("type_mismatch", 10, 14, "sphere.radius", ""),
    ] {
        let d = r
            .diagnostics
            .iter()
            .find(|d| d.code == code && d.line == line)
            .unwrap_or_else(|| panic!("{code} {line}: {r}"));
        assert_eq!((d.column, d.name.as_str()), (col, name));
        assert!(d.suggestion.as_deref().unwrap_or_default().contains(hint));
    }
    assert!(r.to_string().contains("a -> b -> a"));
    assert!(check("x = x").diagnostics.iter().any(|d| d.code == "cycle"));
    let ok = check("_temp = sphere(2)");
    assert!(ok.valid && ok.diagnostics[0].severity == Severity::Warning);
}

#[test]
fn syntax_recovery_columns_and_distinct_arg_positions() {
    let r =
        check("x = box(,1)\r\ny = $\nz = box(1,2,3) |\n  mat(\"é🌱\", bad=1, color=(0,0,\"x\"))\n");
    assert!(!r.valid);
    assert_eq!(
        r.diagnostics.iter().filter(|d| d.code == "syntax").count(),
        2,
        "{r}"
    );
    let key = r.diagnostics.iter().find(|d| d.name == "bad").unwrap();
    assert_eq!((key.line, key.column), (4, 13));
    let value = r
        .diagnostics
        .iter()
        .find(|d| d.name == "mat.color")
        .unwrap();
    assert_eq!(value.column, 31, "{r}");
    let r = check("x = box(1,\ny = does_not_exist(3)\nz = missing");
    assert!(
        r.diagnostics.iter().any(|d| d.name == "does_not_exist"),
        "{r}"
    );
    assert!(r.diagnostics.iter().any(|d| d.name == "missing"), "{r}");
}

#[test]
fn operation_contracts_and_folded_constants() {
    for (code, src) in [
        ("type_mismatch", "x = box([1,2],2,3)"),
        ("type_mismatch", "x = box(1,2,3)\ny = x + 2"),
        ("type_mismatch", "x = 4\nm = box(1,2,3) | cut(x)"),
        ("type_mismatch", "x = \"not a binding\""),
        ("type_mismatch", "x = tube(points=[(1,0),(0,1)])"),
        ("type_mismatch", "x = card() | scatter(3,area=2)"),
        ("type_mismatch", "x = box(1,1,1) | mat(3)"),
        ("type_mismatch", "x = card() | scale((1,2))"),
        ("invalid_stage", "x = move(1,2,3)"),
        ("invalid_stage", "x = card() | box(1,1,1)"),
        ("extra_argument", "x = box(1,1,1,1)"),
        ("extra_argument", "x = cos(1,2)"),
        ("duplicate_argument", "x = cyl(1,2,segs=8,segs=12)"),
        (
            "duplicate_argument",
            "x = card() | bevel(\"all\",0.2,width=0.3)",
        ),
        ("missing_argument", "x = arc(radius=2)"),
        ("missing_argument", "x = tube()"),
        ("missing_argument", "x = card() | scatter(4)"),
        ("unknown_argument", "x = sphere(3,raduis=2)"),
        ("unknown_operation", "x = spere(3)"),
        ("undefined_variable", "pts = [(0,0,u)]"),
        ("invalid_constant", "x = card() | mat(texture=\"unknown\")"),
        (
            "invalid_constant",
            "s = sqrt(4) - 2\nx = card() | mat(texture_scale=s)",
        ),
        ("invalid_constant", "n = 3/2\nx = cyl(1,2,segs=n)"),
        ("invalid_constant", "x = sphere(1,segs=1e100)"),
        ("invalid_constant", "x = sqrt(-1)"),
        ("invalid_constant", "x = 1/0"),
        ("invalid_constant", "x = card() | array(1e38)"),
        (
            "invalid_constant",
            "x = card() | scatter(3,radius=2,colors=[])",
        ),
        ("invalid_constant", "x = cyl(1,2,axis=\"bad\")"),
        ("invalid_constant", "x = card() | bevel(\"all\",1,129)"),
        (
            "invalid_argument",
            "x = card() | scatter(5,area=(2,3),instances=true,colors=[(1,1,1)])",
        ),
    ] {
        let r = check(src);
        assert!(
            !r.valid && r.diagnostics.iter().any(|d| d.code == code),
            "{src} expected {code}, got {r}"
        );
        assert!(eval_script(src).is_err());
    }
    assert!(!check_lod("s=sphere(1)", 1e99).valid);
}

#[test]
fn detects_static_failure_before_runtime_geometry_error() {
    let runtime = "a = box(1,1,1) | bevel(\"all\",999)";
    assert!(check(runtime).valid);
    assert!(eval_script(runtime).unwrap_err().contains("width"));
    let err = eval_script(&format!("{runtime}\nb = unknown")).unwrap_err();
    assert!(
        err.contains("undefined_variable") && !err.contains("width"),
        "{err}"
    );
}

#[test]
fn aliases_nested_pipelines_and_lists_are_real_dependencies() {
    let src="sz=1\n_l=(sz,0,0)\nspots=[_l,_l]\nagain=spots\n_m=box(sz,sz,sz)\nx=_m | cut(cyl(sz,2) | move(_l), at=again)";
    let r = check(src);
    assert!(r.valid && r.diagnostics.is_empty(), "{r}");
    assert_eq!(r.graph.edges, 8);
    assert_eq!(r.graph.nodes[5].dependencies, ["_m", "sz", "_l", "again"]);
    assert_eq!(r.graph.nodes[2].dependencies, ["_l"]);
    let r = check("x=[(_b,0,0)]\n_b=card() | scatter3d(2,centers=x)");
    assert!(r.diagnostics.iter().any(|d| d.code == "cycle"));
}

fn same(a: &Scene, b: &Scene) {
    // Debug includes the complete arrays, materials, names and transforms.
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}
fn glb(s: &Scene, name: &str) -> Vec<u8> {
    let path = std::env::temp_dir().join(format!("atello-{}-{name}.glb", std::process::id()));
    write_glb(s, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    bytes
}

#[test]
fn mixed_outputs_and_transitive_invalidation() {
    let mut session = IncrementalEvaluator::new();
    let (mut scene, cold) = session.eval(MIXED).unwrap();
    assert_eq!(cold.evaluated.len(), 10);
    scene.parts.clear(); // returned values cannot poison the cache
    let (cached, hot) = session.eval(&format!("\n# comment\n{MIXED}")).unwrap();
    assert_eq!(hot.reused.len(), 10);
    let full = eval_script(MIXED).unwrap();
    same(&cached, &full);
    assert_eq!(glb(&cached, "warm"), glb(&full, "full"));
    assert!(render_png(&cached, 135, 109).unwrap() == render_png(&full, 135, 109).unwrap());
    let changed = MIXED.replace("width = 2", "width = 2.2");
    let (out, stats) = session.eval(&changed).unwrap();
    assert_eq!(
        stats.evaluated,
        ["width", "_offset", "_centers", "_base", "wall", "posts", "leaves"]
    );
    assert_eq!(stats.reused, ["height", "_palette", "plate"]);
    same(&out, &eval_script(&changed).unwrap());
    let material = changed.replace("seed=19", "seed=48");
    let (out, stats) = session.eval(&material).unwrap();
    assert_eq!(stats.evaluated, ["wall"]);
    same(&out, &eval_script(&material).unwrap());
    let (out, stats) = session.eval_lod(&material, 0.5).unwrap();
    assert_eq!(stats.evaluated.len(), 10);
    same(&out, &eval_script_lod(&material, 0.5).unwrap());
}

#[test]
fn diamond_leaf_root_transform_and_material_do_not_reuse_stale_results() {
    let src="r=1\n_a=box(r,2,2) | mat(\"m\",texture=\"wood\",seed=3)\nl=_a | move(1,0,0)\nk=_a | scale(2)\nz=l | add(k)\nu=card()";
    let mut session = IncrementalEvaluator::default();
    let mut revision = src.to_owned();
    for (from, to, dirty) in [
        ("add(k)", "add(k) | rot(0,0,2)", vec!["z"]),
        ("move(1", "move(3", vec!["l", "z"]),
        ("seed=3", "seed=4", vec!["_a", "l", "k", "z"]),
        ("r=1", "r=2", vec!["r", "_a", "l", "k", "z"]),
        ("add(k)", "add(l)", vec!["z"]),
        ("scale(2)", "scale(4)", vec!["k"]),
    ] {
        session.eval(&revision).unwrap();
        revision = revision.replace(from, to);
        let (actual, stats) = session.eval(&revision).unwrap();
        assert_eq!(stats.evaluated, dirty);
        same(&actual, &eval_script(&revision).unwrap());
    }
    let reordered = format!("u=card()\n{}", revision.trim_end_matches("\nu=card()"));
    let (scene, stats) = session.eval(&reordered).unwrap();
    assert!(stats.evaluated.is_empty());
    same(&scene, &eval_script(&reordered).unwrap());
}

#[test]
fn cache_budget_deletions_and_failed_revisions() {
    let mut session = IncrementalEvaluator::default();
    let src = "s=1\na=box(s,1,1)\nb=a";
    session.eval(src).unwrap();
    assert!(session.eval("s=2\na=oops").is_err());
    assert!(session
        .eval("s=2\na=box(s,1,1) | bevel(\"all\",999)")
        .is_err());
    assert_eq!(session.eval(src).unwrap().1.reused.len(), 3);
    let (scene, stats) = session.eval("s=1\na=box(s,1,1)").unwrap();
    assert!(scene.get("b").is_none() && stats.reused.len() == 2);
    assert_eq!(session.eval(src).unwrap().1.evaluated, ["b"]);
    session.clear();
    assert!(session.eval(src).unwrap().1.reused.is_empty());
    for limit in [0, 512, 1024, 8192] {
        let mut session = IncrementalEvaluator::with_byte_limit(limit);
        session.eval(src).unwrap();
        let (out, stats) = session.eval(src).unwrap();
        assert!(stats.cached_bytes <= limit);
        if limit == 0 {
            assert_eq!(stats.evaluated.len(), 3);
        }
        same(&out, &eval_script(src).unwrap());
    }
}

#[test]
fn deep_graph_and_cycle_use_no_recursive_dependency_walk() {
    let mut src = String::from("v0=1\n");
    for n in 1..10000 {
        src += &format!("v{n}=v{}+1\n", n - 1);
    }
    let mut session = IncrementalEvaluator::new();
    assert_eq!(session.eval(&src).unwrap().1.evaluated.len(), 10000);
    let changed = src.replace("v0=1\n", "v0=2\n");
    assert_eq!(session.eval(&changed).unwrap().1.evaluated.len(), 10000);
    let cyclic = src.replace("v0=1\n", "v0=v9999\n");
    assert!(check(&cyclic).diagnostics.iter().any(|d| d.code == "cycle"));
    let mut lists = "v0=[0]\n".to_owned();
    for i in 1..500 {
        lists += &format!("v{i}=[v{},v{}]\n", i - 1, i - 1);
    }
    assert!(session.eval(&lists).is_ok());
}

#[test]
fn deterministic_token_mutations_and_extreme_input() {
    let mut seed = 192171u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize
    };
    let tokens = [
        "[", "]", "(", ")", "|", "\n", "a", "-", "+", "1e999", "1e-999", "*", "/", "☃", "\"", "=",
        ",", "0", "unknown", "_", "\r", " ",
    ];
    for _ in 0..1024 {
        let mut src = "s=1\nx=box(s,1,1) | move(0,0,0)\n"
            .chars()
            .collect::<Vec<_>>();
        for _ in 0..1 + next() % 10 {
            let i = next() % src.len();
            let t = tokens[next() % tokens.len()];
            src.splice(i..=i, t.chars());
        }
        let src = src.into_iter().collect::<String>();
        let r = check(&src);
        let result = eval_script(&src);
        if !r.valid {
            assert!(result.is_err());
        }
    }
    for s in [
        "(".repeat(10000),
        "-".repeat(10000),
        "1+".repeat(10000),
        "sqrt(".repeat(10000),
        "[".repeat(10000),
        "9".repeat(10000),
    ] {
        assert!(!check(&format!("v={s}1")).valid);
    }
}

fn cli(args: &[&str], stdin: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_atello"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}
#[test]
fn cli_check_structured_text_and_exit_codes() {
    let output = cli(&["check", "-", "--json"], BROKEN);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!(check(BROKEN))
    );
    let warning = cli(&["check", "-"], "_temp=card()");
    assert!(warning.status.success());
    assert!(String::from_utf8(warning.stdout)
        .unwrap()
        .contains("line 1:1: warning[unused_local]"));
    let valid = cli(&["check", "-"], "x=box(1,1,1) | bevel(\"all\", 999)");
    assert!(valid.status.success());
}

#[test]
fn mcp_check_is_read_only_and_eval_reuses_the_last_good_revision() {
    let code = "s=1\na=box(s,1,1)";
    let mut input = format!(
        "{}\n",
        json!({"jsonrpc":"2.0","id":0,"method":"tools/list"})
    );
    for (i, (name, src)) in [
        ("eval", code),
        ("check", BROKEN),
        ("check", "nope=card()"),
        ("eval", BROKEN),
        ("inspect", ""),
        ("eval", code),
        ("eval", "s=1\na=box(s,1,2)"),
    ]
    .iter()
    .enumerate()
    {
        input += &format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":i+1,"method":"tools/call","params":{"name":name,"arguments":{"code":src}}})
        );
    }
    let output = cli(&["mcp"], &input);
    assert!(output.status.success());
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap()["result"].clone())
        .collect();
    assert!(replies[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["name"] == "check"));
    assert_eq!(replies[2]["structuredContent"], json!(check(BROKEN)));
    assert_eq!(replies[3]["structuredContent"]["valid"], true);
    assert_eq!(replies[4]["isError"], true);
    assert_eq!(
        replies[1]["structuredContent"]["validation"],
        replies[5]["structuredContent"]["validation"]
    );
    assert_eq!(
        replies[6]["structuredContent"]["incremental"]["reused"],
        json!(["s", "a"])
    );
    assert_eq!(
        replies[7]["structuredContent"]["incremental"]["evaluated"],
        json!(["a"])
    );
}

#[test]
fn scalar_precision_and_pi_shadowing_in_lazy_lists() {
    let mixed = "a=1e100*1e-100\np=(pi,0,0)\nq=p\npi=2\nx=box(a,1,1) | move(q)";
    let mut session = IncrementalEvaluator::new();
    let (scene, _) = session.eval(mixed).unwrap();
    assert_eq!(scene.parts[0].mesh.bbox().unwrap().0[0], 1.5);
    let changed = mixed.replace("pi=2", "pi=3");
    let (scene, stats) = session.eval(&changed).unwrap();
    assert_eq!(stats.evaluated, ["pi", "x"]);
    same(&scene, &eval_script(&changed).unwrap());
    assert_eq!(scene.parts[0].mesh.bbox().unwrap().0[0], 2.5);
    assert!(check("n = 1e100\nx = sphere(n/n)").valid);
}

#[test]
fn valid_deep_math_and_other_signatures() {
    let src = format!("n={}1{}\n", "sqrt(".repeat(60), ")".repeat(60));
    assert!(eval_script(&src).is_ok());
    let src = r#"
ring = [(0,0),(1,0),(1,1),(0,1)]
points = [(0,0,0),(1,0,1),(1,1,2)]
a = extrude2d(ring,0,1,holes=[]) | mirror("x")
b = revolve(ring,segs=12) | radial(2,face_out=false)
c = tube(points=points,r=0.1,smooth=2)
d = arc(radius=0.2,tube_r=0.02,a1=90) | jitter(scale=(0.9,1.1))
e = text("HI", size=0.1) | scale((1,2,1))
f = cone(1,0,1,axis="y",at=(0,0,0),z0=0)
g = card() | scatter(5, area=(2,2), seed=17, instances=true)
"#;
    assert!(check(src).valid, "{}", check(src));
    assert_eq!(eval_script(src).unwrap().parts.len(), 7);
}
