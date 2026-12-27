use settings::SettingsFile;
use std::fs;

// Own process so the first temporary name is deterministic.
#[test]
fn settings_save_preserves_an_existing_temporary_file() {
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("oxel-settings-collision-{pid}"));
    fs::create_dir(&dir).unwrap();
    let existing = dir.join(format!(".settings.tmp.{pid}.0"));
    fs::write(&existing, "previous draft").unwrap();
    let path = dir.join("settings.toml");
    SettingsFile::open(path.clone()).edit(&["theme", "mode"], "dark").unwrap();
    assert_eq!(fs::read_to_string(existing).unwrap(), "previous draft");
    assert!(fs::read_to_string(path).unwrap().contains("dark"));
    fs::remove_dir_all(dir).unwrap();
}
