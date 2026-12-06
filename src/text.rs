//! Built-in bitmap text: the `text("...", size=, depth=)` primitive.
//!
//! The font is embedded in the binary as data — no external font files.
//! Each glyph is a 5x7 bitmap (rows top to bottom, `'1'` = on). A run of
//! consecutive on-pixels in one row becomes a single thin box, so a glyph
//! is real extruded geometry (flat boxes, `depth` thick), not a texture.
//!
//! Layout: glyphs read along +X, up is +Z, the text faces +/-Y. The
//! origin is the baseline at the left edge of the first glyph: x spans
//! `0 .. text_width`, z spans `0 .. size`. Advance per glyph is 6
//! pixels (5 + 1 gap); the last glyph has no trailing gap, so
//! `text_width = (6 * n - 1) * size / 7` for `n` characters.
//! Lowercase letters are uppercased; anything outside the table below
//! is an error (never a panic).

use crate::geom;
use crate::mesh::Mesh;

/// Glyph grid: 5 columns, 7 rows.
pub const GLYPH_COLS: usize = 5;
pub const GLYPH_ROWS: usize = 7;
/// Columns advanced per character (5 glyph + 1 gap).
pub const GLYPH_ADVANCE: usize = 6;

/// Bitmap rows for one character, top row first. `'1'` = on, `'0'` = off.
/// Returns `None` for characters the font does not cover.
pub fn glyph_rows(c: char) -> Option<[&'static str; GLYPH_ROWS]> {
    // Lowercase maps to the uppercase glyph.
    let c = c.to_ascii_uppercase();
    Some(match c {
        'A' => [
            "01110", "10001", "10001", "11111", "10001", "10001", "10001",
        ],
        'B' => [
            "11110", "10001", "10001", "11110", "10001", "10001", "11110",
        ],
        'C' => [
            "01111", "10000", "10000", "10000", "10000", "10000", "01111",
        ],
        'D' => [
            "11110", "10001", "10001", "10001", "10001", "10001", "11110",
        ],
        'E' => [
            "11111", "10000", "10000", "11110", "10000", "10000", "11111",
        ],
        'F' => [
            "11111", "10000", "10000", "11110", "10000", "10000", "10000",
        ],
        'G' => [
            "01111", "10000", "10000", "10111", "10001", "10001", "01110",
        ],
        'H' => [
            "10001", "10001", "10001", "11111", "10001", "10001", "10001",
        ],
        'I' => [
            "11111", "00100", "00100", "00100", "00100", "00100", "11111",
        ],
        'J' => [
            "00111", "00001", "00001", "00001", "00001", "10001", "01110",
        ],
        'K' => [
            "10001", "10010", "10100", "11000", "10100", "10010", "10001",
        ],
        'L' => [
            "10000", "10000", "10000", "10000", "10000", "10000", "11111",
        ],
        'M' => [
            "10001", "11011", "10101", "10101", "10001", "10001", "10001",
        ],
        'N' => [
            "10001", "11001", "10101", "10011", "10001", "10001", "10001",
        ],
        'O' => [
            "01110", "10001", "10001", "10001", "10001", "10001", "01110",
        ],
        'P' => [
            "11110", "10001", "10001", "11110", "10000", "10000", "10000",
        ],
        'Q' => [
            "01110", "10001", "10001", "10001", "10101", "10010", "01101",
        ],
        'R' => [
            "11110", "10001", "10001", "11110", "10100", "10010", "10001",
        ],
        'S' => [
            "01111", "10000", "10000", "01110", "00001", "00001", "11110",
        ],
        'T' => [
            "11111", "00100", "00100", "00100", "00100", "00100", "00100",
        ],
        'U' => [
            "10001", "10001", "10001", "10001", "10001", "10001", "01110",
        ],
        'V' => [
            "10001", "10001", "10001", "10001", "10001", "01010", "00100",
        ],
        'W' => [
            "10001", "10001", "10001", "10101", "10101", "11011", "10001",
        ],
        'X' => [
            "10001", "10001", "01010", "00100", "01010", "10001", "10001",
        ],
        'Y' => [
            "10001", "10001", "01010", "00100", "00100", "00100", "00100",
        ],
        'Z' => [
            "11111", "00001", "00010", "00100", "01000", "10000", "11111",
        ],
        '0' => [
            "01110", "10001", "10011", "10101", "11001", "10001", "01110",
        ],
        '1' => [
            "00100", "01100", "00100", "00100", "00100", "00100", "01110",
        ],
        '2' => [
            "01110", "10001", "00001", "00010", "00100", "01000", "11111",
        ],
        '3' => [
            "11110", "00001", "00001", "01110", "00001", "00001", "11110",
        ],
        '4' => [
            "00010", "00110", "01010", "10010", "11111", "00010", "00010",
        ],
        '5' => [
            "11111", "10000", "11110", "00001", "00001", "10001", "01110",
        ],
        '6' => [
            "01110", "10000", "10000", "11110", "10001", "10001", "01110",
        ],
        '7' => [
            "11111", "00001", "00010", "00010", "00100", "00100", "00100",
        ],
        '8' => [
            "01110", "10001", "10001", "01110", "10001", "10001", "01110",
        ],
        '9' => [
            "01110", "10001", "10001", "01111", "00001", "00001", "01110",
        ],
        ' ' => [
            "00000", "00000", "00000", "00000", "00000", "00000", "00000",
        ],
        '-' => [
            "00000", "00000", "00000", "01110", "00000", "00000", "00000",
        ],
        '.' => [
            "00000", "00000", "00000", "00000", "00000", "00000", "00100",
        ],
        ',' => [
            "00000", "00000", "00000", "00000", "00000", "00100", "01000",
        ],
        '/' => [
            "00001", "00010", "00010", "00100", "00100", "01000", "10000",
        ],
        '\'' => [
            "00100", "00100", "00000", "00000", "00000", "00000", "00000",
        ],
        '!' => [
            "00100", "00100", "00100", "00100", "00100", "00000", "00100",
        ],
        '?' => [
            "01110", "10001", "00001", "00010", "00100", "00000", "00100",
        ],
        '(' => [
            "00010", "00100", "00100", "00100", "00100", "00100", "00010",
        ],
        ')' => [
            "01000", "00100", "00100", "00100", "00100", "00100", "01000",
        ],
        ':' => [
            "00000", "00100", "00000", "00000", "00000", "00100", "00000",
        ],
        ';' => [
            "00000", "00100", "00000", "00000", "00000", "00100", "01000",
        ],
        '+' => [
            "00000", "00100", "00100", "01110", "00100", "00100", "00000",
        ],
        '=' => [
            "00000", "00000", "01110", "00000", "01110", "00000", "00000",
        ],
        _ => return None,
    })
}

/// Characters the built-in font covers, for error messages.
pub const SUPPORTED: &str = "A-Z 0-9 space - . , / ' ! ? ( ) : ; + =";

/// Width of `text` at glyph height `size` (metres): `(6*n - 1) * size/7`
/// for `n` characters, `0` for the empty string. Validates the characters.
pub fn text_width(text: &str, size: f32) -> Result<f32, String> {
    if size <= 0.0 {
        return Err(format!("text: size must be > 0, got {size}"));
    }
    let n = text.chars().count();
    for c in text.chars() {
        if glyph_rows(c).is_none() {
            return Err(format!(
                "text: unsupported character '{c}' (supported: {SUPPORTED})"
            ));
        }
    }
    if n == 0 {
        return Ok(0.0);
    }
    Ok((GLYPH_ADVANCE * n - 1) as f32 * size / GLYPH_ROWS as f32)
}

/// Build a text mesh: `size` is the glyph height in metres, `depth` the
/// extrusion thickness (along Y). Origin at the baseline, left edge of
/// the first glyph; x spans `0 .. text_width`, z spans `0 .. size`.
/// The empty string yields a valid empty mesh (0 faces).
pub fn text_mesh(text: &str, size: f32, depth: f32) -> Result<Mesh, String> {
    if depth <= 0.0 {
        return Err(format!("text: depth must be > 0, got {depth}"));
    }
    let _w = text_width(text, size)?;
    let mut mesh = Mesh::new();
    if text.is_empty() {
        return Ok(mesh);
    }
    let px = size / GLYPH_ROWS as f32; // one pixel, in metres
    let mut cursor = 0.0f32; // x of the current glyph's left edge
    for c in text.chars() {
        let rows = glyph_rows(c).expect("validated by text_width");
        for (r, row) in rows.iter().enumerate() {
            let bytes = row.as_bytes();
            debug_assert_eq!(bytes.len(), GLYPH_COLS);
            // Merge each run of on-pixels into one box.
            let mut col = 0;
            while col < GLYPH_COLS {
                if bytes[col] != b'1' {
                    col += 1;
                    continue;
                }
                let start = col;
                while col < GLYPH_COLS && bytes[col] == b'1' {
                    col += 1;
                }
                let run = (col - start) as f32;
                let cx = cursor + (start as f32 + run / 2.0) * px;
                // Row 0 is the top: z centre is size - (r + 0.5) * px.
                let cz = size - (r as f32 + 0.5) * px;
                let bar = geom::box_mesh(run * px, depth, px);
                mesh.append(&bar.translated(cx, 0.0, cz));
            }
        }
        cursor += GLYPH_ADVANCE as f32 * px;
    }
    Ok(mesh)
}
