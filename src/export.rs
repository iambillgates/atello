//! Exporters: GLB (glTF 2.0), binary STL, and OBJ.
//!
//! The GLB writer is hand-rolled (serde_json for the JSON chunk + a raw
//! little-endian BIN chunk) so Atello has no hard dependency on a glTF
//! writing library. Validity is checked independently by loading the
//! output back with the `gltf` crate in the smoke test.

use crate::mesh::{Mesh, Scene};
use crate::texture::{encode_base_color, encode_png_rgb, generate, TEXTURE_SIZE};
use std::collections::HashMap;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

/// Atello is Z-up; glTF (and OBJ/STL viewers) are Y-up. Convert a Z-up
/// vector to Y-up: (x, y, z) -> (x, z, -y). This is a proper rotation
/// (determinant +1), so it preserves handedness and works for normals too.
fn zup_to_yup(v: [f32; 3]) -> [f32; 3] {
    [v[0], v[2], -v[1]]
}

/// glTF `baseColorFactor` is specified in LINEAR colour space, but Atello
/// scripts (like forma) specify material colours in sRGB (0..1). Without
/// this conversion the colours render washed out (a linear 0.60 is
/// displayed as sRGB ~0.79, so bricks read pale pink instead of
/// reddish-brown). Convert one sRGB channel to linear.
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// One part of a scene as a GLB mesh: positions/normals/uvs + indices
/// (+ per-vertex colours when the mesh has them).
/// `view_base` is the starting bufferView/accessor index (views per mesh
/// vary: 4 normally, 5 when per-vertex colours are present); `mat_index`
/// is the part's material index. Returns the JSON part, the end byte
/// offset, and the number of views used.
fn mesh_json(
    mesh: &Mesh,
    bin_offset: usize,
    view_base: usize,
    acc_base: usize,
    mat_index: usize,
) -> (Value, usize, usize) {
    let pos_bytes = mesh.positions.len() * 12;
    let nrm_bytes = mesh.normals.len() * 12;
    let uv_bytes = mesh.uvs.len() * 8;
    let col_bytes = mesh.colors.len() * 12;
    // uint16 indices when the vertex count allows (saves ~2 B/index,
    // zero quality loss); padded to 4-byte alignment for the next view.
    let idx_u16 = mesh.positions.len() <= u16::MAX as usize + 1;
    let idx_bytes = if idx_u16 {
        (mesh.indices.len() * 2 + 3) & !3
    } else {
        mesh.indices.len() * 4
    };
    let has_colors = !mesh.colors.is_empty();
    // BufferViews: POSITION, NORMAL, TEXCOORD_0, [COLOR_0], indices.
    let mut views = Vec::new();
    let mut off = bin_offset;
    let mk_view = |off: &mut usize, len: usize| -> Value {
        let v = json!({
            "buffer": 0,
            "byteOffset": *off,
            "byteLength": len,
        });
        *off += len;
        v
    };
    let pos_view = mk_view(&mut off, pos_bytes);
    let nrm_view = mk_view(&mut off, nrm_bytes);
    let uv_view = mk_view(&mut off, uv_bytes);
    let col_view = if has_colors {
        Some(mk_view(&mut off, col_bytes))
    } else {
        None
    };
    let idx_view = mk_view(&mut off, idx_bytes);
    views.push(pos_view);
    views.push(nrm_view);
    views.push(uv_view);
    if let Some(v) = col_view {
        views.push(v);
    }
    views.push(idx_view);

    // Accessor indices: POSITION, NORMAL, TEXCOORD_0, [COLOR_0], indices.
    // NOTE: accessor index != bufferView index once an instanced part has
    // inserted its 3 TRS accessors/views; keep the two bases separate.
    // (Round-2 bug: bases conflated -> every part after the first instanced
    // one pointed at the wrong accessors; Three.js rejected the GLB.)
    let base = acc_base;
    let idx_view_idx = if has_colors { base + 4 } else { base + 3 };
    let mut accessors = vec![
        json!({
            "bufferView": view_base,
            "componentType": 5126,
            "count": mesh.positions.len(),
            "type": "VEC3",
            "max": mesh_bbox_max(mesh),
            "min": mesh_bbox_min(mesh),
        }),
        json!({
            "bufferView": view_base + 1,
            "componentType": 5126,
            "count": mesh.normals.len(),
            "type": "VEC3",
        }),
        json!({
            "bufferView": view_base + 2,
            "componentType": 5126,
            "count": mesh.uvs.len(),
            "type": "VEC2",
        }),
    ];
    if has_colors {
        accessors.push(json!({
            "bufferView": view_base + 3,
            "componentType": 5126,
            "count": mesh.colors.len(),
            "type": "VEC3",
        }));
    }
    accessors.push(json!({
        "bufferView": if has_colors { view_base + 4 } else { view_base + 3 },
        "componentType": if idx_u16 { 5123 } else { 5125 },
        "count": mesh.indices.len(),
        "type": "SCALAR",
    }));
    let mut attributes = json!({
        "POSITION": base,
        "NORMAL": base + 1,
        "TEXCOORD_0": base + 2,
    });
    if has_colors {
        attributes["COLOR_0"] = json!(base + 3);
    }
    let mesh_value = json!({
        "name": format!("part_{mat_index}"),
        "primitives": [{
            "attributes": attributes,
            "indices": idx_view_idx,
            "material": mat_index,
            "mode": 4,
        }],
    });
    let json_part = json!({
        "bufferViews": views,
        "accessors": accessors,
        "meshes": [mesh_value],
    });
    (json_part, off, views.len())
}

fn mesh_bbox_min(mesh: &Mesh) -> [f32; 3] {
    // POSITION accessor min/max must describe the stored (base) geometry,
    // NOT the instanced extent mesh.bbox() returns. Strip instances first.
    let mut base = mesh.clone(); base.instances.clear();
    // Z-up bbox (lo, hi) -> Y-up: min = (x0, z0, -y1).
    match base.bbox() {
        Some((lo, hi)) => [lo[0], lo[2], -hi[1]],
        None => [0.0, 0.0, 0.0],
    }
}

fn mesh_bbox_max(mesh: &Mesh) -> [f32; 3] {
    let mut base = mesh.clone(); base.instances.clear();
    // Z-up bbox (lo, hi) -> Y-up: max = (x1, z1, -y0).
    match base.bbox() {
        Some((lo, hi)) => [hi[0], hi[2], -lo[1]],
        None => [0.0, 0.0, 0.0],
    }
}

/// Write a scene to a `.glb` file (glTF 2.0). Only exported parts
/// (names not starting with `_`) are written.
///
/// Procedural images are shared by (kind, seed), in first-use order.
/// Tint, metallic and roughness remain factors. Scale is baked into
/// TEXCOORD_0, so all maps use the same coordinates in plain glTF.
pub fn write_glb(scene: &Scene, path: &Path) -> Result<(), String> {
    let parts = scene.exported();
    if parts.is_empty() {
        return Err("nothing to export (no non-local parts)".to_string());
    }

    // Preserve image order and deduplicate by content even across kinds
    // (for example the common normal map of alpha cards).
    let mut unique_images: Vec<(String, Vec<u8>)> = Vec::new();
    let mut tex_index = HashMap::new();
    for part in &parts {
        let mat = &part.material;
        mat.validate_scale(&part.mesh)?;
        let Some(kind) = mat.texture else { continue };
        let key = (kind, mat.texture_seed);
        if tex_index.contains_key(&key) {
            continue;
        }
        let maps = generate(kind, mat.texture_seed);
        let label = if mat.texture_seed == 0 {
            kind.name().to_owned()
        } else {
            format!("{}_{}", kind.name(), mat.texture_seed)
        };
        let mut add = |suffix: &str, png: Vec<u8>| {
            if let Some(i) = unique_images.iter().position(|(_, b)| *b == png) {
                return i;
            }
            unique_images.push((format!("{label}_{suffix}"), png));
            unique_images.len() - 1
        };
        let n = TEXTURE_SIZE as u32;
        let color = add("baseColor", encode_base_color(kind, &maps.rgba)?);
        let normal = add("normal", encode_png_rgb(&maps.normal, n, n)?);
        let mr = if let Some(data) = maps.metallic_roughness {
            Some(add("metallicRoughness", encode_png_rgb(&data, n, n)?))
        } else {
            None
        };
        tex_index.insert(key, (color, normal, mr));
    }

    // Build BIN chunk bytes first (positions, normals, uvs, indices per part).
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut meshes: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    // Running bufferView/accessor index (views per mesh vary when a mesh
    // has per-vertex colours: 4 normally, 5 with COLOR_0).
    let mut view_base: usize = 0;
    let mut acc_base: usize = 0;

    for (i, part) in parts.iter().enumerate() {
        let mesh = &part.mesh;
        let (part_json, _end, view_count) = mesh_json(mesh, bin.len(), view_base, acc_base, i);
        view_base += view_count;
        acc_base += view_count;
        // Append binary data in the same order the views describe.
        // Positions/normals are converted Z-up -> Y-up for glTF.
        for p in &mesh.positions {
            let q = zup_to_yup(*p);
            bin.extend_from_slice(&q[0].to_le_bytes());
            bin.extend_from_slice(&q[1].to_le_bytes());
            bin.extend_from_slice(&q[2].to_le_bytes());
        }
        for n in &mesh.normals {
            let q = zup_to_yup(*n);
            bin.extend_from_slice(&q[0].to_le_bytes());
            bin.extend_from_slice(&q[1].to_le_bytes());
            bin.extend_from_slice(&q[2].to_le_bytes());
        }
        for &uv in &mesh.uvs {
            let uv = part.material.texture_uv(uv);
            bin.extend_from_slice(&uv[0].to_le_bytes());
            bin.extend_from_slice(&uv[1].to_le_bytes());
        }
        // Per-vertex colours (COLOR_0, linear — converted from sRGB like
        // baseColorFactor). Colours multiply the material colour in glTF.
        for c in &mesh.colors {
            bin.extend_from_slice(&srgb_to_linear(c[0]).to_le_bytes());
            bin.extend_from_slice(&srgb_to_linear(c[1]).to_le_bytes());
            bin.extend_from_slice(&srgb_to_linear(c[2]).to_le_bytes());
        }
        if mesh.positions.len() <= u16::MAX as usize + 1 {
            for idx in &mesh.indices {
                bin.extend_from_slice(&(*idx as u16).to_le_bytes());
            }
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
        } else {
            for idx in &mesh.indices {
                bin.extend_from_slice(&idx.to_le_bytes());
            }
        }
        if let Some(vs) = part_json.get("bufferViews").and_then(|v| v.as_array()) {
            buffer_views.extend(vs.iter().cloned());
        }
        if let Some(vs) = part_json.get("accessors").and_then(|v| v.as_array()) {
            accessors.extend(vs.iter().cloned());
        }
        if let Some(vs) = part_json.get("meshes").and_then(|v| v.as_array()) {
            meshes.extend(vs.iter().cloned());
        }
        let mat = &part.material;
        let mut mat_json = json!({
            "name": mat.name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [srgb_to_linear(mat.color[0]), srgb_to_linear(mat.color[1]), srgb_to_linear(mat.color[2]), 1.0],
                "metallicFactor": mat.metallic,
                "roughnessFactor": mat.roughness,
            },
        });
        // Procedural texture: colour image as baseColorTexture,
        // normal map as normalTexture. Texture indices are assigned
        // from `tex_index` (deduped by image content).
        if let Some(kind) = mat.texture {
            if kind.is_alpha() {
                mat_json["alphaMode"] = json!("MASK");
                mat_json["alphaCutoff"] = json!(0.45);
                mat_json["doubleSided"] = json!(true);
            }
            let (color, normal, mr) = tex_index[&(kind, mat.texture_seed)];
            mat_json["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": color });
            mat_json["normalTexture"] = json!({ "index": normal });
            if let Some(index) = mr {
                mat_json["pbrMetallicRoughness"]["metallicRoughnessTexture"] =
                    json!({ "index": index });
            }
        }
        // Emissive colour (linear, like baseColorFactor). Omitted when
        // black (the glTF default), so plain materials stay unchanged.
        if mat.emissive.iter().any(|&c| c != 0.0) {
            mat_json["emissiveFactor"] = json!([
                srgb_to_linear(mat.emissive[0]),
                srgb_to_linear(mat.emissive[1]),
                srgb_to_linear(mat.emissive[2]),
            ]);
        }
        materials.push(mat_json);
        let mut node = json!({
            "name": part.name,
            "mesh": i,
        });
        // EXT_mesh_gpu_instancing (experiment): per-instance TRS.
        // Instance matrices are Z-up; convert R_yup = C * R_zup * C^-1
        // with C: (x,y,z)->(x,z,-y), translation likewise.
        if !mesh.instances.is_empty() {
            let c = glam::Mat4::from_cols(
                glam::Vec4::new(1.0, 0.0, 0.0, 0.0),
                glam::Vec4::new(0.0, 0.0, -1.0, 0.0),
                glam::Vec4::new(0.0, 1.0, 0.0, 0.0),
                glam::Vec4::new(0.0, 0.0, 0.0, 1.0),
            );
            let mut translations: Vec<[f32; 3]> = Vec::new();
            let mut rotations: Vec<[f32; 4]> = Vec::new();
            let mut scales: Vec<[f32; 3]> = Vec::new();
            for m in &mesh.instances {
                let yup = c * *m * c.inverse();
                let (s, q, t) = yup.to_scale_rotation_translation();
                translations.push(t.to_array());
                rotations.push([q.x, q.y, q.z, q.w]);
                scales.push(s.to_array());
            }
            let mut attrs = serde_json::Map::new();
            for (name, data, ty) in [
                ("TRANSLATION", translations.iter().flat_map(|v| *v).collect::<Vec<f32>>(), "VEC3"),
                ("ROTATION", rotations.iter().flat_map(|v| *v).collect::<Vec<f32>>(), "VEC4"),
                ("SCALE", scales.iter().flat_map(|v| *v).collect::<Vec<f32>>(), "VEC3"),
            ] {
                while bin.len() % 4 != 0 { bin.push(0); }
                let view_index = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0, "byteOffset": bin.len(),
                    "byteLength": data.len() * 4,
                }));
                for v in &data { bin.extend_from_slice(&v.to_le_bytes()); }
                let acc_index = accessors.len();
                accessors.push(json!({
                    "bufferView": view_index, "componentType": 5126,
                    "count": mesh.instances.len(), "type": ty,
                }));
                attrs.insert(name.to_string(), json!(acc_index));
            }
            node["extensions"] = json!({
                "EXT_mesh_gpu_instancing": { "attributes": attrs }
            });
            // 3 TRS views/accessors were just appended; advance both bases
            // or the NEXT part's mesh_json points into this part's TRS data.
            view_base += 3;
            acc_base += 3;
        }
        nodes.push(node);
    }

    // Append the deduped procedural texture images to the BIN chunk
    // (after all mesh data). Each unique image gets its own bufferView
    // (4-byte aligned), image entry and texture entry; all share one
    // repeat/linear sampler.
    let mut images: Vec<Value> = Vec::new();
    let mut textures: Vec<Value> = Vec::new();
    for (name, png_bytes) in &unique_images {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let view_index = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": bin.len(),
            "byteLength": png_bytes.len(),
        }));
        bin.extend_from_slice(png_bytes);
        images.push(json!({
            "name": name,
            "bufferView": view_index,
            "mimeType": "image/png",
        }));
        textures.push(json!({
            "sampler": 0,
            "source": images.len() - 1,
        }));
    }

    let total_bin_len = bin.len();
    let any_instances = parts.iter().any(|p| !p.mesh.instances.is_empty());
    let mut doc = json!({
        "asset": { "version": "2.0", "generator": "atello 0.3.0" },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": total_bin_len }],
    });
    if any_instances {
        doc["extensionsUsed"] = json!(["EXT_mesh_gpu_instancing"]);
    }
    if !images.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(textures);
        doc["samplers"] = json!([{
            "magFilter": 9729,
            "minFilter": 9729,
            "wrapS": 10497,
            "wrapT": 10497,
        }]);
    }
    let json_bytes = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    // Chunks are 4-byte aligned; pad JSON with spaces, BIN with zeros.
    let json_pad = (4 - (json_bytes.len() % 4)) % 4;
    let bin_pad = (4 - (bin.len() % 4)) % 4;

    let total_len = 12
        + 8
        + json_bytes.len()
        + json_pad
        + 8
        + bin.len()
        + bin_pad;

    let mut out: Vec<u8> = Vec::with_capacity(total_len);
    out.extend_from_slice(&0x46546C67u32.to_le_bytes()); // "glTF"
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    // JSON chunk.
    out.extend_from_slice(&((json_bytes.len() + json_pad) as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); // "JSON"
    out.extend_from_slice(&json_bytes);
    out.extend(std::iter::repeat(b' ').take(json_pad));
    // BIN chunk.
    out.extend_from_slice(&((bin.len() + bin_pad) as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes()); // "BIN\0"
    out.extend_from_slice(&bin);
    out.extend(std::iter::repeat(0u8).take(bin_pad));

    fs::write(path, &out).map_err(|e| e.to_string())?;
    Ok(())
}

/// Write a scene to a binary `.stl` file (one solid per part, merged).
pub fn write_stl(scene: &Scene, path: &Path) -> Result<(), String> {
    let parts = scene.exported();
    if parts.is_empty() {
        return Err("nothing to export (no non-local parts)".to_string());
    }
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"Atello 0.3.0 binary STL");
    out.resize(80, 0);
    let total_tris: u32 = parts.iter()
        .map(|p| (p.mesh.face_count() * p.mesh.instances.len().max(1)) as u32).sum();
    out.extend_from_slice(&total_tris.to_le_bytes());
    for part in parts {
        let baked = part.mesh.bake();
        let m = &baked;
        for tri in m.indices.chunks_exact(3) {
            let a = zup_to_yup(m.positions[tri[0] as usize]);
            let b = zup_to_yup(m.positions[tri[1] as usize]);
            let c = zup_to_yup(m.positions[tri[2] as usize]);
            let n = zup_to_yup(m.normals[tri[0] as usize]);
            for v in [n, a, b, c] {
                out.extend_from_slice(&v[0].to_le_bytes());
                out.extend_from_slice(&v[1].to_le_bytes());
                out.extend_from_slice(&v[2].to_le_bytes());
            }
            out.extend_from_slice(&0u16.to_le_bytes());
        }
    }
    fs::write(path, &out).map_err(|e| e.to_string())?;
    Ok(())
}

/// Write a scene to a text `.obj` file (one object per part).
pub fn write_obj(scene: &Scene, path: &Path) -> Result<(), String> {
    let parts = scene.exported();
    if parts.is_empty() {
        return Err("nothing to export (no non-local parts)".to_string());
    }
    let mut text = String::new();
    text.push_str("# Atello 0.3.0\n");
    let mut vbase = 1usize;
    for part in parts {
        let baked = part.mesh.bake();
        let m = &baked;
        text.push_str(&format!("o {}\n", part.name));
        for p in &m.positions {
            let q = zup_to_yup(*p);
            text.push_str(&format!("v {} {} {}\n", q[0], q[1], q[2]));
        }
        for n in &m.normals {
            let q = zup_to_yup(*n);
            text.push_str(&format!("vn {} {} {}\n", q[0], q[1], q[2]));
        }
        for tri in m.indices.chunks_exact(3) {
            let a = tri[0] as usize + vbase;
            let b = tri[1] as usize + vbase;
            let c = tri[2] as usize + vbase;
            text.push_str(&format!("f {a}//{a} {b}//{b} {c}//{c}\n"));
        }
        vbase += m.positions.len();
    }
    fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(())
}

/// Dispatch on file extension: `.glb` | `.stl` | `.obj`.
pub fn write_file(scene: &Scene, path: &Path) -> Result<(), String> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("glb") => write_glb(scene, path),
        Some("stl") => write_stl(scene, path),
        Some("obj") => write_obj(scene, path),
        Some(other) => Err(format!("unsupported export format '.{other}' (want .glb, .stl or .obj)")),
        None => Err("export path needs an extension (.glb, .stl or .obj)".to_string()),
    }
}
