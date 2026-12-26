//! One file of each kind that is shown as more than text, in `samples/` of acme/rocket.

use std::{collections::BTreeMap, sync::LazyLock};

/// Rows of the long table. The file stays below the 1 MB that is shown.
const ROWS: usize = 100_000;

const ENGINES: &str = "engine,thrust,burn,note
Kestrel A,845.2,162,\"Main engine, left\"
Kestrel B,851.7,161,\"Main engine, \"\"right\"\"\"
Osprey,98.4,397,Second stage
Wren,0.4,12
Heron,,0,Not built yet
Swift,7.9,55,Spare,on the shelf
";

const STAGES: &str = "stage\tengines\tpropellant\n1\t9\tRP-1\n2\t1\tRP-1\n3\t1\tHydrazine\n";

const PATCH: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="240" viewBox="0 0 24 24">
  <script>alert("no")</script>
  <circle cx="12" cy="12" r="10" fill="none" stroke="#0969da" stroke-width="1.5"/>
  <path d="M12 4c3 3 3 8 2 12h-4c-1-4-1-9 2-12z" fill="#cf222e"/>
</svg>
"##;

const CHECKLIST: &str = "Launch checklist
================

Before fueling
--------------

* The range is clear
* Weather is ``GO``
";

/// The same as GitHub would answer it.
pub const CHECKLIST_HTML: &str = "<h1>Launch checklist</h1><h2>Before fueling</h2>\
<ul><li>The range is clear</li><li>Weather is <code>GO</code></li></ul>";

static FLIGHT: LazyLock<String> = LazyLock::new(|| {
    let rows = (0..ROWS).map(|i| format!("{i},{}\n", (i * 7919) % 100));
    std::iter::once("ms,g\n".to_string()).chain(rows).collect()
});

/// Text over the 1 MB that GitHub shows.
static LOG: LazyLock<String> = LazyLock::new(|| {
    (0..40_000).map(|i| format!("{:06}.{} engine {} burns as planned\n", i / 10, i % 10, i % 9 + 1)).collect()
});

const MISSION: &str = r#"{
  "name": "Flight 12",
  "pads": [
    { "id": 4, "clear": true },
    { "id": 5, "clear": false }
  ],
  "stages": {
    "first": { "engines": 9 },
    "second": {
      "engines": 1,
      "burn time": [162, 397]
    }
  }
}
"#;

/// Files that aren't text.
const BYTES: [(&str, &[u8]); 12] = [
    ("samples/calibration.tar", include_bytes!("samples/calibration.tar")),
    ("samples/drawings.zip", include_bytes!("samples/drawings.zip")),
    ("samples/thrust.png", include_bytes!("samples/thrust.png")),
    ("samples/firmware.bin", include_bytes!("samples/firmware.bin")),
    ("samples/briefing.docx", include_bytes!("samples/briefing.docx")),
    ("samples/cone.stl", include_bytes!("samples/cone.stl")),
    ("samples/countdown.wav", include_bytes!("samples/countdown.wav")),
    ("samples/dial.ttf", include_bytes!("samples/dial.ttf")),
    ("samples/flight-plan.pdf", include_bytes!("samples/flight-plan.pdf")),
    ("samples/missions.sqlite", include_bytes!("samples/missions.sqlite")),
    ("samples/pad.avif", include_bytes!("samples/pad.avif")),
    ("samples/pad.heic", include_bytes!("samples/pad.heic")),
];

pub fn bytes(path: &str) -> Option<&'static [u8]> {
    BYTES.iter().find(|(name, _)| *name == path).map(|(_, bytes)| *bytes)
}

pub fn add(files: &mut BTreeMap<String, String>) {
    files.insert("samples/burn.ipynb".into(), include_str!("samples/burn.ipynb").into());
    files.insert("samples/checklist.rst".into(), CHECKLIST.into());
    files.insert("samples/launch.mmd".into(), "flowchart LR\n  A[Fuel] --> B{Fine?}\n  B -->|Yes| C((Launch))".into());
    files.insert("samples/engines.csv".into(), ENGINES.into());
    files.insert("samples/flight.csv".into(), FLIGHT.clone());
    files.insert("samples/patch.svg".into(), PATCH.into());
    files.insert(
        "samples/telemetry.csv".into(),
        format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 8388608\n", "a".repeat(64)),
    );
    files.insert("samples/fin.obj".into(), include_str!("samples/fin.obj").into());
    files.insert("samples/nose.stl".into(), include_str!("samples/nose.stl").into());
    files.insert("samples/track.geojson".into(), include_str!("samples/track.geojson").into());
    files.insert("samples/track.topojson".into(), include_str!("samples/track.topojson").into());
    files.insert("samples/mission.json".into(), MISSION.into());
    files.insert("samples/flight.log".into(), LOG.clone());
    files.insert("samples/stages.tsv".into(), STAGES.into());
    // Only so that they are listed. Their content comes from `bytes`.
    files.extend(BYTES.iter().map(|(name, _)| (name.to_string(), String::new())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_long_table_is_small_enough_to_be_shown() {
        assert_eq!(FLIGHT.lines().count(), ROWS + 1);
        assert!(FLIGHT.len() < 1_048_576);
    }
}
