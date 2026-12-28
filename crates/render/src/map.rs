//! GeoJSON and TopoJSON maps, drawn as SVG shapes on a plain background. Nothing is loaded or run.

use std::fmt::Write as _;

use serde_json::{Map, Value};

/// The most JSON that is worth drawing.
pub const LONGEST: usize = 50 << 10;

const WIDTH: f64 = 720.0;
const HEIGHT: f64 = 400.0;
const PADDING: f64 = 24.0;
const MAX_LAT: f64 = 85.0511;
const MAX_DEPTH: usize = 16;
const MAX_POSITIONS: usize = 100_000;

/// Colors as 0xRRGGBB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Colors {
    pub background: u32,
    pub line: u32,
}

/// Draws a GeoJSON or TopoJSON map as an SVG string.
pub fn draw(source: &str, colors: Colors) -> Result<String, String> {
    if source.len() > LONGEST {
        return Err("it is too long".into());
    }
    let value: Value = serde_json::from_str(source).map_err(|_| "it is not valid JSON".to_string())?;
    let obj = value.as_object().ok_or_else(|| "it is not a JSON object".to_string())?;
    let kind = obj.get("type").and_then(Value::as_str).ok_or_else(|| "it has no geometry type".to_string())?;

    let mut scene = Scene::default();
    if kind == "Topology" {
        collect_topology(obj, &mut scene)?;
    } else {
        collect_geojson(obj, Style::default(), 0, &mut scene)?;
    }

    if scene.is_empty() {
        return Err("there is nothing on it".into());
    }
    Ok(render_svg(&scene, colors))
}

#[derive(Clone, Copy, Default)]
struct Style {
    stroke: Option<u32>,
    fill: Option<u32>,
    marker: Option<u32>,
}

#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

struct PolygonShape {
    rings: Vec<Vec<Point>>,
    style: Style,
}

struct LineShape {
    points: Vec<Point>,
    style: Style,
}

struct PointShape {
    point: Point,
    style: Style,
}

#[derive(Default)]
struct Scene {
    polygons: Vec<PolygonShape>,
    lines: Vec<LineShape>,
    points: Vec<PointShape>,
    positions: usize,
}

impl Scene {
    fn count_position(&mut self) -> Result<(), String> {
        if self.positions >= MAX_POSITIONS {
            return Err("it has too many points".into());
        }
        self.positions += 1;
        Ok(())
    }

    fn is_empty(&self) -> bool {
        self.polygons.is_empty() && self.lines.is_empty() && self.points.is_empty()
    }
}

#[derive(Clone, Copy)]
struct Transform {
    scale: (f64, f64),
    translate: (f64, f64),
}

impl Transform {
    fn apply(self, x: f64, y: f64) -> Result<(f64, f64), String> {
        let lon = x * self.scale.0 + self.translate.0;
        let lat = y * self.scale.1 + self.translate.1;
        if lon.is_finite() && lat.is_finite() { Ok((lon, lat)) } else { Err("it has a bad coordinate".into()) }
    }
}

fn collect_geojson(obj: &Map<String, Value>, style: Style, depth: usize, scene: &mut Scene) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("it is nested too deeply".into());
    }
    let kind = obj.get("type").and_then(Value::as_str).ok_or_else(|| "it has no geometry type".to_string())?;
    match kind {
        "FeatureCollection" => {
            let features =
                obj.get("features").and_then(Value::as_array).ok_or_else(|| "it has bad features".to_string())?;
            for item in features {
                let feat = item.as_object().ok_or_else(|| "it has a bad feature".to_string())?;
                if feat.get("type").and_then(Value::as_str) != Some("Feature") {
                    return Err("it has an unknown shape".into());
                }
                collect_feature(feat, style, depth + 1, scene)?;
            }
            Ok(())
        }
        "Feature" => collect_feature(obj, style, depth, scene),
        "GeometryCollection" => {
            let geometries =
                obj.get("geometries").and_then(Value::as_array).ok_or_else(|| "it has bad geometries".to_string())?;
            for item in geometries {
                let geom = item.as_object().ok_or_else(|| "it has a bad geometry".to_string())?;
                collect_geojson(geom, style, depth + 1, scene)?;
            }
            Ok(())
        }
        "Point" => {
            let coords = obj.get("coordinates").ok_or_else(|| "it has a bad coordinate".to_string())?;
            let point = parse_geo_point(coords, scene)?;
            scene.points.push(PointShape { point, style });
            Ok(())
        }
        "MultiPoint" => {
            let coords = obj
                .get("coordinates")
                .and_then(Value::as_array)
                .ok_or_else(|| "it has a bad coordinate".to_string())?;
            for item in coords {
                let point = parse_geo_point(item, scene)?;
                scene.points.push(PointShape { point, style });
            }
            Ok(())
        }
        "LineString" => {
            let coords = obj.get("coordinates").ok_or_else(|| "it has a bad coordinate".to_string())?;
            let points = parse_geo_line(coords, scene)?;
            if points.len() >= 2 {
                scene.lines.push(LineShape { points, style });
            }
            Ok(())
        }
        "MultiLineString" => {
            let coords = obj
                .get("coordinates")
                .and_then(Value::as_array)
                .ok_or_else(|| "it has a bad coordinate".to_string())?;
            for item in coords {
                let points = parse_geo_line(item, scene)?;
                if points.len() >= 2 {
                    scene.lines.push(LineShape { points, style });
                }
            }
            Ok(())
        }
        "Polygon" => {
            let coords = obj.get("coordinates").ok_or_else(|| "it has a bad coordinate".to_string())?;
            collect_geo_polygon(coords, style, scene)
        }
        "MultiPolygon" => {
            let coords = obj
                .get("coordinates")
                .and_then(Value::as_array)
                .ok_or_else(|| "it has a bad coordinate".to_string())?;
            for item in coords {
                collect_geo_polygon(item, style, scene)?;
            }
            Ok(())
        }
        _ => Err("it has an unknown shape".into()),
    }
}

fn collect_feature(obj: &Map<String, Value>, fallback: Style, depth: usize, scene: &mut Scene) -> Result<(), String> {
    let geom_val = obj.get("geometry").ok_or_else(|| "it has a bad feature".to_string())?;
    if geom_val.is_null() {
        return Ok(());
    }
    let geom = geom_val.as_object().ok_or_else(|| "it has a bad geometry".to_string())?;
    if matches!(geom.get("type").and_then(Value::as_str), Some("Feature" | "FeatureCollection")) {
        return Err("it has a bad geometry".into());
    }
    let style = style_from_properties(obj, fallback);
    collect_geojson(geom, style, depth + 1, scene)
}

fn collect_geo_polygon(val: &Value, style: Style, scene: &mut Scene) -> Result<(), String> {
    let rings_arr = val.as_array().ok_or_else(|| "it has a bad coordinate".to_string())?;
    let mut rings = Vec::new();
    for ring_val in rings_arr {
        let ring = parse_geo_line(ring_val, scene)?;
        if ring.len() >= 3 {
            rings.push(ring);
        }
    }
    if !rings.is_empty() {
        scene.polygons.push(PolygonShape { rings, style });
    }
    Ok(())
}

fn parse_geo_point(val: &Value, scene: &mut Scene) -> Result<Point, String> {
    scene.count_position()?;
    let (lon, lat) = parse_pair(val)?;
    project(lon, lat)
}

fn parse_geo_line(val: &Value, scene: &mut Scene) -> Result<Vec<Point>, String> {
    let arr = val.as_array().ok_or_else(|| "it has a bad coordinate".to_string())?;
    let mut points = Vec::with_capacity(arr.len());
    for item in arr {
        points.push(parse_geo_point(item, scene)?);
    }
    Ok(points)
}

fn collect_topology(obj: &Map<String, Value>, scene: &mut Scene) -> Result<(), String> {
    let transform = parse_transform(obj)?;
    let arcs = parse_topo_arcs(obj, transform)?;
    let objects = obj.get("objects").and_then(Value::as_object).ok_or_else(|| "it has bad objects".to_string())?;
    for item in objects.values() {
        let geom = item.as_object().ok_or_else(|| "it has a bad geometry".to_string())?;
        collect_topo_object(geom, &arcs, transform, Style::default(), 0, scene)?;
    }
    Ok(())
}

fn parse_transform(obj: &Map<String, Value>) -> Result<Option<Transform>, String> {
    let Some(val) = obj.get("transform") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let t = val.as_object().ok_or_else(|| "it has a bad transform".to_string())?;
    let scale = t.get("scale").and_then(|v| parse_pair(v).ok()).ok_or_else(|| "it has a bad transform".to_string())?;
    let translate =
        t.get("translate").and_then(|v| parse_pair(v).ok()).ok_or_else(|| "it has a bad transform".to_string())?;
    Ok(Some(Transform { scale, translate }))
}

fn parse_topo_arcs(obj: &Map<String, Value>, transform: Option<Transform>) -> Result<Vec<Vec<Point>>, String> {
    let Some(arcs_val) = obj.get("arcs") else {
        return Ok(Vec::new());
    };
    let arcs_arr = arcs_val.as_array().ok_or_else(|| "it has bad arcs".to_string())?;
    let mut arcs = Vec::with_capacity(arcs_arr.len());
    for arc_val in arcs_arr {
        let pos_arr = arc_val.as_array().ok_or_else(|| "it has a bad arc".to_string())?;
        let mut arc = Vec::with_capacity(pos_arr.len());
        let (mut x, mut y) = (0.0_f64, 0.0_f64);
        for pos_val in pos_arr {
            let (px, py) = parse_pair(pos_val)?;
            let (lon, lat) = match transform {
                Some(t) => {
                    x += px;
                    y += py;
                    t.apply(x, y)?
                }
                None => (px, py),
            };
            arc.push(project(lon, lat)?);
        }
        arcs.push(arc);
    }
    Ok(arcs)
}

fn collect_topo_object(
    obj: &Map<String, Value>,
    arcs: &[Vec<Point>],
    transform: Option<Transform>,
    fallback: Style,
    depth: usize,
    scene: &mut Scene,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("it is nested too deeply".into());
    }
    let style = style_from_properties(obj, fallback);
    let kind_val = obj.get("type").ok_or_else(|| "it has no geometry type".to_string())?;
    if kind_val.is_null() {
        return Ok(());
    }
    let kind = kind_val.as_str().ok_or_else(|| "it has no geometry type".to_string())?;
    match kind {
        "GeometryCollection" => {
            let geometries =
                obj.get("geometries").and_then(Value::as_array).ok_or_else(|| "it has bad geometries".to_string())?;
            for item in geometries {
                let geom = item.as_object().ok_or_else(|| "it has a bad geometry".to_string())?;
                collect_topo_object(geom, arcs, transform, style, depth + 1, scene)?;
            }
            Ok(())
        }
        "Point" => {
            let coords = obj.get("coordinates").ok_or_else(|| "it has a bad coordinate".to_string())?;
            let point = parse_topo_point(coords, transform, scene)?;
            scene.points.push(PointShape { point, style });
            Ok(())
        }
        "MultiPoint" => {
            let coords = obj
                .get("coordinates")
                .and_then(Value::as_array)
                .ok_or_else(|| "it has a bad coordinate".to_string())?;
            for item in coords {
                let point = parse_topo_point(item, transform, scene)?;
                scene.points.push(PointShape { point, style });
            }
            Ok(())
        }
        "LineString" => {
            let arc_refs = obj.get("arcs").ok_or_else(|| "it has bad arcs".to_string())?;
            let points = join_arcs(arc_refs, arcs, scene)?;
            if points.len() >= 2 {
                scene.lines.push(LineShape { points, style });
            }
            Ok(())
        }
        "MultiLineString" => {
            let lines = obj.get("arcs").and_then(Value::as_array).ok_or_else(|| "it has bad arcs".to_string())?;
            for arc_refs in lines {
                let points = join_arcs(arc_refs, arcs, scene)?;
                if points.len() >= 2 {
                    scene.lines.push(LineShape { points, style });
                }
            }
            Ok(())
        }
        "Polygon" => {
            let rings_val = obj.get("arcs").ok_or_else(|| "it has bad arcs".to_string())?;
            collect_topo_polygon(rings_val, arcs, style, scene)
        }
        "MultiPolygon" => {
            let polys = obj.get("arcs").and_then(Value::as_array).ok_or_else(|| "it has bad arcs".to_string())?;
            for rings_val in polys {
                collect_topo_polygon(rings_val, arcs, style, scene)?;
            }
            Ok(())
        }
        _ => Err("it has an unknown shape".into()),
    }
}

fn parse_topo_point(val: &Value, transform: Option<Transform>, scene: &mut Scene) -> Result<Point, String> {
    scene.count_position()?;
    let (px, py) = parse_pair(val)?;
    let (lon, lat) = match transform {
        Some(t) => t.apply(px, py)?,
        None => (px, py),
    };
    project(lon, lat)
}

fn collect_topo_polygon(val: &Value, arcs: &[Vec<Point>], style: Style, scene: &mut Scene) -> Result<(), String> {
    let rings_arr = val.as_array().ok_or_else(|| "it has bad arcs".to_string())?;
    let mut rings = Vec::new();
    for ring_refs in rings_arr {
        let ring = join_arcs(ring_refs, arcs, scene)?;
        if ring.len() >= 3 {
            rings.push(ring);
        }
    }
    if !rings.is_empty() {
        scene.polygons.push(PolygonShape { rings, style });
    }
    Ok(())
}

fn join_arcs(indices: &Value, arcs: &[Vec<Point>], scene: &mut Scene) -> Result<Vec<Point>, String> {
    let idx_arr = indices.as_array().ok_or_else(|| "it has bad arcs".to_string())?;
    let mut out = Vec::new();
    for idx_val in idx_arr {
        let raw = idx_val.as_i64().ok_or_else(|| "it has a bad arc index".to_string())?;
        let (reversed, index) = if raw < 0 {
            (true, usize::try_from(!raw).map_err(|_| "it has an arc index out of range".to_string())?)
        } else {
            (false, usize::try_from(raw).map_err(|_| "it has an arc index out of range".to_string())?)
        };
        let arc = arcs.get(index).ok_or_else(|| "it has an arc index out of range".to_string())?;
        let skip = usize::from(!out.is_empty());
        if reversed {
            for &pt in arc.iter().rev().skip(skip) {
                scene.count_position()?;
                out.push(pt);
            }
        } else {
            for &pt in arc.iter().skip(skip) {
                scene.count_position()?;
                out.push(pt);
            }
        }
        if arc.len() <= skip {
            scene.count_position()?;
        }
    }
    Ok(out)
}

fn parse_pair(val: &Value) -> Result<(f64, f64), String> {
    let arr = val.as_array().ok_or_else(|| "it has a bad coordinate".to_string())?;
    let x = arr.first().and_then(Value::as_f64).filter(|n| n.is_finite());
    let y = arr.get(1).and_then(Value::as_f64).filter(|n| n.is_finite());
    match (x, y) {
        (Some(x), Some(y)) => Ok((x, y)),
        _ => Err("it has a bad coordinate".into()),
    }
}

/// Web Mercator projection with latitude clamped to avoid infinity at the poles.
fn project(lon: f64, lat: f64) -> Result<Point, String> {
    if !lon.is_finite() || !lat.is_finite() || !(-360.0..=360.0).contains(&lon) {
        return Err("it has a bad coordinate".into());
    }
    let x = lon.to_radians();
    let lat_rad = lat.clamp(-MAX_LAT, MAX_LAT).to_radians();
    let y = -(std::f64::consts::FRAC_PI_4 + lat_rad * 0.5).tan().ln();
    if x.is_finite() && y.is_finite() { Ok(Point { x, y }) } else { Err("it has a bad coordinate".into()) }
}

fn style_from_properties(obj: &Map<String, Value>, fallback: Style) -> Style {
    let Some(props) = obj.get("properties").and_then(Value::as_object) else {
        return fallback;
    };
    let pick =
        |key: &str, current: Option<u32>| props.get(key).and_then(Value::as_str).and_then(parse_hex_color).or(current);
    Style {
        stroke: pick("stroke", fallback.stroke),
        fill: pick("fill", fallback.fill),
        marker: pick("marker-color", fallback.marker),
    }
}

/// Parses an exact `#rgb` or `#rrggbb` hex color into 0xRRGGBB.
fn parse_hex_color(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            let r = (v >> 8) & 0xf;
            let g = (v >> 4) & 0xf;
            let b = v & 0xf;
            Some(((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11))
        }
        6 => u32::from_str_radix(hex, 16).ok(),
        _ => None,
    }
}

struct Viewport {
    mid_x: f64,
    mid_y: f64,
    scale: f64,
}

impl Viewport {
    fn fit(scene: &Scene) -> Self {
        let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut include = |p: Point| {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        };
        for poly in &scene.polygons {
            for ring in &poly.rings {
                for &p in ring {
                    include(p);
                }
            }
        }
        for line in &scene.lines {
            for &p in &line.points {
                include(p);
            }
        }
        for pt in &scene.points {
            include(pt.point);
        }
        let span_x = max_x - min_x;
        let span_y = max_y - min_y;
        let inner_w = WIDTH - 2.0 * PADDING;
        let inner_h = HEIGHT - 2.0 * PADDING;
        let raw_scale = match (span_x > 0.0, span_y > 0.0) {
            (true, true) => (inner_w / span_x).min(inner_h / span_y),
            (true, false) => inner_w / span_x,
            (false, true) => inner_h / span_y,
            (false, false) => 0.0,
        };
        let scale = if raw_scale.is_finite() { raw_scale } else { 0.0 };
        let mid_x = min_x * 0.5 + max_x * 0.5;
        let mid_y = min_y * 0.5 + max_y * 0.5;
        Self {
            mid_x: if mid_x.is_finite() { mid_x } else { 0.0 },
            mid_y: if mid_y.is_finite() { mid_y } else { 0.0 },
            scale,
        }
    }

    fn map(&self, p: Point) -> (f64, f64) {
        let x = WIDTH * 0.5 + (p.x - self.mid_x) * self.scale;
        let y = HEIGHT * 0.5 + (p.y - self.mid_y) * self.scale;
        (clean_zero(x), clean_zero(y))
    }
}

fn clean_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

fn render_svg(scene: &Scene, colors: Colors) -> String {
    let view = Viewport::fit(scene);
    let bg = colors.background & 0xff_ffff;
    let default_line = colors.line & 0xff_ffff;
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {HEIGHT}" width="{WIDTH}" height="{HEIGHT}">"#
    );
    let _ = writeln!(svg, r##"<rect width="{WIDTH}" height="{HEIGHT}" fill="#{bg:06x}"/>"##);

    for poly in &scene.polygons {
        let fill = poly.style.fill.unwrap_or(default_line);
        let stroke = poly.style.stroke.unwrap_or(default_line);
        let _ = write!(svg, r#"<path d=""#);
        for (i, ring) in poly.rings.iter().enumerate() {
            if i > 0 {
                svg.push(' ');
            }
            write_path_points(&mut svg, ring, &view, true);
        }
        let _ = writeln!(
            svg,
            r##"" fill="#{fill:06x}" fill-opacity="0.2" fill-rule="evenodd" stroke="#{stroke:06x}" stroke-width="2" stroke-linejoin="round"/>"##
        );
    }

    for line in &scene.lines {
        let stroke = line.style.stroke.unwrap_or(default_line);
        let _ = write!(svg, r#"<path d=""#);
        write_path_points(&mut svg, &line.points, &view, false);
        let _ = writeln!(
            svg,
            r##"" fill="none" stroke="#{stroke:06x}" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>"##
        );
    }

    for pt in &scene.points {
        let (x, y) = view.map(pt.point);
        let fill = pt.style.marker.unwrap_or(default_line);
        let _ = writeln!(
            svg,
            r##"<circle cx="{x:.1}" cy="{y:.1}" r="5" fill="#{fill:06x}" stroke="#{bg:06x}" stroke-width="1.5"/>"##
        );
    }

    svg.push_str("</svg>");
    svg
}

fn write_path_points(svg: &mut String, points: &[Point], view: &Viewport, close: bool) {
    for (i, &p) in points.iter().enumerate() {
        let (x, y) = view.map(p);
        let cmd = if i == 0 { 'M' } else { 'L' };
        if i > 0 {
            svg.push(' ');
        }
        let _ = write!(svg, "{cmd}{x:.1} {y:.1}");
    }
    if close && !points.is_empty() {
        svg.push('Z');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLORS: Colors = Colors { background: 0x0d1117, line: 0x58a6ff };

    #[test]
    fn every_geometry_type_draws() {
        let source = r#"{
            "type": "FeatureCollection",
            "features": [
                {"type": "Feature", "geometry": null},
                {"type": "Feature", "geometry": {"type": "Point", "coordinates": [0, 0]}},
                {"type": "Feature", "geometry": {"type": "MultiPoint", "coordinates": [[1, 1], [2, 2]]}},
                {"type": "Feature", "geometry": {"type": "LineString", "coordinates": [[0, 0], [3, 3]]}},
                {"type": "Feature", "geometry": {"type": "MultiLineString", "coordinates": [[[0, 1], [1, 2]], [[2, 0], [3, 1]]]}},
                {"type": "Feature", "geometry": {"type": "Polygon", "coordinates": [[[0, 0], [4, 0], [4, 4], [0, 4], [0, 0]]]}},
                {"type": "Feature", "geometry": {"type": "MultiPolygon", "coordinates": [[[[5, 0], [6, 0], [6, 1], [5, 1], [5, 0]]]]}},
                {"type": "Feature", "geometry": {
                    "type": "GeometryCollection",
                    "geometries": [
                        {"type": "Point", "coordinates": [3, 2]},
                        {"type": "LineString", "coordinates": [[1, 0], [2, 1]]}
                    ]
                }}
            ]
        }"#;
        let svg = draw(source, COLORS).unwrap();
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
        assert!(svg.contains(r##"fill="#0d1117""##));
        assert_eq!(svg.matches("<circle ").count(), 4);
        assert_eq!(svg.matches(r#"fill-rule="evenodd""#).count(), 2);
        assert_eq!(svg.matches(r#"fill="none""#).count(), 4);
        // Points are drawn last, after all paths.
        assert!(svg.rfind("<path ").unwrap() < svg.find("<circle ").unwrap());
    }

    #[test]
    fn polygon_with_hole_is_one_evenodd_path() {
        let source = r#"{
            "type": "Polygon",
            "coordinates": [
                [[0, 0], [10, 0], [10, 10], [0, 10], [0, 0]],
                [[3, 3], [3, 7], [7, 7], [7, 3], [3, 3]]
            ]
        }"#;
        let svg = draw(source, COLORS).unwrap();
        assert_eq!(svg.matches("<path ").count(), 1);
        assert!(svg.contains(r#"fill-rule="evenodd""#));
        assert_eq!(svg.matches('Z').count(), 2);
    }

    #[test]
    fn topojson_with_transform_and_reversed_arc_matches_geojson() {
        let geo = r#"{
            "type": "FeatureCollection",
            "features": [
                {"type": "Feature", "geometry": {"type": "Polygon", "coordinates": [[[10, 20], [14, 20], [14, 24], [10, 24], [10, 20]]]}},
                {"type": "Feature", "geometry": {"type": "Point", "coordinates": [12, 22]}}
            ]
        }"#;
        // Scale 0.5, translate [10, 20]:
        // arc 0: [0,0] -> (10,20), +[8,0] -> (14,20), +[0,8] -> (14,24)
        // arc 1: [0,0] -> (10,20), +[0,8] -> (10,24), +[8,0] -> (14,24)
        // Joining [0, ~1] yields (10,20) -> (14,20) -> (14,24) -> (10,24) -> (10,20) without repeating (14,24).
        // Point [4, 4] uses transform without delta-encoding -> (12, 22).
        let topo = r#"{
            "type": "Topology",
            "transform": {"scale": [0.5, 0.5], "translate": [10, 20]},
            "arcs": [
                [[0, 0], [8, 0], [0, 8]],
                [[0, 0], [0, 8], [8, 0]]
            ],
            "objects": {
                "box": {"type": "Polygon", "arcs": [[0, -2]]},
                "pin": {"type": "Point", "coordinates": [4, 4]}
            }
        }"#;
        assert_eq!(draw(topo, COLORS).unwrap(), draw(geo, COLORS).unwrap());
    }

    #[test]
    fn single_point_is_centered() {
        let svg = draw(r#"{"type": "Point", "coordinates": [13.4, 52.5]}"#, COLORS).unwrap();
        assert!(svg.contains(r#"cx="360.0" cy="200.0" r="5""#), "{svg}");
    }

    #[test]
    fn property_colors_apply_and_hostile_values_are_ignored() {
        let source = r##"{
            "type": "FeatureCollection",
            "features": [
                {
                    "type": "Feature",
                    "properties": {"stroke": "#f0a", "fill": "#112233"},
                    "geometry": {"type": "Polygon", "coordinates": [[[0, 0], [2, 0], [2, 2], [0, 0]]]}
                },
                {
                    "type": "Feature",
                    "properties": {"marker-color": "#00ff88"},
                    "geometry": {"type": "Point", "coordinates": [1, 1]}
                },
                {
                    "type": "Feature",
                    "properties": {"stroke": "\"><script>alert(1)</script>", "fill": "red", "marker-color": "\"><script>"},
                    "geometry": {"type": "Point", "coordinates": [0, 0]}
                }
            ]
        }"##;
        let svg = draw(source, COLORS).unwrap();
        assert!(svg.contains(r##"stroke="#ff00aa""##), "{svg}");
        assert!(svg.contains(r##"fill="#112233""##), "{svg}");
        assert!(svg.contains(r##"fill="#00ff88""##), "{svg}");
        assert!(!svg.contains("<script"), "{svg}");
        assert!(!svg.contains("alert"), "{svg}");
    }

    #[test]
    fn broken_and_hostile_input_is_rejected() {
        for bad in [
            "",
            "{}",
            "[]",
            r#"{"type": "FeatureCollection", "features": []}"#,
            r#"{"type": "Feature", "geometry": null}"#,
            r#"{"type": "Unknown", "coordinates": [0, 0]}"#,
            r#"{"type": "Point", "coordinates": [1]}"#,
            r#"{"type": "Point", "coordinates": [1e400, 0]}"#,
            r#"{"type": "Topology", "arcs": [[[0, 0], [1, 1]]], "objects": {"a": {"type": "LineString", "arcs": [5]}}}"#,
            r#"{"type": "Topology", "arcs": [[[0, 0], [1, 1]]], "objects": {"a": {"type": "LineString", "arcs": [-2]}}}"#,
        ] {
            assert!(draw(bad, COLORS).is_err(), "{bad}");
        }

        assert_eq!(
            draw(r#"{"type": "FeatureCollection", "features": []}"#, COLORS).unwrap_err(),
            "there is nothing on it"
        );

        let mut deep = r#"{"type": "Point", "coordinates": [0, 0]}"#.to_string();
        for _ in 0..=MAX_DEPTH {
            deep = format!(r#"{{"type": "GeometryCollection", "geometries": [{deep}]}}"#);
        }
        assert!(draw(&deep, COLORS).is_err());

        // Reuse one 100-point arc 1,100 times -> 110,000 positions (> MAX_POSITIONS) while staying under LONGEST.
        let arc_pts = std::iter::repeat_n("[0,0]", 100).collect::<Vec<_>>().join(",");
        let refs = std::iter::repeat_n("0", 1_100).collect::<Vec<_>>().join(",");
        let many = format!(
            r#"{{"type": "Topology", "arcs": [[{arc_pts}]], "objects": {{"a": {{"type": "LineString", "arcs": [{refs}]}}}}}}"#
        );
        assert!(many.len() < LONGEST);
        assert!(draw(&many, COLORS).is_err());
    }
}
