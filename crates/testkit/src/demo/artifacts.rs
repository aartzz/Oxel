//! The zip files behind the demo's artifacts.

use std::io::Write;

use flate2::{Compression, Crc, write::DeflateEncoder};

const PICTURE: &[u8] = include_bytes!("artifact.png");

/// `test`, and `burn` only for every other run, so that some failures are new.
fn junit(run: u64) -> String {
    let burn = "<failure message=\"assertion `left &lt;= right` failed\">thread 'burn_loop_backoff' panicked at tests/thruster.rs:88:5:\n  left: 0.034\n right: 0.02</failure>";
    let valve = "<failure message=\"valve 3 stayed open\">at tests/valve.rs:14</failure>";
    let ok: String =
        (0..40).map(|i| format!("  <testcase classname=\"guidance\" name=\"case_{i:02}\" time=\"0.01\"/>\n")).collect();
    let second = if run.is_multiple_of(2) { valve } else { "" };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites>\n <testsuite name=\"rocket\">\n{ok}  <testcase classname=\"thruster\" name=\"burn_loop_backoff\">{burn}</testcase>\n  <testcase classname=\"valve\" name=\"closes in time\">{second}</testcase>\n  <testcase classname=\"radio\" name=\"needs hardware\"><skipped/></testcase>\n </testsuite>\n</testsuites>\n"
    )
}

/// The file for `/repos/acme/rocket/actions/artifacts/{id}/zip`.
pub fn zip(path: &str) -> Option<Vec<u8>> {
    let id: u64 = path.strip_prefix("/repos/acme/rocket/actions/artifacts/")?.strip_suffix("/zip")?.parse().ok()?;
    let log = (1..=400).map(|i| format!("[{i:03}] altitude {} m, all valves nominal\n", i * 7)).collect::<String>();
    Some(pack(&[
        ("junit.xml", junit(id / 100).as_bytes()),
        ("logs/simulator.log", log.as_bytes()),
        ("plots/altitude.png", PICTURE),
        ("bin/rocket.dat", &[0, 159, 146, 150]),
        ("../../outside.txt", b"This name is only shown, never written.\n"),
    ]))
}

fn pack(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut list) = (vec![], vec![]);
    for (name, bytes) in files {
        let at = out.len() as u32;
        let mut packer = DeflateEncoder::new(vec![], Compression::default());
        let _ = packer.write_all(bytes);
        let packed = packer.finish().unwrap_or_default();
        let mut crc = Crc::new();
        crc.update(bytes);
        // Flags, method, time and date, then the sizes. The list at the end repeats it.
        let mut facts = vec![0, 0, 8, 0, 0, 0, 0x97, 0x5b];
        for number in [crc.sum(), packed.len() as u32, bytes.len() as u32] {
            facts.extend(number.to_le_bytes());
        }
        facts.extend((name.len() as u16).to_le_bytes());
        facts.extend([0, 0]);
        out.extend(b"PK\x03\x04\x14\x00");
        out.extend(&facts);
        out.extend(name.as_bytes());
        out.extend(packed);
        list.extend(b"PK\x01\x02\x14\x00\x14\x00");
        list.extend(&facts);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let (at, count) = (out.len() as u32, (files.len() as u16).to_le_bytes());
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([count, count].concat());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}
