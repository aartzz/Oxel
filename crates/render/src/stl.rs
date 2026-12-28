//! 3D models in ASCII STL or Wavefront OBJ, drawn on the CPU from three sides.

mod obj;

/// The most model text that is worth drawing.
pub const LONGEST: usize = 50 << 10;

const VIEW: usize = 480;
const GAP: usize = 24;
const MARGIN: usize = 16;
const SS: usize = 2;
const SS_VIEW: usize = VIEW * SS;
const WIDTH: usize = VIEW * 3 + GAP * 2;
const HEIGHT: usize = VIEW;
const AMBIENT: f64 = 0.35;
const DIFFUSE: f64 = 0.65;

type Vec3 = [f64; 3];
type Tri = [Vec3; 3];

struct View {
    right: Vec3,
    up: Vec3,
    front: Vec3,
}

/// A rendered 3D model, seen from the front, right side, and above at an angle.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// RGBA, premultiplied (background is fully transparent), row by row.
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Width, depth and height of the object in its own units.
    pub size: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Stl,
    Obj,
}

impl Format {
    fn triangles(self, source: &str) -> Result<Vec<Tri>, String> {
        if source.len() > LONGEST {
            return Err("it is too long".into());
        }
        match self {
            Self::Stl => parse(source),
            Self::Obj => obj::parse(source),
        }
    }

    /// Draws the bytes of a file. Only an STL may be binary.
    pub fn draw_bytes(self, bytes: &[u8], color: u32) -> Result<Model, String> {
        if let Some(tris) = (self == Self::Stl).then(|| binary(bytes)).flatten() {
            return draw_all(tris, color);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "it is damaged")?;
        draw_all(self.triangles(text)?, color)
    }

    pub fn size(self, source: &str) -> Result<[f32; 3], String> {
        normalize(&mut self.triangles(source)?)
    }

    /// Draws a model in three orthographic views. `color` is 0xRRGGBB.
    pub fn draw(self, source: &str, color: u32) -> Result<Model, String> {
        draw_all(self.triangles(source)?, color)
    }
}

/// The most facets of a model.
const MOST: usize = 200_000;
/// Total subpixel rasterization steps allowed across all three views.
const MAX_RASTER_OPS: usize = 120_000_000;

/// The triangles of a binary STL: 80 bytes of anything, how many there are, and 50 bytes for each.
fn binary(bytes: &[u8]) -> Option<Vec<Tri>> {
    let count = u32::from_le_bytes(*bytes.get(80..84)?.first_chunk()?) as usize;
    let facets = bytes.get(84..)?;
    // Some begin with "solid" as text does, so only the length tells.
    if count == 0 || count > MOST || facets.len() < count * 50 {
        return None;
    }
    let number = |at: &[u8; 4]| f64::from(f32::from_le_bytes(*at));
    let tri = |facet: &[u8; 50]| -> Option<Tri> {
        // The normal comes first. It follows from the corners.
        let numbers = facet[12..48].as_chunks::<4>().0;
        let corner = |i: usize| [number(&numbers[i]), number(&numbers[i + 1]), number(&numbers[i + 2])];
        let tri = [corner(0), corner(3), corner(6)];
        tri.iter().flatten().all(|n| n.is_finite()).then_some(tri)
    };
    facets.as_chunks::<50>().0[..count].iter().map(tri).collect()
}

fn draw_all(mut tris: Vec<Tri>, color: u32) -> Result<Model, String> {
    let size = normalize(&mut tris)?;
    let rgb = [f64::from((color >> 16) & 0xff), f64::from((color >> 8) & 0xff), f64::from(color & 0xff)];
    let light = unit([-0.4, 0.6, 0.7]);
    let mut pixels = vec![0u8; WIDTH * HEIGHT * 4];
    let mut cbuf = vec![[0u8; 4]; SS_VIEW * SS_VIEW];
    let mut zbuf = vec![f64::NEG_INFINITY; SS_VIEW * SS_VIEW];
    let mut ops_left = MAX_RASTER_OPS;
    for (i, view) in views().iter().enumerate() {
        cbuf.fill([0, 0, 0, 0]);
        zbuf.fill(f64::NEG_INFINITY);
        render_view(&tris, view, rgb, light, &mut cbuf, &mut zbuf, &mut ops_left)?;
        downsample(&cbuf, &mut pixels, i * (VIEW + GAP));
    }
    Ok(Model { pixels, width: WIDTH as u32, height: HEIGHT as u32, size })
}

pub fn draw(source: &str, color: u32) -> Result<Model, String> {
    Format::Stl.draw(source, color)
}

pub fn size(source: &str) -> Result<[f32; 3], String> {
    Format::Stl.size(source)
}

/// Reads triangles from whitespace-separated ASCII STL words, ignoring normals.
fn parse(source: &str) -> Result<Vec<Tri>, String> {
    let mut words = source.split_whitespace();
    let mut verts = Vec::new();
    while let Some(word) = words.next() {
        if word.eq_ignore_ascii_case("vertex") {
            let x = next_number(&mut words)?;
            let y = next_number(&mut words)?;
            let z = next_number(&mut words)?;
            verts.push([x, y, z]);
            if verts.len() > MOST * 3 {
                return Err("it has too many facets".into());
            }
        }
    }
    if verts.is_empty() {
        return Err("there is nothing in it".into());
    }
    if !verts.len().is_multiple_of(3) {
        return Err("it has an incomplete facet".into());
    }
    Ok(verts.as_chunks::<3>().0.to_vec())
}

fn next_number<'a>(words: &mut impl Iterator<Item = &'a str>) -> Result<f64, String> {
    let word = words.next().ok_or_else(|| "a vertex is missing coordinates".to_string())?;
    let n: f64 = word.parse().map_err(|_| "a vertex has a bad number".to_string())?;
    if !n.is_finite() {
        return Err("a vertex has a bad number".into());
    }
    Ok(n)
}

/// Centers the model and scales it into the unit sphere, returning its original size.
fn normalize(tris: &mut [Tri]) -> Result<[f32; 3], String> {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for tri in tris.iter() {
        for [x, y, z] in *tri {
            min[0] = min[0].min(x);
            min[1] = min[1].min(y);
            min[2] = min[2].min(z);
            max[0] = max[0].max(x);
            max[1] = max[1].max(y);
            max[2] = max[2].max(z);
        }
    }
    let center = [min[0] * 0.5 + max[0] * 0.5, min[1] * 0.5 + max[1] * 0.5, min[2] * 0.5 + max[2] * 0.5];
    let mut radius = 0.0_f64;
    for tri in tris.iter() {
        for v in *tri {
            radius = radius.max(len(sub(v, center)));
        }
    }
    if radius == 0.0 {
        return Err("it has no size".into());
    }
    if !radius.is_finite() {
        return Err("its coordinates are too large".into());
    }
    for tri in tris.iter_mut() {
        for v in tri.iter_mut() {
            let [dx, dy, dz] = sub(*v, center);
            *v = [dx / radius, dy / radius, dz / radius];
        }
    }
    Ok([(max[0] - min[0]) as f32, (max[1] - min[1]) as f32, (max[2] - min[2]) as f32])
}

/// Front, right side, and isometric (45° turned, ~35° tilted) views with z up.
fn views() -> [View; 3] {
    let front = View { right: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], front: [0.0, -1.0, 0.0] };
    let right = View { right: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], front: [1.0, 0.0, 0.0] };
    let iso_front = unit([1.0, -1.0, 1.0]);
    let iso_right = unit([1.0, 1.0, 0.0]);
    let iso_up = cross(iso_front, iso_right);
    let iso = View { right: iso_right, up: iso_up, front: iso_front };
    [front, right, iso]
}

fn render_view(
    tris: &[Tri],
    view: &View,
    rgb: [f64; 3],
    light: Vec3,
    cbuf: &mut [[u8; 4]],
    zbuf: &mut [f64],
    ops_left: &mut usize,
) -> Result<(), String> {
    let half = (SS_VIEW as f64) * 0.5;
    let scale = ((VIEW - 2 * MARGIN) as f64) * 0.5 * (SS as f64);
    let [r, g, b] = rgb;
    for &[p0, p1, p2] in tris {
        let q0 = project(p0, view);
        let q1 = project(p1, view);
        let q2 = project(p2, view);
        let normal = cross(sub(q1, q0), sub(q2, q0));
        let nlen = len(normal);
        if nlen == 0.0 {
            continue;
        }
        let ndotl = (dot(normal, light) / nlen).abs().min(1.0);
        let shade = AMBIENT + DIFFUSE * ndotl;
        let color = [(r * shade).round() as u8, (g * shade).round() as u8, (b * shade).round() as u8, 255];
        let to_screen = |[u, v, z]: Vec3| [half + u * scale, half - v * scale, z];
        rasterize(to_screen(q0), to_screen(q1), to_screen(q2), color, cbuf, zbuf, ops_left)?;
    }
    Ok(())
}

fn project(p: Vec3, view: &View) -> Vec3 {
    [dot(p, view.right), dot(p, view.up), dot(p, view.front)]
}

fn rasterize(
    v0: Vec3,
    mut v1: Vec3,
    mut v2: Vec3,
    color: [u8; 4],
    cbuf: &mut [[u8; 4]],
    zbuf: &mut [f64],
    ops_left: &mut usize,
) -> Result<(), String> {
    let mut area = edge(v0, v1, v2);
    if area.abs() < 1e-12 {
        return Ok(());
    }
    if area < 0.0 {
        std::mem::swap(&mut v1, &mut v2);
        area = -area;
    }
    let min_x = (v0[0].min(v1[0]).min(v2[0]).floor() as isize).max(0);
    let max_x = (v0[0].max(v1[0]).max(v2[0]).ceil() as isize).min(SS_VIEW as isize - 1);
    let min_y = (v0[1].min(v1[1]).min(v2[1]).floor() as isize).max(0);
    let max_y = (v0[1].max(v1[1]).max(v2[1]).ceil() as isize).min(SS_VIEW as isize - 1);
    if min_x > max_x || min_y > max_y {
        return Ok(());
    }
    let cost = (max_x - min_x + 1) as usize * (max_y - min_y + 1) as usize;
    if cost > *ops_left {
        return Err("it is too complex to draw".into());
    }
    *ops_left -= cost;
    let inv = 1.0 / area;
    let eps = -1e-9 * area;
    for y in min_y as usize..=max_y as usize {
        let py = y as f64 + 0.5;
        let row = y * SS_VIEW;
        for x in min_x as usize..=max_x as usize {
            let p = [x as f64 + 0.5, py, 0.0];
            let w0 = edge(v1, v2, p);
            let w1 = edge(v2, v0, p);
            let w2 = edge(v0, v1, p);
            if w0 >= eps && w1 >= eps && w2 >= eps {
                let z = (w0 * v0[2] + w1 * v1[2] + w2 * v2[2]) * inv;
                let idx = row + x;
                if let (Some(zb), Some(cb)) = (zbuf.get_mut(idx), cbuf.get_mut(idx))
                    && z > *zb
                {
                    *zb = z;
                    *cb = color;
                }
            }
        }
    }
    Ok(())
}

/// Averages 2x2 premultiplied subpixels into the final image at `x_offset`.
fn downsample(cbuf: &[[u8; 4]], out: &mut [u8], x_offset: usize) {
    let avg = |a: u8, b: u8, c: u8, d: u8| ((u16::from(a) + u16::from(b) + u16::from(c) + u16::from(d) + 2) / 4) as u8;
    for y in 0..VIEW {
        let row0 = (y * SS) * SS_VIEW;
        let row1 = row0 + SS_VIEW;
        let dst_row = (y * WIDTH + x_offset) * 4;
        for x in 0..VIEW {
            let sx = x * SS;
            let (Some(&[r0, g0, b0, a0]), Some(&[r1, g1, b1, a1])) = (cbuf.get(row0 + sx), cbuf.get(row0 + sx + 1))
            else {
                continue;
            };
            let (Some(&[r2, g2, b2, a2]), Some(&[r3, g3, b3, a3])) = (cbuf.get(row1 + sx), cbuf.get(row1 + sx + 1))
            else {
                continue;
            };
            let dst = dst_row + x * 4;
            if let Some(pixel) = out.get_mut(dst..dst + 4) {
                pixel.copy_from_slice(&[
                    avg(r0, r1, r2, r3),
                    avg(g0, g1, g2, g3),
                    avg(b0, b1, b2, b3),
                    avg(a0, a1, a2, a3),
                ]);
            }
        }
    }
}

fn sub([ax, ay, az]: Vec3, [bx, by, bz]: Vec3) -> Vec3 {
    [ax - bx, ay - by, az - bz]
}

fn dot([ax, ay, az]: Vec3, [bx, by, bz]: Vec3) -> f64 {
    ax * bx + ay * by + az * bz
}

fn cross([ax, ay, az]: Vec3, [bx, by, bz]: Vec3) -> Vec3 {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn len([x, y, z]: Vec3) -> f64 {
    x.hypot(y).hypot(z)
}

fn unit(v: Vec3) -> Vec3 {
    let l = len(v);
    let [x, y, z] = v;
    [x / l, y / l, z / l]
}

fn edge(a: Vec3, b: Vec3, p: Vec3) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facet(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> String {
        format!(
            "facet normal 0 0 0\n  outer loop\n    vertex {} {} {}\n    vertex {} {} {}\n    vertex {} {} {}\n  endloop\nendfacet\n",
            a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]
        )
    }

    fn cube(s: f64) -> String {
        let mut out = String::from("solid cube\n");
        let faces = [
            // front (-y), back (+y), left (-x), right (+x), bottom (-z), top (+z)
            ([0., 0., 0.], [s, 0., 0.], [s, 0., s], [0., 0., s]),
            ([s, s, 0.], [0., s, 0.], [0., s, s], [s, s, s]),
            ([0., s, 0.], [0., 0., 0.], [0., 0., s], [0., s, s]),
            ([s, 0., 0.], [s, s, 0.], [s, s, s], [s, 0., s]),
            ([0., s, 0.], [s, s, 0.], [s, 0., 0.], [0., 0., 0.]),
            ([0., 0., s], [s, 0., s], [s, s, s], [0., s, s]),
        ];
        for (a, b, c, d) in faces {
            out.push_str(&facet(a, b, c));
            out.push_str(&facet(a, c, d));
        }
        out.push_str("endsolid cube\n");
        out
    }

    fn pixel(model: &Model, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * model.width + x) * 4) as usize;
        [model.pixels[i], model.pixels[i + 1], model.pixels[i + 2], model.pixels[i + 3]]
    }

    #[test]
    fn cube_draws_three_views() {
        let model = draw(&cube(1.0), 0x80a0c0).unwrap();
        assert_eq!(model.size, [1.0, 1.0, 1.0]);
        assert_eq!(model.width, 1488);
        assert_eq!(model.height, 480);
        assert_eq!(model.pixels.len(), (1488 * 480 * 4) as usize);

        for view in 0..3 {
            let ox = view * (480 + 24);
            assert_eq!(pixel(&model, ox + 240, 240)[3], 255, "center of view {view}");
            for (cx, cy) in [(0, 0), (479, 0), (0, 479), (479, 479)] {
                assert_eq!(pixel(&model, ox + cx, cy), [0, 0, 0, 0], "corner of view {view}");
            }
        }

        // Front view of a cube is one even color across its interior.
        let center = pixel(&model, 240, 240);
        for y in 140..340 {
            for x in 140..340 {
                assert_eq!(pixel(&model, x, y), center, "at ({x}, {y})");
            }
        }
    }

    #[test]
    fn reversed_winding_gives_the_same_picture() {
        let a = format!("solid t\n{}endsolid t\n", facet([0., 0., 0.], [1., 0., 0.], [0., 0., 1.]));
        let b = format!("solid t\n{}endsolid t\n", facet([0., 0., 0.], [0., 0., 1.], [1., 0., 0.]));
        assert_eq!(draw(&a, 0xcc6633).unwrap().pixels, draw(&b, 0xcc6633).unwrap().pixels);
    }

    #[test]
    fn nearer_triangle_hides_farther_one() {
        // Two triangles overlapping in the front view (looking along +y):
        // the nearer one is tilted so its shade differs from the flat back one.
        let near = facet([-1., -1., -1.], [1., -0.5, -1.], [0., -1., 1.]);
        let far = facet([-1., 1., -1.], [1., 1., -1.], [0., 1., 1.]);
        let far_first = draw(&format!("solid s\n{far}{near}endsolid s\n"), 0xeeeeee).unwrap();
        let near_first = draw(&format!("solid s\n{near}{far}endsolid s\n"), 0xeeeeee).unwrap();
        let only_near = draw(&format!("solid s\n{near}endsolid s\n"), 0xeeeeee).unwrap();
        let only_far = draw(&format!("solid s\n{far}endsolid s\n"), 0xeeeeee).unwrap();
        let c_near = pixel(&only_near, 240, 240);
        let c_far = pixel(&only_far, 240, 240);
        assert_ne!(c_near, c_far);
        assert_eq!(pixel(&far_first, 240, 240), c_near);
        assert_eq!(pixel(&near_first, 240, 240), c_near);
    }

    #[test]
    fn a_binary_model_looks_as_its_text() {
        let corners: [[f32; 3]; 3] = [[-1., 0., -1.], [1., 0., -1.], [0., 0., 1.]];
        let mut bytes = b"solid, although it isn't text".to_vec();
        bytes.resize(80, 0);
        bytes.extend(1u32.to_le_bytes());
        bytes.extend([0; 12]);
        bytes.extend(corners.iter().flatten().flat_map(|n| n.to_le_bytes()));
        bytes.extend([0; 2]);
        let text = format!("solid s\n{}endsolid s\n", facet([-1., 0., -1.], [1., 0., -1.], [0., 0., 1.]));
        let want = Format::Stl.draw(&text, 0xeeeeee).unwrap();
        assert_eq!(Format::Stl.draw_bytes(&bytes, 0xeeeeee).unwrap(), want);
        assert_eq!(Format::Stl.draw_bytes(text.as_bytes(), 0xeeeeee).unwrap(), want);
        for end in 0..bytes.len() {
            assert!(Format::Stl.draw_bytes(&bytes[..end], 0).is_err());
        }
    }

    #[test]
    fn broken_input_is_rejected() {
        assert_eq!(draw("", 0xffffff).unwrap_err(), "there is nothing in it");
        assert_eq!(draw("solid x endsolid x", 0xffffff).unwrap_err(), "there is nothing in it");
        for bad in [
            "vertex 1 2",
            "vertex a b c vertex 0 0 0 vertex 1 0 0",
            "vertex nan 0 0 vertex 1 0 0 vertex 0 1 0",
            "vertex inf 0 0 vertex 1 0 0 vertex 0 1 0",
            "vertex 1 2 3 vertex 1 2 3 vertex 1 2 3",
            "vertex 0 0 0 vertex 1 0 0",
        ] {
            assert!(draw(bad, 0xffffff).is_err(), "{bad}");
        }
        assert!(draw(&"a".repeat(LONGEST + 1), 0xffffff).is_err());
    }

    #[test]
    fn huge_coordinates_do_not_panic() {
        let model = draw(&cube(1e38), 0x80a0c0).unwrap();
        assert_eq!(pixel(&model, 240, 240)[3], 255);
    }
}
