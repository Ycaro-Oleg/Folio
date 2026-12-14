//! Library persistence: versioned format, migrations, atomic writes, rotating backups,
//! crash recovery and the single-instance lock.
//!
//! library.json holds the whole [`Book`] plus a top-level `"version"`. Files without it are
//! format 1 (everything before V2.0). Saves are debounced: once the board has been quiet for a
//! moment the UI thread takes a [`snapshot`] of the book (a plain memory copy) and a background
//! thread serializes it and does the disk work (temp file, flush, rename, then an optional
//! backup copy in data/backups). JSON encoding never runs inside a frame.
use super::*;
use serde_json::Value;
use std::{
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Current library.json format.
pub const VERSION: u64 = 2;
/// Rolling backups kept in data/backups. Migration copies are never rotated.
pub const KEEP: usize = 20;
/// Minimum seconds between rolling backups.
pub const SPACING: u64 = 300;
/// Seconds without edits before an autosave.
const QUIET: f64 = 0.6;
/// Longest an edit waits while changes keep coming.
const LIMIT: f64 = 4.0;

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Civil UTC date for a day count since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe as i64 + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// `YYYYMMDD-HHMMSS` in UTC, used in backup file names so they sort by time.
pub fn stamp(secs: u64) -> String {
    let (y, m, d) = civil((secs / 86_400) as i64);
    let s = secs % 86_400;
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Inverse of [`stamp`].
fn unstamp(s: &str) -> Option<u64> {
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(4..6)?, n(6..8)?);
    let (hh, mm, ss) = (n(9..11)?, n(11..13)?, n(13..15)?);
    // days_from_civil, the inverse of `civil`.
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).ok()
}

/// Short relative time for the sidebar: `now`, `5m`, `3h`, `2d`, then a date.
pub fn ago(then: u64, now: u64) -> String {
    if then == 0 {
        return String::new();
    }
    let d = now.saturating_sub(then);
    match d {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", d / 60),
        3600..=86_399 => format!("{}h", d / 3600),
        86_400..=604_799 => format!("{}d", d / 86_400),
        _ => {
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let (y, m, day) = civil((then / 86_400) as i64);
            let (ny, ..) = civil((now / 86_400) as i64);
            if y == ny {
                format!("{} {day}", MONTHS[m as usize - 1])
            } else {
                format!("{} {day}, {y}", MONTHS[m as usize - 1])
            }
        }
    }
}

/// Spelled-out relative time for notices.
pub fn ago_long(then: u64, now: u64) -> String {
    let d = now.saturating_sub(then);
    let n = |v: u64, unit: &str| format!("{v} {unit}{} ago", if v == 1 { "" } else { "s" });
    match d {
        0..=59 => "moments ago".into(),
        60..=3599 => n(d / 60, "minute"),
        3600..=86_399 => n(d / 3600, "hour"),
        _ => n(d / 86_400, "day"),
    }
}

/// Why a library file could not be used as-is.
#[derive(Debug)]
pub enum Bad {
    /// Unreadable JSON or a shape the app cannot load: recover from a backup.
    Damaged(String),
    /// Written by a newer Folio: leave it alone.
    Newer(u64),
}

/// Parses library bytes of any known format and migrates them to [`VERSION`].
/// Returns the book and the format it was stored in.
pub fn parse(bytes: &[u8]) -> Result<(Book, u64), Bad> {
    let mut v: Value = serde_json::from_slice(bytes).map_err(|e| Bad::Damaged(e.to_string()))?;
    if !v.is_object() {
        return Err(Bad::Damaged("not a JSON object".into()));
    }
    let from = v.get("version").and_then(Value::as_u64).unwrap_or(1);
    if from > VERSION {
        return Err(Bad::Newer(from));
    }
    migrate(&mut v, from);
    let mut book: Book = serde_json::from_value(v).map_err(|e| Bad::Damaged(e.to_string()))?;
    book.init();
    Ok((book, from))
}

/// Upgrades a parsed library in place, one format step at a time.
pub fn migrate(v: &mut Value, from: u64) {
    if from < 2 {
        v1_to_v2(v);
    }
    v["version"] = VERSION.into();
}

/// Format 2 nests folders with `/` paths. Older folder names could contain a slash,
/// so it becomes a look-alike fullwidth solidus in folder names and project groups.
/// Ids, edit times, order and trash are filled in by [`Book::init`].
fn v1_to_v2(v: &mut Value) {
    let Some(lib) = v.get_mut("library").and_then(Value::as_object_mut) else {
        return;
    };
    let fix = |s: &mut Value| {
        if let Some(t) = s.as_str() {
            if t.contains('/') {
                *s = t.replace('/', "\u{ff0f}").into();
            }
        }
    };
    if let Some(g) = lib.get_mut("group") {
        fix(g)
    }
    if let Some(list) = lib.get_mut("folders").and_then(Value::as_array_mut) {
        list.iter_mut().for_each(fix)
    }
    if let Some(pages) = lib.get_mut("others").and_then(Value::as_array_mut) {
        for p in pages {
            if let Some(g) = p.get_mut("group") {
                fix(g)
            }
        }
    }
}

/// Serializes the book with the format version as the first key.
pub fn encode(book: &Book) -> Vec<u8> {
    let body = serde_json::to_vec(book).expect("library serializes");
    let mut out = format!("{{\"version\":{VERSION},").into_bytes();
    out.extend_from_slice(&body[1..]);
    out
}

/// Everything [`encode`] writes, copied for the save thread. Cloning only copies memory
/// (no number formatting or escaping), so a frame that starts a save stays short even for a
/// large library. Listing every field makes a new `Book` field a compile error here.
fn snapshot(b: &Book) -> Book {
    Book {
        library: b.library.clone(),
        items: b.items.clone(),
        links: b.links.clone(),
        next: b.next,
        folder: b.folder.clone(),
    }
}

pub fn backup_dir(library: &Path) -> PathBuf {
    library.parent().unwrap_or(Path::new(".")).join("backups")
}

/// Backups and migration copies, newest first by modification time.
fn backups(dir: &Path) -> Vec<PathBuf> {
    let mut list: Vec<(SystemTime, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .collect();
    list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    list.into_iter().map(|(_, p)| p).collect()
}

/// A rolling backup name: `library-YYYYMMDD-HHMMSS[-exit].json`.
fn rolling(name: &str) -> bool {
    let b = name.as_bytes();
    name.starts_with("library-")
        && name.ends_with(".json")
        && b.len() >= 23
        && b[8..16].iter().all(u8::is_ascii_digit)
        && b[16] == b'-'
        && b[17..23].iter().all(u8::is_ascii_digit)
}

/// Writes a backup of `bytes` into `dir` when the newest rolling backup is at least
/// [`SPACING`] seconds older than `at` (always for an exit backup), then keeps the newest
/// [`KEEP`]. Returns the new file, if one was written.
pub fn backup(dir: &Path, bytes: &[u8], at: u64, exit: bool) -> std::io::Result<Option<PathBuf>> {
    fs::create_dir_all(dir)?;
    let mut names: Vec<String> = fs::read_dir(dir)?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| rolling(n))
        .collect();
    names.sort();
    if !exit {
        if let Some(last) = names.last().and_then(|n| unstamp(&n[8..23])) {
            if at < last + SPACING {
                return Ok(None);
            }
        }
    }
    let mut name = format!("library-{}{}.json", stamp(at), if exit { "-exit" } else { "" });
    let mut n = 2;
    while dir.join(&name).exists() {
        name = format!("library-{}-{n}{}.json", stamp(at), if exit { "-exit" } else { "" });
        n += 1;
    }
    let file = dir.join(&name);
    write_atomic(&file, bytes)?;
    names.push(name);
    names.sort();
    let excess = names.len().saturating_sub(KEEP);
    for old in &names[..excess] {
        let _ = fs::remove_file(dir.join(old));
    }
    Ok(Some(file))
}

/// Writes a temp file, flushes it to disk and renames it over `path`.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// What startup found on disk.
pub struct Loaded {
    pub book: Book,
    /// Shown once in the notice line (recovery or migration).
    pub notice: String,
    /// The file must be (re)written: new, migrated or recovered.
    pub save: bool,
}

/// Loads library.json, migrating old formats and recovering from the newest valid backup
/// when the file is damaged. The damaged file is renamed, never deleted.
/// Fails only when the file is from a newer Folio or cannot be read or set aside.
pub fn load(path: &Path) -> Result<Loaded, String> {
    let dir = backup_dir(path);
    if !path.exists() {
        let legacy = path.with_file_name("paper.json");
        let book = fs::read(&legacy)
            .ok()
            .and_then(|b| parse(&b).ok())
            .map(|(b, _)| b)
            .unwrap_or_else(|| {
                let mut b = Book::default();
                b.init();
                b
            });
        return Ok(Loaded {
            book,
            notice: String::new(),
            save: true,
        });
    }
    let bytes = fs::read(path).map_err(|e| format!("Folio could not read {}: {e}", path.display()))?;
    match parse(&bytes) {
        Ok((book, from)) => {
            if from < VERSION {
                // Keep the original next to the backups before the first save rewrites it.
                let _ = fs::create_dir_all(&dir);
                let _ = fs::write(dir.join(format!("before-v{VERSION}-{}.json", stamp(now()))), &bytes);
            }
            Ok(Loaded {
                book,
                notice: String::new(),
                save: from < VERSION,
            })
        }
        Err(Bad::Newer(v)) => Err(format!(
            "This library was saved by a newer version of Folio (format {v}). Update Folio to open it. Nothing was changed."
        )),
        Err(Bad::Damaged(why)) => {
            let kept = path.with_file_name(format!("library.damaged-{}.json", stamp(now())));
            fs::rename(path, &kept)
                .or_else(|_| fs::copy(path, &kept).map(|_| ()))
                .map_err(|e| format!("library.json is damaged and could not be set aside: {e}"))?;
            let kept_name = kept.file_name().unwrap().to_string_lossy().into_owned();
            for file in backups(&dir) {
                let Ok(raw) = fs::read(&file) else { continue };
                if let Ok((book, _)) = parse(&raw) {
                    let when = file
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    return Ok(Loaded {
                        book,
                        notice: format!(
                            "Library was damaged · restored the backup from {} · original kept as {kept_name}",
                            ago_long(when, now())
                        ),
                        save: true,
                    });
                }
            }
            let mut book = Book::default();
            book.init();
            Ok(Loaded {
                book,
                notice: format!("Library was damaged ({why}) and no backup was found · original kept as {kept_name}"),
                save: true,
            })
        }
    }
}

/// Everything main() needs to start a real (non-capture) session.
pub struct Start {
    pub book: Book,
    pub lock: fs::File,
    pub notice: String,
    pub save: bool,
}

/// Why the app must not start.
pub enum Refusal {
    /// Another Folio holds the library lock.
    Running,
    Other(String),
}

/// Takes the single-instance lock, then loads the library.
pub fn open(path: &Path) -> Result<Start, Refusal> {
    use std::os::windows::fs::OpenOptionsExt;
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))
        .map_err(|e| Refusal::Other(format!("Folio could not create its data folder: {e}")))?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .share_mode(0)
        .open(path.with_extension("lock"))
        .map_err(|e| {
            // ERROR_SHARING_VIOLATION: the other window still has the lock open.
            if e.raw_os_error() == Some(32) {
                Refusal::Running
            } else {
                Refusal::Other(format!("Folio could not open its library lock: {e}"))
            }
        })?;
    let loaded = load(path).map_err(Refusal::Other)?;
    Ok(Start {
        book: loaded.book,
        lock,
        notice: loaded.notice,
        save: loaded.save,
    })
}

/// Explains why this copy is closing. When another window owns the library it is
/// brought to the front afterwards so the user lands where their projects are.
pub fn refuse(why: Refusal) {
    let (title, body) = match &why {
        Refusal::Running => (
            "Folio is already open",
            "Folio is already running in another window, with all your projects.\n\n\
             Only one window can edit the library at a time, so nothing gets overwritten. \
             This copy will close and the open window comes to the front."
                .to_string(),
        ),
        Refusal::Other(e) => ("Folio can't open your library", e.clone()),
    };
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(body)
        .set_level(rfd::MessageLevel::Info)
        .show();
    if matches!(why, Refusal::Running) {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        // The window title set in main().
        let title: Vec<u16> = "Folio".encode_utf16().chain([0]).collect();
        // Plain Win32 calls on a window handle owned by another process; no memory is shared.
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if !hwnd.is_null() {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Copy {
    None,
    Rolling,
    Exit,
}

struct Job {
    /// Serialized on the save thread.
    book: Box<Book>,
    path: PathBuf,
    copy: Copy,
}

/// Debounced saving with disk work on a background thread.
#[derive(Default)]
pub struct Store {
    worker: Option<(mpsc::Sender<Job>, mpsc::Receiver<Result<(), String>>)>,
    /// Unsaved changes exist.
    pub pending: bool,
    first: f64,
    last: f64,
    busy: usize,
    retry: f64,
}

impl Store {
    /// Records a change at `time` (seconds of UI time).
    pub fn change(&mut self, time: f64) {
        if !self.pending {
            self.first = time;
        }
        self.pending = true;
        self.last = time;
    }
    /// Seconds until the pending save is due (0 when due now).
    pub fn wait(&self, time: f64) -> f64 {
        let quiet = self.last + QUIET - time;
        let limit = self.first + LIMIT - time;
        quiet.min(limit).max(self.retry - time).max(0.)
    }
    fn send(&mut self, job: Job) {
        let (tx, _) = self.worker.get_or_insert_with(|| {
            let (tx, jobs) = mpsc::channel::<Job>();
            let (done, rx) = mpsc::channel();
            thread::Builder::new()
                .name("folio-save".into())
                .spawn(move || {
                    for job in jobs {
                        let _ = done.send(run(&job));
                    }
                })
                .expect("save thread");
            (tx, rx)
        });
        if tx.send(job).is_ok() {
            self.busy += 1;
        }
    }
    /// Collects finished writes. Returns the last error, if any.
    fn poll(&mut self, block: bool) -> Option<String> {
        let mut error = None;
        let Some((_, rx)) = &self.worker else {
            return None;
        };
        while self.busy > 0 {
            let got = if block {
                rx.recv().map_err(|_| ())
            } else {
                rx.try_recv().map_err(|_| ())
            };
            match got {
                Ok(r) => {
                    self.busy -= 1;
                    if let Err(e) = r {
                        error = Some(e)
                    }
                }
                Err(()) if block => {
                    self.busy = 0;
                    error = Some("Save thread stopped".into());
                }
                Err(()) => break,
            }
        }
        error
    }
}

fn run(job: &Job) -> Result<(), String> {
    let bytes = encode(&job.book);
    write_atomic(&job.path, &bytes).map_err(|e| e.to_string())?;
    if job.copy != Copy::None {
        backup(&backup_dir(&job.path), &bytes, now(), job.copy == Copy::Exit)
            .map_err(|e| format!("backup: {e}"))?;
    }
    Ok(())
}

impl App {
    /// Moves change flags into the store. Board edits (`dirty`) also stamp the active
    /// project's edit time; library-only changes (`lib.touched`) do not.
    fn absorb(&mut self, time: f64) {
        if self.dirty {
            self.dirty = false;
            self.data.library.edited = now();
            self.lib.store.change(time);
        }
        if self.lib.touched {
            self.lib.touched = false;
            self.lib.store.change(time);
        }
    }
    /// Called once per frame: saves after a short quiet period, never while a pointer
    /// button is held, and only schedules a repaint while a save is pending.
    pub fn autosave(&mut self, ctx: &Context) {
        let time = ctx.input(|i| i.time);
        if let Some(e) = self.lib.store.poll(false) {
            self.notice = format!("Couldn't save the library: {e}");
            self.lib.store.change(time);
            self.lib.store.retry = time + 5.;
        }
        self.absorb(time);
        if !self.shot.is_empty() {
            self.lib.store.pending = false;
            return;
        }
        if !self.lib.store.pending {
            return;
        }
        let wait = self.lib.store.wait(time);
        if wait > 0. || ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint_after(Duration::from_secs_f64(wait.max(0.05)));
            return;
        }
        self.lib.store.pending = false;
        self.lib.store.send(Job {
            book: Box::new(snapshot(&self.data)),
            path: self.path.clone(),
            copy: Copy::Rolling,
        });
        ctx.request_repaint_after(Duration::from_millis(250));
    }
    /// Saves now and waits for the disk. Used by tests and before risky operations.
    pub fn save_board(&mut self) {
        self.flush(Copy::Rolling);
    }
    /// Final save on exit, always with an exit backup.
    pub fn shutdown(&mut self) {
        self.flush(Copy::Exit);
    }
    fn flush(&mut self, copy: Copy) {
        self.absorb(0.);
        if !self.shot.is_empty() || (!self.lib.store.pending && copy != Copy::Exit) {
            self.lib.store.pending = false;
            return;
        }
        self.lib.store.send(Job {
            book: Box::new(snapshot(&self.data)),
            path: self.path.clone(),
            copy,
        });
        match self.lib.store.poll(true) {
            Some(e) => {
                self.notice = format!("Couldn't save the library: {e}");
                self.lib.store.pending = true;
            }
            None => self.lib.store.pending = false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A library.json written by the V1 app: two folders (one with a slash in its name),
    /// an active project and one other project with a note and a link.
    const V1: &str = include_str!("../fixtures/library-v1.json");

    fn scratch(name: &str) -> PathBuf {
        let dir = Path::new(crate::terminal::root())
            .join("build/qa-local/storage")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn dates() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_765_650_000), "20251213-182000");
        assert_eq!(stamp(951_782_400), "20000229-000000");
        for t in [0, 951_782_400, 1_765_650_000, 1_765_650_000 + 86_400 * 400 + 3_599] {
            assert_eq!(unstamp(&stamp(t)), Some(t));
        }
        assert_eq!(ago(1000, 1030), "now");
        assert_eq!(ago(1000, 1000 + 300), "5m");
        assert_eq!(ago(1000, 1000 + 7200), "2h");
        assert_eq!(ago(1000, 1000 + 86_400 * 3), "3d");
        assert_eq!(ago(1_765_650_000, 1_765_650_000 + 86_400 * 9), "Dec 13");
        assert_eq!(ago(0, 5), "");
    }

    #[test]
    fn migrates_v1_fixture() {
        let (book, from) = parse(V1.as_bytes()).unwrap();
        assert_eq!(from, 1);
        let l = &book.library;
        assert_eq!(l.project, "Sketchbook");
        assert_eq!(l.group, "Personal");
        assert!(l.right);
        assert!(l.folders.contains(&"Client\u{ff0f}2025".to_string()));
        assert!(l.folders.iter().all(|f| !f.contains('/')));
        assert_eq!(l.others.len(), 1);
        assert_eq!(l.others[0].group, "Client\u{ff0f}2025");
        assert_eq!(l.others[0].project, "Landing page");
        assert_eq!(l.others[0].items.len(), 2);
        assert_eq!(l.others[0].links, vec![(11, 12)]);
        // Fresh ids for every project and a serial above them.
        assert!(l.id > 0 && l.others[0].id > 0 && l.id != l.others[0].id);
        assert!(l.serial > l.id.max(l.others[0].id));
        assert_eq!(book.items.len(), 2);
        assert_eq!(book.next, 13);
        // Re-encoding yields format 2 and round-trips.
        let bytes = encode(&book);
        assert!(bytes.starts_with(b"{\"version\":2,"));
        let (again, from) = parse(&bytes).unwrap();
        assert_eq!(from, 2);
        assert_eq!(again.library.id, l.id);
        assert_eq!(again.library.others[0].id, l.others[0].id);
        assert_eq!(serde_json::to_value(&again).unwrap(), serde_json::to_value(&book).unwrap());
    }

    #[test]
    fn newer_format_is_left_alone() {
        let dir = scratch("newer");
        let path = dir.join("library.json");
        fs::write(&path, br#"{"version":99,"items":[],"links":[],"next":1,"folder":""}"#).unwrap();
        assert!(load(&path).is_err());
        assert!(path.exists());
        assert!(!dir.join("backups").exists());
    }

    #[test]
    fn migration_keeps_original_copy() {
        let dir = scratch("migrate");
        let path = dir.join("library.json");
        fs::write(&path, V1).unwrap();
        let loaded = load(&path).unwrap();
        assert!(loaded.save);
        let copies: Vec<_> = fs::read_dir(dir.join("backups")).unwrap().flatten().collect();
        assert_eq!(copies.len(), 1);
        assert_eq!(fs::read_to_string(copies[0].path()).unwrap(), V1);
        // The copy is not a rolling backup, so rotation never removes it.
        assert!(!rolling(&copies[0].file_name().to_string_lossy()));
    }

    #[test]
    fn backup_rotation() {
        let dir = scratch("rotate");
        let start = 1_765_650_000;
        assert!(backup(&dir, b"{}", start, false).unwrap().is_some());
        // Within five minutes: skipped.
        assert!(backup(&dir, b"{}", start + 120, false).unwrap().is_none());
        assert!(backup(&dir, b"{}", start + SPACING - 1, false).unwrap().is_none());
        assert!(backup(&dir, b"{}", start + SPACING, false).unwrap().is_some());
        // Exit backups ignore the spacing.
        assert!(backup(&dir, b"{}", start + SPACING + 1, true).unwrap().is_some());
        fs::write(dir.join("before-v2-20250101-000000.json"), "{}").unwrap();
        for i in 2..40 {
            backup(&dir, format!("{{\"n\":{i}}}").as_bytes(), start + SPACING * i, false).unwrap();
        }
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        let rolling_names: Vec<_> = names.iter().filter(|n| rolling(n)).collect();
        assert_eq!(rolling_names.len(), KEEP);
        assert!(names.contains(&"before-v2-20250101-000000.json".to_string()));
        let newest = rolling_names.last().unwrap();
        assert_eq!(fs::read_to_string(dir.join(newest)).unwrap(), "{\"n\":39}");
        assert_eq!(**newest, format!("library-{}.json", stamp(start + SPACING * 39)));
    }

    #[test]
    fn recovers_from_corrupt_file() {
        let dir = scratch("recover");
        let path = dir.join("library.json");
        let backups = dir.join("backups");
        fs::create_dir_all(&backups).unwrap();
        let mut good = Book::default();
        good.init();
        good.library.project = "Recovered board".into();
        fs::write(backups.join("library-20251201-100000.json"), encode(&good)).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        // A newer but truncated backup must be skipped.
        fs::write(backups.join("library-20251201-110000.json"), b"{\"version\":2,\"items\":[").unwrap();
        fs::write(&path, b"{\"version\":2,\"library\":{\"proj").unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.book.library.project, "Recovered board");
        assert!(loaded.save);
        assert!(loaded.notice.contains("restored the backup"), "{}", loaded.notice);
        assert!(!path.exists());
        let kept: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("library.damaged-"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read(kept[0].path()).unwrap(), b"{\"version\":2,\"library\":{\"proj");
        // No backup at all: a fresh library, the damaged file still kept.
        let empty = scratch("recover-empty");
        let path = empty.join("library.json");
        fs::write(&path, b"not json").unwrap();
        let loaded = load(&path).unwrap();
        assert!(loaded.notice.contains("no backup"), "{}", loaded.notice);
        assert_eq!(loaded.book.library.project, "Sketchbook");
        assert_eq!(fs::read_dir(&empty).unwrap().count(), 1);
    }

    #[test]
    fn debounce_timing() {
        let mut s = Store::default();
        s.change(10.);
        assert!(s.wait(10.) > 0.5);
        assert_eq!(s.wait(10.7), 0.);
        // Continuous edits still save within LIMIT seconds.
        for i in 0..40 {
            s.change(10. + i as f64 * 0.1);
        }
        assert_eq!(s.wait(14.), 0.);
    }

    #[test]
    fn single_instance_lock() {
        let dir = scratch("lock");
        let path = dir.join("library.json");
        let first = open(&path).unwrap_or_else(|_| panic!("first open"));
        assert!(first.save, "a new library is written on the first save");
        assert!(matches!(open(&path), Err(Refusal::Running)));
        drop(first);
        assert!(open(&path).is_ok(), "the lock is released when the window closes");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn autosave_waits_then_writes_in_background() {
        let dir = scratch("autosave");
        let ctx = Context::default();
        let mut app = App::headless(&ctx, dir.join("library.json"));
        let frame = |app: &mut App, t: f64, press: Option<bool>| {
            let events = press
                .map(|pressed| {
                    vec![Event::PointerButton {
                        pos: pos2(10., 10.),
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::default(),
                    }]
                })
                .unwrap_or_default();
            let _ = ctx.run(RawInput { time: Some(t), events, ..Default::default() }, |ctx| app.autosave(ctx));
        };
        app.dirty = true;
        frame(&mut app, 1.0, None);
        assert!(app.lib.store.pending && !app.dirty);
        assert!(app.data.library.edited > 0, "board edits stamp the project");
        frame(&mut app, 1.4, None);
        assert!(app.lib.store.pending, "still inside the quiet period");
        frame(&mut app, 1.7, None);
        assert!(!app.lib.store.pending, "handed to the save thread");
        assert!(app.lib.store.poll(true).is_none());
        let (_, from) = parse(&fs::read(&app.path).unwrap()).unwrap();
        assert_eq!(from, VERSION);
        // Nothing is written while a pointer button is held.
        app.lib.touched = true;
        frame(&mut app, 2.0, Some(true));
        frame(&mut app, 3.0, None);
        assert!(app.lib.store.pending);
        frame(&mut app, 3.1, Some(false));
        frame(&mut app, 3.2, None);
        assert!(!app.lib.store.pending);
        // Exit always leaves an exit backup next to the rolling one.
        app.shutdown();
        let names: Vec<String> = backups(&backup_dir(&app.path))
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names[0].ends_with("-exit.json"), "{names:?}");
        fs::remove_dir_all(dir).unwrap();
    }

    /// A heavy library: 40 projects of 160 items. Half are sketches and drawings with four
    /// 120-point strokes each (about 1.5 million points, roughly 30 MB of JSON).
    fn large_book() -> Book {
        let items = |base: u64| -> Vec<Item> {
            (0..160u64)
                .map(|i| {
                    let kind = [SKETCH, NOTE, DRAWING, RECT][i as usize % 4];
                    let mut o = Item::new(base + i, kind, i as f32 * 13.7, i as f32 * -7.3, "C:/work/board".into());
                    if kind == SKETCH || kind == DRAWING {
                        for s in 0..4 {
                            let line = (0..120)
                                .map(|p| [p as f32 * 1.37 + s as f32, (p as f32 * 0.21).sin() * 40.17])
                                .collect();
                            o.push_stroke(line, Pen::default());
                        }
                    } else {
                        o.body = "Keep the navigation bar identical across both layouts. ".repeat(3);
                    }
                    o
                })
                .collect()
        };
        let mut book = Book::default();
        book.init();
        book.items = items(100_000);
        for n in 0..39u64 {
            let mut page = library::Page::default();
            page.project = format!("Project {n}");
            page.items = items(n * 1000);
            page.links = (0..100).map(|i| (n * 1000 + i, n * 1000 + i + 1)).collect();
            book.library.others.push(page);
        }
        book
    }

    /// The frame that starts a save pays for a memory snapshot, not for JSON encoding,
    /// and the save thread still writes exactly what `encode` produces.
    #[test]
    fn large_library_saves_off_the_ui_thread() {
        use std::time::Instant;
        let dir = scratch("large");
        let ctx = Context::default();
        let mut app = App::headless(&ctx, dir.join("library.json"));
        app.data = large_book();
        let fastest = |f: &mut dyn FnMut()| {
            (0..3)
                .map(|_| {
                    let t = Instant::now();
                    f();
                    t.elapsed()
                })
                .min()
                .unwrap()
        };
        let mut size = 0;
        let inline = fastest(&mut || size = encode(&app.data).len());
        let copy = fastest(&mut || drop(snapshot(&app.data)));
        let frame = |app: &mut App, t: f64| {
            let start = Instant::now();
            let _ = ctx.run(RawInput { time: Some(t), ..Default::default() }, |ctx| app.autosave(ctx));
            start.elapsed()
        };
        app.dirty = true;
        frame(&mut app, 1.0);
        let save = frame(&mut app, 5.5);
        assert!(!app.lib.store.pending, "handed to the save thread");
        println!(
            "library {:.1} MB: encoding in the frame {inline:?}, snapshot {copy:?}, frame that starts the save {save:?}",
            size as f64 / 1e6
        );
        assert!(app.lib.store.poll(true).is_none());
        // The save frame stamped the project's edit time first; the file holds that state.
        assert!(fs::read(&app.path).unwrap() == encode(&app.data), "the save thread writes the encoded library");
        assert!(save * 2 < inline, "starting a save ({save:?}) should cost far less than encoding ({inline:?})");
        fs::remove_dir_all(dir).unwrap();
    }
}
