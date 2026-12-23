//! Parse a single CSS color written inside a Markdown code span, for GitHub's color dots.

/// Return `0xRRGGBB` when `code` is exactly one hex, `rgb(...)`, or `hsl(...)` color.
pub fn color(code: &str) -> Option<u32> {
    if !code.is_ascii() {
        return None;
    }
    if let Some(hex) = code.strip_prefix('#') {
        return parse_hex(hex);
    }
    let inner = code.strip_suffix(')')?;
    if inner.len() >= 4 && inner[..4].eq_ignore_ascii_case("rgb(") {
        return parse_rgb(&inner[4..]);
    }
    if inner.len() >= 4 && inner[..4].eq_ignore_ascii_case("hsl(") {
        return parse_hsl(&inner[4..]);
    }
    None
}

fn parse_hex(hex: &str) -> Option<u32> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok(),
        3 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            let r = (v >> 8) & 0xf;
            let g = (v >> 4) & 0xf;
            let b = v & 0xf;
            Some(((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11))
        }
        _ => None,
    }
}

fn split_three(inner: &str) -> Option<(&str, &str, &str)> {
    let mut parts = inner.split(',');
    let a = parts.next()?.trim_end_matches(' ');
    let b = parts.next()?.trim_matches(' ');
    let c = parts.next()?.trim_start_matches(' ');
    parts.next().is_none().then_some((a, b, c))
}

fn parse_digits(s: &str) -> Option<u16> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse_rgb(inner: &str) -> Option<u32> {
    let (r, g, b) = split_three(inner)?;
    let r = u8::try_from(parse_digits(r)?).ok()?;
    let g = u8::try_from(parse_digits(g)?).ok()?;
    let b = u8::try_from(parse_digits(b)?).ok()?;
    Some(((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
}

fn parse_percent(s: &str) -> Option<u8> {
    let num = parse_digits(s.strip_suffix('%')?)?;
    (num <= 100).then_some(num as u8)
}

fn parse_hsl(inner: &str) -> Option<u32> {
    let (h, s, l) = split_three(inner)?;
    let h = parse_digits(h)?;
    if h > 360 {
        return None;
    }
    let s = parse_percent(s)?;
    let l = parse_percent(l)?;
    Some(hsl_to_rgb(h, s, l))
}

fn hsl_to_rgb(h: u16, s: u8, l: u8) -> u32 {
    let h = (h % 360) as f64 / 60.0;
    let s = s as f64 / 100.0;
    let l = l as f64 / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h as u8 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u32;
    (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors() {
        assert_eq!(color("#0969da"), Some(0x0969da));
        assert_eq!(color("#0969DA"), Some(0x0969da));
        assert_eq!(color("#fff"), Some(0xffffff));
        assert_eq!(color("#F0a"), Some(0xff00aa));
        assert_eq!(color("#000"), Some(0x000000));
    }

    #[test]
    fn rgb_colors() {
        assert_eq!(color("rgb(9, 105, 218)"), Some(0x0969da));
        assert_eq!(color("RGB(9,105,218)"), Some(0x0969da));
        assert_eq!(color("rgb(0 , 255 , 128)"), Some(0x00ff80));
    }

    #[test]
    fn hsl_colors() {
        assert_eq!(color("hsl(212, 92%, 45%)"), Some(0x096cdc));
        assert_eq!(color("HSL(0,100%,50%)"), Some(0xff0000));
        assert_eq!(color("hsl(360, 100%, 50%)"), Some(0xff0000));
        assert_eq!(color("hsl(120, 100%, 50%)"), Some(0x00ff00));
        assert_eq!(color("hsl(240, 100%, 50%)"), Some(0x0000ff));
        assert_eq!(color("hsl(0, 0%, 0%)"), Some(0x000000));
        assert_eq!(color("hsl(0, 0%, 100%)"), Some(0xffffff));
    }

    #[test]
    fn rejects_invalid_inputs() {
        for bad in [
            "",
            "é",
            "#",
            "#12",
            "#1234",
            "#12345",
            "#1234567",
            "#gggggg",
            "#0969da ",
            " #0969da",
            "rgb(256,0,0)",
            "rgb(-1, 0, 0)",
            "rgb(+1, 0, 0)",
            "rgb(1, 2)",
            "rgb(1, 2, 3, 4)",
            "rgb( 1, 2, 3)",
            "rgb(1, 2, 3 )",
            "hsl(361, 50%, 50%)",
            "hsl(212, 101%, 45%)",
            "hsl(212, 92, 45%)",
            "hsl(212, 92%, 45%) ",
            "red",
        ] {
            assert_eq!(color(bad), None, "expected None for {bad:?}");
        }
    }
}
