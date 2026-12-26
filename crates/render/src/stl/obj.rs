//! Geometry from Wavefront OBJ files. Material libraries and textures are never opened.
use super::{Tri, Vec3, next_number};

/// A short file can refer to the same large triangle thousands of times.
const MAX_TRIANGLES: usize = 1024;

pub(super) fn parse(source: &str) -> Result<Vec<Tri>, String> {
    let mut vertices: Vec<Vec3> = vec![];
    let mut triangles = vec![];
    for line in source.lines() {
        let mut words = line.split('#').next().unwrap_or_default().split_whitespace();
        match words.next() {
            Some("v") => vertices.push([next_number(&mut words)?, next_number(&mut words)?, next_number(&mut words)?]),
            Some("f") => {
                let mut points = words.map(|word| {
                    let index = word
                        .split('/')
                        .next()
                        .unwrap_or_default()
                        .parse::<isize>()
                        .map_err(|_| "invalid face index")?;
                    let at = match index {
                        1.. => Some(index as usize - 1),
                        0 => None,
                        _ => vertices.len().checked_add_signed(index),
                    };
                    at.and_then(|i| vertices.get(i)).copied().ok_or("a face refers to a missing vertex")
                });
                let first = points.next().ok_or("empty face")??;
                let mut last = points.next().ok_or("incomplete face")??;
                let before = triangles.len();
                for next in points {
                    if triangles.len() == MAX_TRIANGLES {
                        return Err("too many triangles to preview".into());
                    }
                    let next = next?;
                    // A triangle fan handles triangles, quads and convex polygons.
                    triangles.push([first, last, next]);
                    last = next;
                }
                if triangles.len() == before {
                    return Err("incomplete face".into());
                }
            }
            _ => {}
        }
    }
    if triangles.is_empty() {
        return Err("it has no faces".into());
    }
    Ok(triangles)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERTICES: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n";

    #[test]
    fn relative_indices_and_optional_texture_and_normal_indices() {
        let mesh = parse(&format!("{VERTICES}f -4/1/1 -3//2 -2/3 -1 # square")).unwrap();
        assert_eq!(mesh, parse(&format!("{VERTICES}f 1 2 3\nf 1 3 4")).unwrap());
        assert_eq!(mesh.len(), 2);
    }

    #[test]
    fn invalid_or_excessive_faces_are_refused() {
        for bad in ["f 1 2", "f 1 2 0", "f -5 1 2", "f 1 2 5", "v NaN 0 0\nf 1 2 3", "f /1 2 3"] {
            assert!(parse(&format!("{VERTICES}{bad}")).is_err(), "{bad}");
        }
        assert!(parse(&format!("{VERTICES}f {}", "1 2 3 ".repeat(400))).is_err());
    }
}
