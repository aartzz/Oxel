use crate::{Problem, Settings, SettingsError, TEMPLATE, line_of};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
type Shared = Arc<Mutex<(Settings, Vec<Problem>, Vec<async_channel::Sender<()>>)>>;

pub struct SettingsFile {
    path: PathBuf,
    state: Shared,
    edit_lock: Mutex<()>,
    watch: Mutex<(Option<RecommendedWatcher>, bool)>,
}
impl SettingsFile {
    pub fn open(path: PathBuf) -> Self {
        let state: Shared = Arc::new(Mutex::new((Settings::default(), Vec::new(), Vec::new())));
        apply(&state, load(&path));
        let (tx, rx) = mpsc::channel();
        let mut w = notify::recommended_watcher(move |r| drop(tx.send(r))).ok();
        let watching = watch_dir(&mut w, &path);
        if w.is_some() {
            let (p, st) = (path.clone(), Arc::clone(&state));
            let _ = std::thread::Builder::new().name("settings-watch".into()).spawn(move || {
                while rx.recv().is_ok() {
                    while rx.recv_timeout(Duration::from_millis(100)).is_ok() {}
                    apply(&st, load(&p));
                }
            });
        }
        Self { path, state, edit_lock: Mutex::new(()), watch: Mutex::new((w, watching)) }
    }
    pub fn current(&self) -> (Settings, Vec<Problem>) {
        let st = self.state.lock().unwrap();
        (st.0.clone(), st.1.clone())
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn changes(&self) -> async_channel::Receiver<()> {
        let (tx, rx) = async_channel::bounded(1);
        self.state.lock().unwrap().2.push(tx);
        rx
    }
    pub fn edit(&self, key: &[&str], value: impl Into<Value>) -> Result<(), SettingsError> {
        let (&leaf, parents) = key.split_last().ok_or(SettingsError::EmptyKey)?;
        let _guard = self.edit_lock.lock().unwrap();
        let target = resolve(&self.path);
        let text = match fs::read_to_string(&target) {
            Ok(s) => s,
            Err(e) if e.kind() == ErrorKind::NotFound => TEMPLATE.into(),
            Err(e) => return Err(e.into()),
        };
        let mut doc = text.parse::<DocumentMut>().map_err(|e| SettingsError::Syntax {
            line: e.span().map_or(1, |s| line_of(&text, s.start)),
            message: e.message().into(),
        })?;
        set_key(&mut doc, parents, leaf, value.into())?;
        let out = doc.to_string();
        let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".settings.tmp.{}.{}", std::process::id(), TMP_SEQ.fetch_add(1, Ordering::Relaxed)));
        let res = OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| {
            f.write_all(out.as_bytes())?;
            f.sync_all()?;
            fs::rename(&tmp, &target)
        });
        res.inspect_err(|_| drop(fs::remove_file(&tmp)))?;
        if let Ok(mut w) = self.watch.lock()
            && !w.1
        {
            w.1 = watch_dir(&mut w.0, &self.path);
        }
        apply(&self.state, Settings::parse(&out));
        Ok(())
    }
}
fn load(p: &Path) -> (Settings, Vec<Problem>) {
    match fs::read_to_string(p) {
        Ok(t) => Settings::parse(&t),
        Err(e) if e.kind() == ErrorKind::NotFound => (Settings::default(), Vec::new()),
        Err(e) => (Settings::default(), vec![Problem { line: 1, message: format!("Could not read settings: {e}") }]),
    }
}
fn resolve(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        let mut cur = path.to_path_buf();
        for _ in 0..16 {
            let Ok(Some(l)) = fs::symlink_metadata(&cur)
                .and_then(|m| m.file_type().is_symlink().then(|| fs::read_link(&cur)).transpose())
            else {
                break;
            };
            cur = if l.is_absolute() { l } else { cur.parent().map_or(l.clone(), |p| p.join(&l)) };
        }
        cur
    })
}
fn watch_dir(w: &mut Option<RecommendedWatcher>, p: &Path) -> bool {
    let dir = resolve(p).parent().and_then(|d| fs::canonicalize(d).ok());
    dir.and_then(|d| w.as_mut()?.watch(&d, RecursiveMode::NonRecursive).ok()).is_some()
}
fn apply(state: &Shared, (s, p): (Settings, Vec<Problem>)) {
    let mut st = state.lock().unwrap();
    if st.0 != s || st.1 != p {
        (st.0, st.1) = (s, p);
        st.2.retain(|tx| !matches!(tx.try_send(()), Err(async_channel::TrySendError::Closed(_))));
    }
}
fn set_key(doc: &mut DocumentMut, parents: &[&str], leaf: &str, mut val: Value) -> Result<(), SettingsError> {
    let find = |t: &dyn TableLike, s: &str| {
        let alt = s.replace('_', "-");
        t.contains_key(s).then(|| s.into()).or_else(|| t.contains_key(&alt).then_some(alt))
    };
    let mut t: &mut dyn TableLike = doc.as_table_mut();
    for &seg in parents {
        let k = find(t, seg).unwrap_or_else(|| {
            t.insert(seg, Item::Table(Table::new()));
            seg.into()
        });
        t = t.get_mut(&k).unwrap().as_table_like_mut().ok_or_else(|| SettingsError::NotATable(seg.into()))?;
    }
    if let Some(Item::Value(old)) = find(t, leaf).and_then(|k| t.get_mut(&k)) {
        *val.decor_mut() = old.decor().clone();
        *old = val;
    } else {
        t.insert(leaf, Item::Value(val));
    }
    Ok(())
}
