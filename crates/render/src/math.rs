//! Formulas in TeX, drawn as SVG without fonts: every letter is a path.

use ratex_layout::{LayoutOptions, layout, to_display_list};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::{color::Color, math_style::MathStyle};

/// The most TeX that is worth drawing.
pub const LONGEST: usize = 50 << 10;
/// Deeper nesting could use up the stack.
const DEEPEST: usize = 100;
const PADDING: f64 = 2.;

/// A formula as a drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    pub svg: String,
    /// How much of the height is below the line that letters stand on.
    pub below: f32,
}

/// The TeX without the signs that GitHub leaves around it: `$…$`, `$$…$$` or `` $`…`$ ``.
pub fn bare(tex: &str) -> &str {
    let tex = tex.trim();
    for (start, end) in [("$$", "$$"), ("$`", "`$"), ("$", "$"), ("\\[", "\\]"), ("\\(", "\\)")] {
        if let Some(inner) = tex.strip_prefix(start).and_then(|t| t.strip_suffix(end)) {
            return inner.trim();
        }
    }
    tex
}

/// Draws a formula. `size` is the font size in points, `rgb` the color of the text, and `display`
/// is for formulas on a line of their own.
pub fn draw(tex: &str, display: bool, size: f32, rgb: u32) -> Result<Formula, String> {
    let tex = bare(tex);
    if tex.len() > LONGEST {
        return Err("it is too long".into());
    }
    if depth(tex) > DEEPEST {
        return Err("it is nested too deeply".into());
    }
    let nodes = ratex_parser::parser::parse(tex).map_err(|e| e.to_string())?;
    let part = |shift: u32| (rgb >> shift & 0xff) as f32 / 255.;
    let options = LayoutOptions::default()
        .with_style(if display { MathStyle::Display } else { MathStyle::Text })
        .with_color(Color { r: part(16), g: part(8), b: part(0), a: 1. });
    let list = to_display_list(&layout(&nodes, &options));
    if list.items.is_empty() {
        return Err("it is empty".into());
    }
    let options = SvgOptions {
        font_size: size.into(),
        padding: PADDING,
        stroke_width: f64::from(size) * 0.04,
        embed_glyphs: true,
        font_dir: String::new(),
    };
    let svg = render_to_svg_with_color_syntax(&list, &options, SvgColorSyntax::Rgb);
    // ratex gives the size in `pt`, which are a third larger than the points on a screen.
    let (head, body) = svg.split_once('>').ok_or("it has no picture")?;
    let svg = format!("{}>{body}", head.replace("pt\"", "\""));
    Ok(Formula { svg, below: (list.depth * f64::from(size) + PADDING) as f32 })
}

/// How deep brackets and environments go.
fn depth(tex: &str) -> usize {
    let (mut now, mut most) = (0_usize, 0);
    // `^^^^` and `\sqrt\sqrt` nest without any brackets.
    let mut run = 0;
    for (i, c) in tex.char_indices() {
        match c {
            '{' | '[' => now += 1,
            '}' | ']' => now = now.saturating_sub(1),
            '\\' if tex[i..].starts_with("\\left") || tex[i..].starts_with("\\begin") => now += 1,
            '\\' if tex[i..].starts_with("\\right") || tex[i..].starts_with("\\end") => now = now.saturating_sub(1),
            _ => {}
        }
        run = if c.is_ascii_alphabetic() || matches!(c, '\\' | '^' | '_') { run + 1 } else { 0 };
        most = most.max(now).max(run / 10);
    }
    most
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_become_paths_in_the_color_of_the_text() {
        let formula = draw(r"$$\frac{a}{\sqrt{b}} + \text{if } x$$", true, 17., 0xf0_f6fc).unwrap();
        assert!(formula.svg.starts_with("<svg") && formula.svg.contains("<path"));
        assert!(!formula.svg.contains("<text"), "a font would have to be there");
        assert!(formula.svg.contains("rgb(240,246,252)"), "{}", &formula.svg[..400]);
        assert!(!formula.svg.contains("pt\""), "{}", &formula.svg[..400]);
        assert!(formula.below > 5.);
        let flat = draw("x", false, 17., 0).unwrap();
        assert!(flat.below < 3.);
    }

    #[test]
    fn signs_around_the_formula_go() {
        for tex in ["$x$", "$$x$$", "$`x`$", " $$\nx\n$$ ", "x"] {
            assert_eq!(bare(tex), "x", "{tex}");
        }
    }

    #[test]
    fn what_cannot_be_drawn_says_why() {
        for tex in ["\\undefinedcommand{x}", "\\frac{a", "", "$$ $$"] {
            assert!(draw(tex, true, 17., 0).is_err(), "{tex}");
        }
        for deep in ["{".repeat(40_000), "\\sqrt".repeat(9000), "x^".repeat(9000), "\\left(".repeat(8000)] {
            assert!(draw(&deep, true, 17., 0).is_err());
        }
        assert!(draw(&"x+".repeat(LONGEST), true, 17., 0).is_err());
    }
}
