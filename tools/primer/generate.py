#!/usr/bin/env python3
"""Generate crates/ui/src/theme/palettes.rs and crates/ui/src/icons.rs."""

from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
PRIMER_DIR = ROOT / "tools" / "primer"
THEMES_DIR = PRIMER_DIR / "themes"
TOKENS_FILE = PRIMER_DIR / "tokens.txt"
OCTICONS_DIR = ROOT / "crates" / "ui" / "assets" / "octicons"
PALETTES_OUT = ROOT / "crates" / "ui" / "src" / "theme" / "palettes.rs"
ICONS_OUT = ROOT / "crates" / "ui" / "src" / "icons.rs"

VAR_DECL_RE = re.compile(r"--([A-Za-z0-9_-]+)\s*:\s*([^;]+);")
VAR_REF_RE = re.compile(r"^var\(\s*--([A-Za-z0-9_-]+)\s*\)$")
COMMENT_RE = re.compile(r"/\*.*?\*/", re.DOTALL)
RGB_RE = re.compile(r"^rgba?\(\s*([^)]+)\s*\)$", re.IGNORECASE)

RUST_KEYWORDS = {
    "Self",
    "as", "async", "await", "break", "const", "continue", "crate", "dyn",
    "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in",
    "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "static", "struct", "super", "trait", "true", "type", "unsafe",
    "use", "where", "while", "abstract", "become", "box", "do", "final",
    "gen", "macro", "override", "priv", "try", "typeof", "unsized", "virtual",
    "yield",
}


def token_to_field(token: str) -> str:
    s = token.replace("Color", "")
    s = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", s)
    s = re.sub(r"([A-Z]+)([A-Z][a-z])", r"\1_\2", s)
    return s.replace("-", "_").lower()


def theme_name(theme_id: str) -> str:
    hc = theme_id.endswith("-high-contrast")
    base = theme_id.removesuffix("-high-contrast")
    mode, _, variant = base.partition("-")
    mode_label = mode.capitalize()
    variants = {
        "": "high contrast" if hc else "default",
        "dimmed": "dimmed",
        "colorblind": "Protanopia & Deuteranopia",
        "tritanopia": "Tritanopia",
    }
    label = variants.get(variant, variant.replace("-", " "))
    if variant and hc:
        label = f"{label} high contrast"
    return f"{mode_label} {label}"


def parse_css_vars(path: Path) -> dict[str, str]:
    text = COMMENT_RE.sub("", path.read_text(encoding="utf-8"))
    variables: dict[str, str] = {}
    for match in VAR_DECL_RE.finditer(text):
        name, value = match.group(1), match.group(2).strip()
        if name not in variables:
            variables[name] = value
    return variables


def parse_channel(raw: str) -> int:
    raw = raw.strip()
    if raw.endswith("%"):
        val = round(float(raw[:-1]) * 255 / 100)
    else:
        val = round(float(raw))
    if not 0 <= val <= 255:
        raise ValueError(f"channel out of range: {raw}")
    return val


def parse_alpha(raw: str) -> int:
    raw = raw.strip()
    if raw.endswith("%"):
        val = round(float(raw[:-1]) * 255 / 100)
    else:
        val = round(float(raw) * 255)
    if not 0 <= val <= 255:
        raise ValueError(f"alpha out of range: {raw}")
    return val


def parse_color(value: str) -> int:
    v = value.strip()
    if v.lower() == "transparent":
        return 0x00000000
    if v.startswith("#"):
        h = v[1:]
        if len(h) == 3:
            r, g, b = (int(c * 2, 16) for c in h)
            a = 0xFF
        elif len(h) == 4:
            r, g, b, a = (int(c * 2, 16) for c in h)
        elif len(h) == 6:
            r, g, b = int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)
            a = 0xFF
        elif len(h) == 8:
            r, g, b, a = (int(h[i : i + 2], 16) for i in (0, 2, 4, 6))
        else:
            raise ValueError(f"invalid hex color: {v}")
        return (r << 24) | (g << 16) | (b << 8) | a
    m = RGB_RE.match(v)
    if m:
        body = m.group(1)
        if "," in body:
            parts = [p.strip() for p in body.split(",")]
        else:
            rgb_part, _, alpha_part = body.partition("/")
            parts = rgb_part.split() + ([alpha_part.strip()] if alpha_part else [])
        if len(parts) not in (3, 4):
            raise ValueError(f"invalid rgb(a) color: {v}")
        r, g, b = (parse_channel(p) for p in parts[:3])
        a = parse_alpha(parts[3]) if len(parts) == 4 else 0xFF
        return (r << 24) | (g << 16) | (b << 8) | a
    raise ValueError(f"unrecognized color: {v}")


def resolve_token(
    variables: dict[str, str], token: str, theme_id: str, seen: tuple[str, ...] = ()
) -> int:
    if token in seen:
        raise ValueError(f"cycle resolving --{token} in theme {theme_id}")
    if token not in variables:
        raise ValueError(f"missing token --{token} in theme {theme_id}")
    raw = variables[token]
    m = VAR_REF_RE.match(raw)
    if m:
        return resolve_token(variables, m.group(1), theme_id, seen + (token,))
    try:
        return parse_color(raw)
    except ValueError as err:
        raise ValueError(
            f"failed to parse --{token} = {raw!r} in theme {theme_id}: {err}"
        ) from err


def generate_palettes() -> None:
    tokens = [
        line.strip()
        for line in TOKENS_FILE.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    # "token as field" gives a color a name of ours, for a second field with the same one.
    named = [token.partition(" as ") for token in tokens]
    fields = [(token, name or token_to_field(token)) for token, _, name in named]

    css_files = sorted(
        THEMES_DIR.glob("*.css"),
        key=lambda p: (p.stem.startswith("dark"), p.stem not in ("light", "dark"), p.stem),
    )

    lines = [
        "//! Generated by tools/primer/generate.py from GitHub Primer (MIT). Do not edit.",
        "",
        "/// One GitHub theme. Colors are 0xRRGGBBAA.",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]",
        "pub struct Palette {",
        "    /// The file name GitHub uses, such as `dark-dimmed`.",
        "    pub id: &'static str,",
        '    /// Shown in settings, such as "Dark dimmed".',
        "    pub name: &'static str,",
        "    pub dark: bool,",
    ]
    for _, field in fields:
        lines.append(f"    pub {field}: u32,")
    lines.append("}")
    lines.append("")
    lines.append("pub static PALETTES: &[Palette] = &[")

    for css_path in css_files:
        theme_id = css_path.stem
        variables = parse_css_vars(css_path)
        dark = "true" if theme_id.startswith("dark") else "false"
        lines.append("    Palette {")
        lines.append(f'        id: "{theme_id}",')
        lines.append(f'        name: "{theme_name(theme_id)}",')
        lines.append(f"        dark: {dark},")
        for token, field in fields:
            color = resolve_token(variables, token, theme_id)
            lines.append(f"        {field}: 0x{color:08x},")
        lines.append("    },")

    lines.append("];")
    lines.append("")

    PALETTES_OUT.parent.mkdir(parents=True, exist_ok=True)
    PALETTES_OUT.write_text("\n".join(lines), encoding="utf-8")


def stem_to_variant(stem: str) -> str:
    parts = [p for p in re.split(r"[^A-Za-z0-9]+", stem) if p]
    name = "".join(p[:1].upper() + p[1:] for p in parts)
    if not name or name[0].isdigit() or name in RUST_KEYWORDS:
        name = f"Icon{name}"
    return name


def generate_icons() -> None:
    icons = sorted(
        ((stem_to_variant(p.stem), p.name) for p in OCTICONS_DIR.glob("*.svg")),
        key=lambda item: item[0],
    )

    lines = [
        "//! Generated by tools/primer/generate.py from GitHub Octicons (MIT). Do not edit.",
        "",
        "/// GitHub's 16px icons.",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]",
        "pub enum Octicon {",
    ]
    for variant, _ in icons:
        lines.append(f"    {variant},")
    lines.append("}")
    lines.append("")
    lines.append("impl Octicon {")
    lines.append("    /// The asset path, such as `octicons/alert.svg`.")
    lines.append("    pub const fn path(self) -> &'static str {")
    lines.append("        match self {")
    for variant, filename in icons:
        lines.append(f'            Self::{variant} => "octicons/{filename}",')
    lines.append("        }")
    lines.append("    }")
    lines.append("}")
    lines.append("")
    lines.append("/// The SVG for an asset path, or None if it isn't an octicon.")
    lines.append("pub fn svg(path: &str) -> Option<&'static [u8]> {")
    lines.append("    match path {")
    for _, filename in icons:
        lines.append(
            f'        "octicons/{filename}" => Some(include_bytes!("../assets/octicons/{filename}")),'
        )
    lines.append("        _ => None,")
    lines.append("    }")
    lines.append("}")
    lines.append("")

    ICONS_OUT.write_text("\n".join(lines), encoding="utf-8")


def main() -> None:
    generate_palettes()
    generate_icons()
    subprocess.run(
        ["rustfmt", "--edition", "2024", str(PALETTES_OUT), str(ICONS_OUT)],
        check=True,
    )


if __name__ == "__main__":
    try:
        main()
    except Exception as err:
        print(f"error: {err}", file=sys.stderr)
        sys.exit(1)
