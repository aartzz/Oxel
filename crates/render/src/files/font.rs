//! A font as a sheet of its letters, drawn as outlines.

use std::fmt::Write;

use ttf_parser::{Face, GlyphId, OutlineBuilder, name_id};

const WIDTH: f32 = 960.;
const MARGIN: f32 = 32.;
const SAMPLE: &str = "The quick brown fox jumps over the lazy dog";
const SIZES: [f32; 6] = [12., 16., 24., 36., 48., 72.];
/// Letters of the grid below the samples.
const GLYPHS: usize = 240;
const CELL: f32 = 56.;
/// The most outline that is drawn, in bytes of SVG.
const LONGEST: usize = 4 << 20;

#[derive(Debug, PartialEq)]
pub struct Sheet {
    pub svg: String,
    pub name: String,
    pub glyphs: u16,
}

/// Writes outlines into the path of an SVG, moved and scaled.
struct Pen<'a> {
    out: &'a mut String,
    x: f32,
    y: f32,
    scale: f32,
}

impl Pen<'_> {
    fn add(&mut self, sign: char, points: &[(f32, f32)]) {
        self.out.push(sign);
        for (x, y) in points {
            let _ = write!(self.out, "{:.2} {:.2} ", self.x + x * self.scale, self.y - y * self.scale);
        }
    }
}

impl OutlineBuilder for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add('M', &[(x, y)]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add('L', &[(x, y)]);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.add('Q', &[(x1, y1), (x, y)]);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.add('C', &[(x1, y1), (x2, y2), (x, y)]);
    }
    fn close(&mut self) {
        self.out.push('Z');
    }
}

fn name(face: &Face<'_>) -> String {
    let find = |id| face.names().into_iter().filter(|n| n.name_id == id).find_map(|n| n.to_string());
    find(name_id::FULL_NAME).or_else(|| find(name_id::FAMILY)).unwrap_or_else(|| "Font without a name".into())
}

/// Draws a TTF or OTF, or the first font of a collection. `color` is `0xRRGGBB`.
pub fn sheet(bytes: &[u8], color: u32) -> Result<Sheet, String> {
    let face = Face::parse(bytes, 0).map_err(|e| format!("This font can't be read: {e}."))?;
    let em = f32::from(face.units_per_em().max(1));
    let mut paths = String::new();
    let draw = |glyph: GlyphId, x: f32, y: f32, size: f32, paths: &mut String| {
        if paths.len() < LONGEST {
            face.outline_glyph(glyph, &mut Pen { out: paths, x, y, scale: size / em });
        }
        f32::from(face.glyph_hor_advance(glyph).unwrap_or_default()) * size / em
    };
    let mut y = MARGIN;
    if SAMPLE.chars().filter(|c| face.glyph_index(*c).is_some()).count() > SAMPLE.len() / 2 {
        for size in SIZES {
            y += size * 1.3;
            let mut x = MARGIN;
            for glyph in SAMPLE.chars().filter_map(|c| face.glyph_index(c)) {
                if x > WIDTH - MARGIN - size {
                    break;
                }
                x += draw(glyph, x, y, size, &mut paths);
            }
        }
        y += MARGIN;
    }
    // Every letter that can be typed, or whatever is in there, as in a font of icons.
    let mut letters: Vec<GlyphId> = vec![];
    for table in face.tables().cmap.into_iter().flat_map(|cmap| cmap.subtables).filter(|t| t.is_unicode()) {
        table.codepoints(|code| {
            if letters.len() < GLYPHS
                && let Some(glyph) =
                    char::from_u32(code).filter(|c| !c.is_whitespace()).and_then(|c| face.glyph_index(c))
                && face.glyph_bounding_box(glyph).is_some()
                && !letters.contains(&glyph)
            {
                letters.push(glyph);
            }
        });
    }
    let columns = ((WIDTH - 2. * MARGIN) / CELL) as usize;
    for (i, glyph) in letters.iter().enumerate() {
        let (column, row) = (i % columns, i / columns);
        let (left, line) = (MARGIN + column as f32 * CELL, y + (row as f32 + 0.75) * CELL);
        draw(*glyph, left, line, CELL * 0.6, &mut paths);
    }
    if paths.is_empty() {
        return Err("This font has no letters that can be drawn.".into());
    }
    let height = y + letters.len().div_ceil(columns) as f32 * CELL + MARGIN;
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{WIDTH}' height='{height}'><path fill='#{:06x}' d='{paths}'/></svg>",
        color & 0xff_ffff
    );
    Ok(Sheet { svg, name: name(&face), glyphs: face.number_of_glyphs() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FONT: &[u8] = include_bytes!("../../../testkit/src/demo/samples/dial.ttf");

    #[test]
    fn a_font_becomes_a_sheet() {
        let sheet = sheet(FONT, 0x1f_2328).unwrap();
        assert!(sheet.svg.contains("#1f2328") && sheet.svg.contains('Z'));
        assert!(sheet.glyphs > 0 && !sheet.name.is_empty());
        roxmltree::Document::parse(&sheet.svg).unwrap();
    }

    #[test]
    fn a_broken_font_gives_a_message() {
        assert!(sheet(b"", 0).is_err());
        for part in 0..40 {
            let _ = sheet(&FONT[..FONT.len() * part / 40], 0);
            let mut bytes = FONT.to_vec();
            let at = bytes.len() * part / 40;
            bytes[at] ^= 0xff;
            let _ = sheet(&bytes, 0);
        }
    }
}
