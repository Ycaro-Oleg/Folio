//! Live terminals: ConPTY sessions (portable-pty) rendered from a vt100 screen.
//!
//! A [`Terminal`] owns one process. Rendering keeps the session's rows and columns fixed
//! while the canvas zooms (only pane resizes reflow), draws 16/256/truecolor cells with
//! bold, italic, underline and inverse, a blinking cursor, mouse selection, scrollback with
//! an auto-hiding scrollbar, and an overlay to restart an exited session. [`Terminal::status`]
//! derives Starting, Working, Needs input, Idle or Exited from the screen and process state.
use crate::theme::{fade, mix, t, NIGHT};
use eframe::egui::{text::LayoutJob, *};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::{
    cell::{Cell, RefCell},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
pub const NAMES: [&str; 4] = ["Claude", "Codex", "Gemini", "PowerShell"];
/// Maps a Windows drive path such as U:/x to its default WSL mount /mnt/u/x.
pub fn wsl_mount(p: &str) -> String {
    let p = p.replace('\\', "/");
    let b = p.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        format!("/mnt/{}{}", (b[0] as char).to_ascii_lowercase(), &p[2..])
    } else {
        p
    }
}
/// Folio's home folder: data/, build/ runtimes and captures live under it.
/// FOLIO_HOME wins. A copy under <repo>/build or a cargo target uses the source checkout.
/// Any other installed copy keeps its data in %LOCALAPPDATA%/Folio.
pub fn root() -> &'static str {
    static R: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let norm = |p: &Path| p.to_string_lossy().replace('\\', "/");
        if let Some(h) = std::env::var_os("FOLIO_HOME").filter(|h| !h.is_empty()) {
            return norm(Path::new(&h));
        }
        // Release zips (rust/release.ps1 sets FOLIO_RELEASE, see build.rs) compile in no local path.
        #[cfg(folio_release)]
        let source = PathBuf::new();
        #[cfg(not(folio_release))]
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        if cfg!(test) {
            return norm(&source);
        }
        if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
            if dir.file_name().is_some_and(|n| n == "build") && dir.parent().is_some_and(|p| p.join("rust").is_dir()) {
                return norm(dir.parent().unwrap());
            }
            if dir.components().any(|c| c.as_os_str().to_string_lossy().starts_with("target")) && source.is_dir() {
                return norm(&source);
            }
        }
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("Folio");
        let _ = std::fs::create_dir_all(&local);
        norm(&local)
    })
}
type Output = Arc<Mutex<Box<dyn Write + Send>>>;
/// Output timing shared with the reader thread.
#[derive(Default)]
struct Activity {
    last: Option<Instant>,
    generation: u64,
}
struct Proc {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
}
/// What a session is doing, derived from its screen and process state.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Starting,
    Idle,
    Working,
    /// The program shows a question, an approval or trust prompt, or a choice list.
    NeedsInput,
    Exited(Option<u32>),
}
/// Visible changes within this long of now mean the program is working.
const BUSY: Duration = Duration::from_millis(1200);
/// A new session counts as started once its screen held still this long.
const SETTLE: Duration = Duration::from_millis(900);
/// A prompt whose text (spinners and timers aside) held still this long needs the user, even
/// while a spinner beside it keeps the screen changing.
const ASK_CALM: Duration = Duration::from_millis(500);
/// Output within this long of a keystroke is the echo of typing, not work.
const ECHO: Duration = Duration::from_millis(350);
/// Watches the live screen for the status chip: when its text last changed, both as shown
/// and with spinner glyphs and digits taken out, and whether its last lines ask the user
/// something. Output that leaves the text unchanged (cursor blinks, identical redraws, title
/// updates) is not work.
#[derive(Default, Debug)]
pub struct Watch {
    generation: u64,
    raw: u64,
    calm: u64,
    raw_at: Option<Instant>,
    calm_at: Option<Instant>,
    asks: bool,
}
impl Watch {
    /// Takes in the live screen's rows after output that arrived at `at`.
    pub fn observe(&mut self, rows: &[String], at: Instant) {
        use std::hash::{Hash, Hasher};
        let hash = |s: &str| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            s.hash(&mut h);
            h.finish()
        };
        let text = rows.join("\n");
        let calm: String = text.chars().filter(|c| !spinner_glyph(*c) && !c.is_ascii_digit()).collect();
        let (raw, calm) = (hash(&text), hash(&calm));
        // The first visible text counts as a change; a blank screen is no output yet.
        if raw != self.raw && (self.raw_at.is_some() || !text.trim().is_empty()) {
            self.raw = raw;
            self.raw_at = Some(at);
        }
        if calm != self.calm && self.raw_at.is_some() {
            self.calm = calm;
            self.calm_at = Some(at);
        }
        // Tall panes leave blank rows below a prompt: look at the last lines with content.
        let mut lines: Vec<&str> = rows.iter().map(|l| l.trim_end()).collect();
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        self.asks = asks_for_input(&lines[lines.len().saturating_sub(16)..].join("\n"));
    }
    /// The state at `now`, given the last keystroke. Starting until the screen shows text.
    pub fn status(&self, now: Instant, input: Option<Instant>) -> Status {
        let Some(changed) = self.raw_at else {
            return Status::Starting;
        };
        let calm = now.saturating_duration_since(self.calm_at.unwrap_or(changed));
        if self.asks && calm >= ASK_CALM {
            return Status::NeedsInput;
        }
        let echo = input.is_some_and(|i| changed.saturating_duration_since(i) < ECHO);
        if now.saturating_duration_since(changed) < BUSY && !echo {
            Status::Working
        } else if self.asks {
            Status::NeedsInput
        } else {
            Status::Idle
        }
    }
    /// Time from `now` until the state can change without new output.
    pub fn due(&self, now: Instant, settled: bool) -> Option<Duration> {
        let changed = self.raw_at?;
        let mut at = vec![changed + BUSY];
        if !settled {
            at.push(changed + SETTLE);
        }
        if self.asks {
            at.push(self.calm_at.unwrap_or(changed) + ASK_CALM);
        }
        at.into_iter().filter(|t| *t > now).map(|t| t - now).min()
    }
}
/// Spinner frames the agent CLIs animate beside a prompt or while working: Braille dots
/// (Gemini and most Node CLIs), Claude Code's stars and the quarter circles.
fn spinner_glyph(c: char) -> bool {
    ('\u{2800}'..='\u{28FF}').contains(&c) || "·✢✳✶✻✽✺✹✷✸◐◓◑◒◴◷◶◵".contains(c)
}
/// A text selection in cell coordinates. Rows count from the top of the live screen,
/// so rows in the scrollback are negative and the selection follows content when scrolling.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Selection {
    pub anchor: (i32, u16),
    pub head: (i32, u16),
    pub dragging: bool,
}
impl Selection {
    /// Start and end, inclusive, in reading order.
    pub fn ordered(&self) -> ((i32, u16), (i32, u16)) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
    fn contains(&self, row: i32, col: u16) -> bool {
        let (a, b) = self.ordered();
        (row, col) >= a && (row, col) <= b
    }
}
pub struct Terminal {
    pub bridge: Option<crate::agent::Bridge>,
    /// Claude's conversation id for this session, when Folio chose or resumed it.
    pub session: String,
    /// Provider index: 0 Claude, 1 Codex, 2 Gemini, 3 shell.
    pub kind: usize,
    pub linux: bool,
    proc: Option<Proc>,
    writer: Output,
    parser: Arc<Mutex<vt100::Parser>>,
    size: (u16, u16),
    pub ended: bool,
    /// Exit code once the process ended.
    pub code: Option<u32>,
    activity: Arc<Mutex<Activity>>,
    spawned: Instant,
    input: Cell<Option<Instant>>,
    settled: bool,
    watch: Watch,
    /// Distinguishes this session from any other, including a later one in the same pane.
    pub serial: u64,
    selection: Cell<Option<Selection>>,
    toast: RefCell<Option<(String, Instant)>>,
    skip_text: RefCell<Option<String>>,
    scrolled: Option<Instant>,
    wheel: f32,
    stopping: Option<Instant>,
}
fn size(r: u16, c: u16) -> PtySize {
    PtySize {
        rows: r,
        cols: c,
        pixel_width: 0,
        pixel_height: 0,
    }
}
/// Program and arguments for a local Windows session, found by provider discovery.
fn command(k: usize) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let l = crate::providers::resolve(k)?;
    Ok((l.exe, l.args))
}
impl Terminal {
    #[cfg(test)]
    pub fn spawn(k: usize, folder: &Path, ctx: Context, version: bool) -> Result<Self, String> {
        Self::open(k, folder, ctx, version, "")
    }
    pub fn open(
        k: usize,
        folder: &Path,
        ctx: Context,
        version: bool,
        startup: &str,
    ) -> Result<Self, String> {
        Self::launch(k, folder, ctx, version, startup, &[])
    }
    /// Starts a session with `extra` arguments after the program (for agents, such as the
    /// flags that continue the last conversation or name a new one).
    pub fn launch(
        k: usize,
        folder: &Path,
        ctx: Context,
        version: bool,
        startup: &str,
        extra: &[String],
    ) -> Result<Self, String> {
        let linux = crate::workspace::split(&folder.to_string_lossy());
        if !folder.is_dir() {
            return Err("Choose an existing working directory".into());
        }
        let (exe, mut args) = if let Some((distro, path)) = &linux {
            let mut args: Vec<PathBuf> = ["-d", distro, "--cd", path, "--exec", "/bin/bash"]
                .into_iter()
                .map(PathBuf::from)
                .collect();
            if k == 3 {
                if startup.is_empty() {
                    args.push("-i".into())
                } else {
                    args.extend(["-ic".into(), startup.into()]);
                }
            } else {
                let name = crate::providers::IDS[k];
                let bin = if k == 0 {
                    name.to_string()
                } else {
                    crate::providers::pinned(name).unwrap_or_else(|| name.to_string())
                };
                args.extend([
                    "-ic".into(),
                    r#"exec "$@""#.into(),
                    "folio".into(),
                    bin.into(),
                ]);
            }
            (PathBuf::from(crate::workspace::WSL), args)
        } else {
            command(k)?
        };
        if k == 3 && linux.is_none() && !startup.is_empty() {
            args.extend(["-NoExit".into(), "-Command".into(), startup.into()]);
        }
        // Claude conversations get an id Folio knows, so Continue can find this pane's own
        // conversation even when several Claude panes share a folder.
        let mut session = String::new();
        if k < 3 && !version {
            args.extend(extra.iter().map(PathBuf::from));
            let after = |flag: &str| extra.iter().position(|a| a == flag).and_then(|i| extra.get(i + 1)).cloned();
            if k == 0 {
                if let Some(id) = after("--resume").or_else(|| after("--session-id")) {
                    session = id;
                } else if !extra.iter().any(|a| a == "--continue") {
                    session = crate::crew::new_uuid();
                    args.extend(["--session-id".into(), PathBuf::from(&session)]);
                }
            }
        }
        if !exe.exists() {
            return Err(format!("Missing {}", exe.display()));
        }
        let bridge = if !version && k < 3 {
            Some(crate::agent::Bridge::new(ctx.clone(), linux.is_some(), false)?)
        } else {
            None
        };
        let gemini = bridge
            .as_ref()
            .and_then(|b| b.configure(k, linux.is_some(), &mut args));
        if let (Some(path), Some(_)) = (&gemini, &linux) {
            args.splice(
                5..5,
                [
                    PathBuf::from("/usr/bin/env"),
                    PathBuf::from(format!("GEMINI_CLI_SYSTEM_DEFAULTS_PATH={path}")),
                ],
            );
        }
        let pair = native_pty_system()
            .openpty(size(24, 80))
            .map_err(|e| e.to_string())?;
        let mut cmd = CommandBuilder::new(exe);
        cmd.args(args);
        if let Some(path) = gemini {
            if linux.is_none() {
                cmd.env("GEMINI_CLI_SYSTEM_DEFAULTS_PATH", path);
            }
        }
        cmd.cwd(if linux.is_some() {
            Path::new(crate::terminal::root())
        } else {
            folder
        });
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        if version {
            cmd.arg("--version");
        }
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = Arc::new(Mutex::new(
            pair.master.take_writer().map_err(|e| e.to_string())?,
        ));
        let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
        drop(pair.slave);
        let parser = Arc::new(Mutex::new(vt100::Parser::new(24, 80, 2500)));
        let activity = Arc::new(Mutex::new(Activity::default()));
        let pulse = activity.clone();
        let state = parser.clone();
        let output = writer.clone();
        thread::spawn(move || {
            let mut buf = [0; 16384];
            let mut tail = Vec::new();
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut parser = state.lock().unwrap();
                let mut start = 0;
                for (i, &b) in buf[..n].iter().enumerate() {
                    if b == 27 {
                        tail.clear();
                    }
                    if b == 27 || !tail.is_empty() {
                        tail.push(b);
                    }
                    let response = match tail.as_slice() {
                        b"\x1b[6n" => {
                            parser.process(&buf[start..=i]);
                            start = i + 1;
                            let (r, c) = parser.screen().cursor_position();
                            Some(format!("\x1b[{};{}R", r + 1, c + 1))
                        }
                        b"\x1b[c" | b"\x1b[0c" => Some("\x1b[?1;2c".to_owned()),
                        b"\x1b[>c" => Some("\x1b[>0;10;1c".to_owned()),
                        b"\x1b]11;?\x07" | b"\x1b]11;?" => {
                            Some("\x1b]11;rgb:2020/2222/2020\x07".to_owned())
                        }
                        _ => None,
                    };
                    if let Some(s) = response {
                        let _ = output.lock().unwrap().write_all(s.as_bytes());
                        tail.clear();
                    }
                    if tail.len() > 24 {
                        tail.clear()
                    }
                }
                parser.process(&buf[start..n]);
                drop(parser);
                let mut a = pulse.lock().unwrap();
                a.last = Some(Instant::now());
                a.generation += 1;
                drop(a);
                ctx.request_repaint();
            }
            ctx.request_repaint();
        });
        Ok(Self {
            bridge,
            session,
            kind: k.min(3),
            linux: linux.is_some(),
            proc: Some(Proc {
                master: pair.master,
                child,
            }),
            writer,
            parser,
            size: (24, 80),
            ended: false,
            code: None,
            activity,
            spawned: Instant::now(),
            input: Cell::new(None),
            settled: false,
            watch: Watch::default(),
            serial: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT.fetch_add(1, Ordering::Relaxed)
            },
            selection: Cell::new(None),
            toast: RefCell::new(None),
            skip_text: RefCell::new(None),
            scrolled: None,
            wheel: 0.,
            stopping: None,
        })
    }
    #[cfg(test)]
    pub fn contains(&self, text: &str) -> bool {
        self.parser
            .lock()
            .unwrap()
            .screen()
            .contents()
            .contains(text)
    }
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let Some(p) = &self.proc else { return };
        if self.size != (rows, cols) && p.master.resize(size(rows, cols)).is_ok() {
            self.size = (rows, cols);
            self.parser.lock().unwrap().set_size(rows, cols);
        }
    }
    pub fn send(&self, bytes: &[u8]) -> Result<(), String> {
        if self.ended {
            return Err("Session closed".into());
        }
        self.input.set(Some(Instant::now()));
        self.parser.lock().unwrap().set_scrollback(0);
        self.writer
            .lock()
            .unwrap()
            .write_all(bytes)
            .map_err(|e| e.to_string())
    }
    /// Pastes text the way terminals do: line breaks become CR, and apps that enabled
    /// bracketed paste get the text wrapped in paste markers with escapes removed.
    pub fn paste(&self, s: &str) -> Result<(), String> {
        let bracket = self.parser.lock().unwrap().screen().bracketed_paste();
        let text = s.replace("\r\n", "\r").replace('\n', "\r");
        if bracket {
            self.send(format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).as_bytes())
        } else {
            self.send(text.as_bytes())
        }
    }
    /// Routes this frame's keyboard events to the session.
    pub fn keyboard(&self, ctx: &Context) -> Result<(), String> {
        // Typing into a message draft on an approval card stays in the card.
        if ctx.memory(|m| m.has_focus(crate::relay::edit_id())) {
            return Ok(());
        }
        let app = self.parser.lock().unwrap().screen().application_cursor();
        let shift = ctx.input(|i| i.modifiers.shift);
        for e in ctx.input(|i| i.events.clone()) {
            match e {
                Event::Text(t) => {
                    if self.skip_text.borrow_mut().take().is_some_and(|s| s == t) {
                        continue;
                    }
                    self.selection.set(None);
                    self.send(t.as_bytes())?
                }
                Event::Paste(s) => {
                    self.selection.set(None);
                    self.paste(&s)?
                }
                Event::Copy => {
                    if let Some(text) = self.selected_text() {
                        self.copy(ctx, text);
                    } else if !shift {
                        self.send(&[3])?
                    }
                }
                Event::Cut => self.send(if shift { &b"\x1b[3~"[..] } else { &[24u8][..] })?,
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if let Some(bytes) = key_bytes(key, modifiers, app, self.kind < 3, self.kind == 3 && !self.linux) {
                        if modifiers.alt && !modifiers.ctrl && bytes.len() == 2 {
                            *self.skip_text.borrow_mut() =
                                Some(char::from(bytes[1]).to_string());
                        }
                        self.selection.set(None);
                        self.send(&bytes)?
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn copy(&self, ctx: &Context, text: String) {
        let lines = text.lines().count().max(1);
        ctx.copy_text(text);
        self.selection.set(None);
        *self.toast.borrow_mut() = Some((
            format!("Copied {lines} line{}", if lines == 1 { "" } else { "s" }),
            Instant::now(),
        ));
    }
    /// Polls the process and records its exit code.
    fn poll_exit(&mut self) {
        if self.ended {
            return;
        }
        if let Some(p) = &mut self.proc {
            if let Ok(Some(s)) = p.child.try_wait() {
                self.ended = true;
                self.code = Some(s.exit_code());
            }
        }
    }
    /// Current state for the status chip.
    pub fn status(&mut self) -> Status {
        self.poll_exit();
        if self.ended {
            return Status::Exited(self.code);
        }
        let (last, generation) = {
            let a = self.activity.lock().unwrap();
            (a.last, a.generation)
        };
        if let Some(at) = last.filter(|_| self.watch.generation != generation) {
            let mut p = self.parser.lock().unwrap();
            let offset = p.screen().scrollback();
            p.set_scrollback(0);
            let cols = p.screen().size().1;
            let rows: Vec<String> = p.screen().rows(0, cols).collect();
            p.set_scrollback(offset);
            drop(p);
            self.watch.observe(&rows, at);
            self.watch.generation = generation;
        }
        let now = Instant::now();
        let status = self.watch.status(now, self.input.get());
        if !self.settled {
            let still = self.watch.raw_at.is_some_and(|t| now.saturating_duration_since(t) >= SETTLE);
            if still || status == Status::NeedsInput || self.spawned.elapsed() > Duration::from_secs(25) {
                self.settled = true;
            } else {
                return Status::Starting;
            }
        }
        status
    }
    /// Time until the status may change without new output, for a scheduled repaint.
    pub fn status_due(&self) -> Option<Duration> {
        self.watch.due(Instant::now(), self.settled)
    }
    /// Asks the program to exit: Ctrl+C twice for agents, Ctrl+C then `exit` for shells.
    pub fn stop(&mut self) {
        if self.ended || self.stopping.is_some() {
            return;
        }
        self.stopping = Some(Instant::now());
        let w = self.writer.clone();
        let shell = self.kind == 3;
        thread::spawn(move || stop_keys(&w, shell));
    }
    pub fn stopping(&self) -> bool {
        self.stopping.is_some() && !self.ended
    }
    /// Ends the process immediately.
    pub fn kill(&mut self) {
        if let Some(p) = &mut self.proc {
            let _ = p.child.kill();
        }
        self.poll_exit();
    }
    /// Plain text currently selected, if any.
    pub fn selected_text(&self) -> Option<String> {
        let sel = self.selection.get()?;
        let mut p = self.parser.lock().unwrap();
        let text = selection_text(&mut p, &sel);
        (!text.is_empty()).then_some(text)
    }
    /// Selects `count` whole rows starting at the first live row containing `needle`.
    pub fn select_rows(&self, needle: &str, count: u16) -> bool {
        let p = self.parser.lock().unwrap();
        let (_, cols) = p.screen().size();
        let Some(row) = p.screen().rows(0, cols).position(|l| l.contains(needle)) else {
            return false;
        };
        let row = row as i32 - p.screen().scrollback() as i32;
        self.selection.set(Some(Selection {
            anchor: (row, 0),
            head: (row + count.max(1) as i32 - 1, cols - 1),
            dragging: false,
        }));
        true
    }
    /// Shows history `lines` above the live screen, as the mouse wheel does.
    pub fn scroll_back(&mut self, lines: usize) {
        self.parser.lock().unwrap().set_scrollback(lines);
        self.scrolled = Some(Instant::now());
    }
    pub fn visible_text(&self) -> String {
        self.parser.lock().unwrap().screen().contents()
    }
    /// The live screen as plain text (never the scrolled-back view), trailing blank rows and
    /// line ends trimmed. What a linked agent reads.
    pub fn screen_text(&self) -> String {
        let mut p = self.parser.lock().unwrap();
        let offset = p.screen().scrollback();
        p.set_scrollback(0);
        let (_, cols) = p.screen().size();
        let mut rows: Vec<String> = p.screen().rows(0, cols).map(|l| l.trim_end().to_string()).collect();
        p.set_scrollback(offset);
        while rows.last().is_some_and(|l| l.is_empty()) {
            rows.pop();
        }
        while rows.first().is_some_and(|l| l.is_empty()) {
            rows.remove(0);
        }
        rows.join("\n")
    }
    /// Time since the program last printed, or None before its first output.
    pub fn quiet(&self) -> Option<Duration> {
        self.activity.lock().unwrap().last.map(|l| l.elapsed())
    }
    /// The program asked for bracketed paste, so pasted line breaks stay in one message.
    pub fn bracketed(&self) -> bool {
        self.parser.lock().unwrap().screen().bracketed_paste()
    }
    /// Paints the screen without interaction, scaled to fit `r`. Used while linking.
    pub fn paint(&mut self, p: &Painter, r: Rect, z: f32, focus: bool, _scroll: f32) {
        self.poll_exit();
        let (rows, cols) = self.size;
        let px = ((r.width() / cols.max(1) as f32) / 0.55)
            .min(r.height() / rows.max(1) as f32 / 1.23)
            .min(13. * z.max(0.1));
        let m = Metrics::new(p.ctx(), r.min, px, 1.23 * px, rows, cols);
        let parser = self.parser.clone();
        let data = parser.lock().unwrap();
        draw(p, &m, data.screen(), None, if focus { Cursor::Hollow } else { Cursor::None });
    }
    /// Interactive view: resizes the session to the pane, handles wheel, selection, copy and
    /// paste, and draws cells, cursor and scrollbar into `r`.
    pub fn view(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        r: Rect,
        z: f32,
        scale: f32,
        focus: bool,
        wheel: bool,
        id: u64,
    ) -> bool {
        self.poll_exit();
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let base = 13. * scale;
        let unit = ctx.fonts(|f| f.glyph_width(&FontId::monospace(base), 'M')).max(1.);
        self.resize(
            (r.height() / z / (16. * scale)).floor().max(4.) as u16,
            (r.width() / z / unit).floor().max(10.) as u16,
        );
        let (rows, cols) = self.size;
        // Whole-pixel font sizes stay crisp; step down when rounding up would overflow the pane.
        let mut px = ((base * z * ppp).round() / ppp).max(1.);
        let advance = ctx.fonts(|f| f.glyph_width(&FontId::monospace(px), 'M'));
        if advance * cols as f32 > r.width() + 0.5 {
            px = (px * r.width() / (advance * cols as f32)).max(1.);
        }
        let row_h = ((16. * scale * z * ppp).round() / ppp).max(1.);
        let origin = eframe::egui::emath::GuiRounding::round_to_pixels(r.min, ppp);
        let m = Metrics::new(&ctx, origin, px, row_h, rows, cols);
        let resp = ui
            .interact(r.intersect(p.clip_rect()), Id::new(("term-view", id)), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Text);
        let parser = self.parser.clone();
        let mut data = parser.lock().unwrap();
        let screen = data.screen();
        let (offset, alt, mouse, sgr, app) = (
            screen.scrollback(),
            screen.alternate_screen(),
            screen.mouse_protocol_mode() != vt100::MouseProtocolMode::None,
            screen.mouse_protocol_encoding() == vt100::MouseProtocolEncoding::Sgr,
            screen.application_cursor(),
        );
        let shift = ctx.input(|i| i.modifiers.shift);
        let forward = mouse && !shift && !self.ended;
        let pointer = ctx.pointer_latest_pos().unwrap_or(r.center());
        let cell_at = |pos: Pos2| -> (u16, u16) {
            let row = ((pos.y - m.origin.y) / m.h).floor().clamp(0., rows as f32 - 1.) as u16;
            let col = ((pos.x - m.origin.x) / m.w).floor().clamp(0., cols as f32 - 1.) as u16;
            (row, col)
        };
        let mut events: Vec<u8> = vec![];
        // Wheel: scrollback on the normal screen, mouse reports or arrows for full-screen apps.
        if wheel && resp.hovered() {
            self.wheel += ctx.input(|i| i.smooth_scroll_delta.y);
            let lines = (self.wheel / (m.h * 1.2)).trunc() as i32;
            if lines != 0 {
                self.wheel -= lines as f32 * m.h * 1.2;
                let (row, col) = cell_at(pointer);
                if forward {
                    for _ in 0..lines.unsigned_abs().min(12) {
                        events.extend(mouse_report(if lines > 0 { 64 } else { 65 }, row, col, true, sgr));
                    }
                } else if alt {
                    let key = match (lines > 0, app) {
                        (true, true) => "\x1bOA",
                        (true, false) => "\x1b[A",
                        (false, true) => "\x1bOB",
                        (false, false) => "\x1b[B",
                    };
                    events.extend(key.repeat(lines.unsigned_abs().min(12) as usize).bytes());
                } else {
                    let next = (offset as i64 + lines as i64).max(0) as usize;
                    data.set_scrollback(next);
                    self.scrolled = Some(Instant::now());
                }
            }
        } else {
            self.wheel = 0.;
        }
        let offset = data.screen().scrollback();
        let to_abs = |(row, col): (u16, u16)| (row as i32 - offset as i32, col);
        let mut clicked = resp.clicked();
        if forward {
            if resp.is_pointer_button_down_on() && ctx.input(|i| i.pointer.primary_pressed()) {
                let (row, col) = cell_at(pointer);
                events.extend(mouse_report(0, row, col, true, sgr));
            }
            if ctx.input(|i| i.pointer.primary_released()) && resp.hovered() {
                let (row, col) = cell_at(pointer);
                events.extend(mouse_report(if sgr { 0 } else { 3 }, row, col, false, sgr));
            }
        } else {
            if resp.drag_started_by(PointerButton::Primary) {
                clicked = true;
                let start = ctx.input(|i| i.pointer.press_origin()).unwrap_or(pointer);
                let c = to_abs(cell_at(start));
                self.selection.set(Some(Selection {
                    anchor: c,
                    head: c,
                    dragging: true,
                }));
            }
            if let Some(mut sel) = self.selection.get().filter(|s| s.dragging) {
                if resp.dragged_by(PointerButton::Primary) {
                    // Dragging past the top or bottom edge scrolls the history.
                    if pointer.y < m.origin.y && !alt {
                        data.set_scrollback(offset + 1);
                    } else if pointer.y > m.origin.y + rows as f32 * m.h && offset > 0 {
                        data.set_scrollback(offset - 1);
                    }
                    let now = data.screen().scrollback();
                    let (row, col) = cell_at(pointer);
                    sel.head = (row as i32 - now as i32, col);
                    self.selection.set(Some(sel));
                    ctx.request_repaint();
                }
                if resp.drag_stopped() {
                    sel.dragging = false;
                    self.selection
                        .set((sel.anchor != sel.head).then_some(sel));
                    clicked |= sel.anchor == sel.head;
                }
            }
            if resp.clicked() {
                self.selection.set(None);
            }
            if resp.double_clicked() || resp.triple_clicked() {
                let (row, col) = cell_at(pointer);
                let (a, b) = if resp.triple_clicked() {
                    (0, cols - 1)
                } else {
                    word_bounds(data.screen(), row, col)
                };
                let r0 = row as i32 - offset as i32;
                self.selection.set(Some(Selection {
                    anchor: (r0, a),
                    head: (r0, b),
                    dragging: false,
                }));
            }
        }
        if resp.secondary_clicked() {
            clicked = true;
            if let Some(sel) = self.selection.get() {
                let text = selection_text(&mut data, &sel);
                drop(data);
                if !text.is_empty() {
                    self.copy(&ctx, text);
                }
                data = parser.lock().unwrap();
            } else if !self.ended {
                if let Some(text) = arboard::Clipboard::new()
                    .ok()
                    .and_then(|mut c| c.get_text().ok())
                    .filter(|t| !t.is_empty())
                {
                    drop(data);
                    let _ = self.paste(&text);
                    *self.toast.borrow_mut() = Some(("Pasted".into(), Instant::now()));
                    data = parser.lock().unwrap();
                }
            }
        }
        let screen = data.screen();
        let offset = screen.scrollback();
        let cursor = if self.ended || screen.hide_cursor() || offset != 0 {
            Cursor::None
        } else if focus {
            let still = self
                .input
                .get()
                .into_iter()
                .chain(self.activity.lock().unwrap().last)
                .max()
                .map(|t| t.elapsed())
                .unwrap_or_default();
            // Blink for a while after activity, then hold steady so the board can idle.
            if crate::motion::reduced_motion(&ctx) || still > Duration::from_secs(12) {
                Cursor::Block
            } else {
                let phase = still.as_millis() % 1060;
                ctx.request_repaint_after(Duration::from_millis(
                    (if phase < 530 { 530 - phase } else { 1060 - phase }) as u64 + 5,
                ));
                if phase < 530 {
                    Cursor::Block
                } else {
                    Cursor::None
                }
            }
        } else {
            Cursor::Hollow
        };
        let sel = self.selection.get().map(|s| (s, offset as i32));
        draw(p, &m, screen, sel, cursor);
        // History: an auto-hiding scrollbar and a jump-to-live pill while scrolled back.
        if !alt {
            let total = {
                data.set_scrollback(usize::MAX);
                let t = data.screen().scrollback();
                data.set_scrollback(offset);
                t
            };
            if total > 0 {
                let track = Rect::from_min_max(
                    pos2(r.right() + 3. * z, r.top()),
                    pos2(r.right() + 8. * z, r.bottom()),
                );
                let bar = ui.interact(track.expand2(vec2(3. * z, 0.)), Id::new(("term-bar", id)), Sense::click_and_drag());
                let recent = self.scrolled.is_some_and(|t| t.elapsed() < Duration::from_millis(1100));
                if let Some(t) = self.scrolled.filter(|_| recent) {
                    ctx.request_repaint_after(Duration::from_millis(1100).saturating_sub(t.elapsed()));
                }
                let show = bar.hovered() || bar.dragged() || recent || offset > 0;
                let a = crate::motion::fade(&ctx, bar.id.with("fade"), show, 0.16);
                let span = rows as f32 / (rows as f32 + total as f32);
                let thumb_h = (track.height() * span).max(18. * z).min(track.height());
                let travel = track.height() - thumb_h;
                if bar.dragged() || bar.clicked() {
                    let y = (pointer.y - track.top() - thumb_h / 2.).clamp(0., travel.max(1.));
                    let next = ((1. - y / travel.max(1.)) * total as f32).round() as usize;
                    data.set_scrollback(next);
                    self.scrolled = Some(Instant::now());
                }
                let offset = data.screen().scrollback();
                if a > 0. {
                    let y = track.top() + travel * (1. - offset as f32 / total as f32);
                    let thumb = Rect::from_min_size(pos2(track.left(), y), vec2(track.width(), thumb_h));
                    let strong = if bar.hovered() || bar.dragged() { 120. } else { 70. };
                    p.rect_filled(thumb, 3. * z, Color32::from_white_alpha((strong * a) as u8));
                }
                if offset > 0 {
                    let label = format!("{offset} lines up · back to live");
                    let font = FontId::proportional(12. * z.clamp(0.7, 1.2));
                    let g = p.layout_no_wrap(label, font, FG);
                    let size = g.size() + vec2(20. * z, 8. * z);
                    let pill = Rect::from_min_size(pos2(r.center().x - size.x / 2., r.bottom() - size.y - 6. * z), size);
                    let jump = ui
                        .interact(pill, Id::new(("term-live", id)), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let hover = crate::motion::fade(&ctx, jump.id.with("h"), jump.hovered(), 0.11);
                    p.rect_filled(pill, pill.height() / 2., fade(mix(t().terminal, FG, 0.16 + hover * 0.06), 0.96));
                    p.rect_stroke(pill, pill.height() / 2., (1., Color32::from_white_alpha((40. + 50. * hover) as u8)), StrokeKind::Inside);
                    p.galley(pill.min + vec2(10. * z, 4. * z), g, FG);
                    if jump.clicked() {
                        data.set_scrollback(0);
                        clicked = true;
                    }
                }
            }
        }
        drop(data);
        if !events.is_empty() {
            let _ = self.writer.lock().unwrap().write_all(&events);
        }
        // Copy and paste confirmations fade out inside the pane.
        let toast = self.toast.borrow().clone();
        if let Some((msg, at)) = toast {
            let age = at.elapsed().as_secs_f32();
            if age > 1.4 {
                *self.toast.borrow_mut() = None;
            } else {
                let a = if age < 1.1 { 1. } else { (1.4 - age) / 0.3 };
                let font = FontId::proportional(12. * z.clamp(0.7, 1.2));
                // The theme accent and its ink keep the pill legible on Paper and Night paper.
                let th = crate::theme::t();
                let g = p.layout_no_wrap(msg, font, th.accent_ink.gamma_multiply(a));
                let pill = Rect::from_center_size(
                    pos2(r.center().x, r.top() + 16. * z),
                    g.size() + vec2(22. * z, 9. * z),
                );
                p.rect_filled(pill, pill.height() / 2., th.accent.gamma_multiply(a));
                p.galley(pill.center() - g.size() / 2., g, th.accent_ink);
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
        clicked
    }
}
fn stop_keys(w: &Output, shell: bool) {
    let _ = w.lock().map(|mut w| w.write_all(b"\x03"));
    thread::sleep(Duration::from_millis(250));
    let _ = w
        .lock()
        .map(|mut w| w.write_all(if shell { &b"exit\r"[..] } else { &b"\x03"[..] }));
}
impl Drop for Terminal {
    /// Closing a pane stops the program gracefully: interrupt, wait briefly, then kill.
    fn drop(&mut self) {
        let Some(mut proc) = self.proc.take() else {
            return;
        };
        if self.ended || proc.child.try_wait().ok().flatten().is_some() {
            return;
        }
        let writer = self.writer.clone();
        let shell = self.kind == 3;
        let asked = self.stopping;
        thread::spawn(move || {
            if asked.is_none() {
                stop_keys(&writer, shell);
            }
            let deadline = Instant::now() + Duration::from_millis(1800);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = proc.child.try_wait() {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = proc.child.kill();
        });
    }
}
pub const DARK: Color32 = Color32::from_rgb(32, 34, 32);
/// Default foreground on the dark terminal surface.
pub const FG: Color32 = Color32::from_rgb(232, 233, 224);
const CURSOR: Color32 = Color32::from_rgb(154, 214, 149);
const SELECT: Color32 = Color32::from_rgba_premultiplied(52, 92, 70, 150);
/// Maps a vt100 color to the Paper terminal palette. Bold text on the first eight palette
/// entries uses the bright variant, like xterm.
pub fn color(c: vt100::Color, default: Color32, bold: bool) -> Color32 {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(a) => {
            let a = if bold && a < 8 { a + 8 } else { a };
            if a < 16 {
                let [r, g, b] = [
                    [44, 45, 42],
                    [246, 119, 103],
                    [154, 214, 149],
                    [241, 209, 121],
                    [134, 182, 247],
                    [215, 158, 241],
                    [130, 219, 221],
                    [219, 220, 210],
                    [152, 156, 145],
                    [255, 150, 132],
                    [174, 239, 160],
                    [248, 229, 144],
                    [170, 195, 252],
                    [230, 183, 255],
                    [163, 238, 233],
                    [252, 250, 242],
                ][a as usize];
                Color32::from_rgb(r, g, b)
            } else if a >= 232 {
                Color32::from_gray(8 + 10 * (a - 232))
            } else {
                let n = a - 16;
                let t = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
                Color32::from_rgb(t(n / 36), t(n / 6 % 6), t(n % 6))
            }
        }
    }
}
/// Bytes a key press sends, following xterm conventions.
pub fn key_bytes(key: Key, m: Modifiers, app: bool, agent: bool, conpty_shell: bool) -> Option<Vec<u8>> {
    if m.ctrl && m.alt {
        // AltGr arrives as Ctrl+Alt and produces text through Event::Text.
        return None;
    }
    let name = key.name();
    if m.ctrl && !matches!(key, Key::C | Key::V | Key::X) {
        let c = match key {
            Key::Space => Some(0),
            Key::OpenBracket => Some(27),
            Key::Backslash => Some(28),
            Key::CloseBracket => Some(29),
            Key::Slash => Some(31),
            Key::Backspace => Some(if conpty_shell { 8 } else { 23 }),
            _ if name.len() == 1 && name.as_bytes()[0].is_ascii_alphabetic() => {
                Some(name.as_bytes()[0].to_ascii_uppercase() - 64)
            }
            _ => None,
        };
        if let Some(c) = c {
            return Some(vec![c]);
        }
    }
    if m.alt && !m.ctrl && name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        let c = name.as_bytes()[0];
        let c = if m.shift { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() };
        return Some(vec![27, c]);
    }
    let modifier = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
    let cursor = |c: char| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{c}").into_bytes()
        } else if app {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[{n};{modifier}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    Some(match key {
        Key::Enter if m.shift && agent => b"\x1b\r".to_vec(),
        Key::Enter => b"\r".to_vec(),
        Key::Escape => b"\x1b".to_vec(),
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => b"\t".to_vec(),
        Key::Backspace if m.alt => b"\x1b\x7f".to_vec(),
        Key::Backspace => b"\x7f".to_vec(),
        Key::ArrowUp => cursor('A'),
        Key::ArrowDown => cursor('B'),
        Key::ArrowRight => cursor('C'),
        Key::ArrowLeft => cursor('D'),
        Key::Home => cursor('H'),
        Key::End => cursor('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => b"\x1bOP".to_vec(),
        Key::F2 => b"\x1bOQ".to_vec(),
        Key::F3 => b"\x1bOR".to_vec(),
        Key::F4 => b"\x1bOS".to_vec(),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        _ => return None,
    })
}
/// An xterm mouse report for a button at a cell.
fn mouse_report(button: u8, row: u16, col: u16, press: bool, sgr: bool) -> Vec<u8> {
    if sgr {
        format!("\x1b[<{button};{};{}{}", col + 1, row + 1, if press { 'M' } else { 'm' }).into_bytes()
    } else {
        let enc = |v: u16| (32 + (v + 1).min(222)) as u8;
        vec![27, b'[', b'M', 32 + button, enc(col), enc(row)]
    }
}
/// True when the bottom of the screen asks the user something: an approval, trust or yes/no
/// question from Claude Code, Codex or Gemini CLI, or a numbered choice list with a pointer.
/// Working indicators ("esc to interrupt", Gemini's "esc to cancel") are not questions.
pub fn asks_for_input(text: &str) -> bool {
    let t = text.to_lowercase();
    let cue = [
        "do you want",
        "do you trust",
        "would you like",
        "trust this folder",
        "trust the files",
        "allow once",
        "allow always",
        "allow execution",
        "allow command",
        "yes, allow",
        "yes, proceed",
        "don't ask again",
        "apply this change",
        "(y/n)",
        "[y/n]",
        "y/n]",
        "(yes/no)",
        "press enter to continue",
        "enter to confirm",
        "enter to select",
        "waiting for user confirmation",
        "waiting for your approval",
        "1. yes",
    ]
    .iter()
    .any(|p| t.contains(p));
    cue || choice_list(&t)
}
/// A numbered list with a pointer on one option and a second option below or above it, such
/// as `❯ 1. Dark mode` and `2. Light mode`, inside a box or not. A prompt line such as
/// `> 1. fix the build` being typed has no second option.
fn choice_list(t: &str) -> bool {
    let lines: Vec<&str> = t
        .lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || "│┃|".contains(c)))
        .collect();
    let option = |l: &str| {
        let digits = l.chars().take_while(char::is_ascii_digit).count();
        digits > 0 && l[digits..].starts_with(". ")
    };
    let pointed = lines.iter().position(|l| {
        let mut it = l.chars();
        matches!(it.next(), Some('❯' | '›' | '>' | '●' | '▶' | '▸' | '→')) && option(it.as_str().trim_start())
    });
    pointed.is_some_and(|i| lines.iter().enumerate().any(|(j, l)| j != i && option(l)))
}
/// Word boundaries around a cell for double-click selection.
fn word_bounds(s: &vt100::Screen, row: u16, col: u16) -> (u16, u16) {
    let cols = s.size().1;
    let word = |c: u16| {
        s.cell(row, c).is_some_and(|cell| {
            let t = cell.contents();
            t.chars().next().is_some_and(|ch| {
                ch.is_alphanumeric() || "_-./\\:~@#%+=?&".contains(ch)
            })
        })
    };
    if !word(col) {
        return (col, col);
    }
    let mut a = col;
    while a > 0 && word(a - 1) {
        a -= 1;
    }
    let mut b = col;
    while b + 1 < cols && word(b + 1) {
        b += 1;
    }
    (a, b)
}
/// Text between two visible cells, inclusive, with trailing blanks trimmed and soft-wrapped
/// rows joined.
pub fn text_between(s: &vt100::Screen, a: (u16, u16), b: (u16, u16)) -> String {
    let (rows, cols) = s.size();
    let mut out = String::new();
    for row in a.0..=b.0.min(rows.saturating_sub(1)) {
        let start = if row == a.0 { a.1 } else { 0 };
        let end = if row == b.0 { b.1.min(cols - 1) } else { cols - 1 };
        let mut line = String::new();
        for col in start..=end {
            if let Some(c) = s.cell(row, col) {
                if c.is_wide_continuation() {
                    continue;
                }
                if c.has_contents() {
                    line.push_str(&c.contents());
                } else {
                    line.push(' ');
                }
            }
        }
        let wrapped = s.row_wrapped(row) && end == cols - 1;
        if wrapped {
            out.push_str(&line);
        } else {
            out.push_str(line.trim_end());
            if row != b.0 {
                out.push('\n');
            }
        }
    }
    out
}
/// Text of a selection, scrolling the history temporarily when it starts above the view.
pub fn selection_text(p: &mut vt100::Parser, sel: &Selection) -> String {
    let (a, b) = sel.ordered();
    let offset = p.screen().scrollback();
    let rows = p.screen().size().0 as i32;
    // Bring the first selected row into view when it lies in the history.
    let need = (-a.0).max(0) as usize;
    p.set_scrollback(if a.0 + offset as i32 >= 0 { offset } else { need });
    let now = p.screen().scrollback() as i32;
    let top = (a.0 + now).clamp(0, rows - 1) as u16;
    let bottom = (b.0 + now).clamp(0, rows - 1) as u16;
    let text = text_between(p.screen(), (top, a.1), (bottom, b.1));
    p.set_scrollback(offset);
    text
}
#[derive(Clone, Copy, PartialEq)]
enum Cursor {
    None,
    Block,
    Hollow,
}
/// Cell grid placement and fonts for one frame.
struct Metrics {
    origin: Pos2,
    w: f32,
    h: f32,
    baseline: f32,
    regular: FontId,
    bold: FontId,
    rows: u16,
    cols: u16,
}
impl Metrics {
    fn new(ctx: &Context, origin: Pos2, px: f32, h: f32, rows: u16, cols: u16) -> Self {
        let regular = FontId::monospace(px);
        let bold = FontId::new(px, bold_family(ctx).unwrap_or(FontFamily::Monospace));
        let (w, row) = ctx.fonts(|f| (f.glyph_width(&regular, 'M'), f.row_height(&regular)));
        Self {
            origin,
            w,
            h,
            baseline: ((h - row) / 2.).max(0.),
            regular,
            bold,
            rows,
            cols,
        }
    }
}
/// Monospace bold family, installed on first use from the system Consolas Bold.
fn bold_family(ctx: &Context) -> Option<FontFamily> {
    static STATE: AtomicU8 = AtomicU8::new(0);
    let family = FontFamily::Name("folio-code-bold".into());
    match STATE.load(Ordering::Acquire) {
        2 => return Some(family),
        3 => return None,
        _ => {}
    }
    if ctx.fonts(|f| f.families().contains(&family)) {
        STATE.store(2, Ordering::Release);
        return Some(family);
    }
    if STATE.swap(1, Ordering::AcqRel) == 0 {
        let Ok(bytes) = std::fs::read("C:/Windows/Fonts/consolab.ttf") else {
            STATE.store(3, Ordering::Release);
            return None;
        };
        let mut defs = ctx.fonts(|f| f.lock().fonts.definitions().clone());
        defs.font_data
            .insert("folio-code-bold".into(), FontData::from_owned(bytes).into());
        let mut list = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
        list.insert(0, "folio-code-bold".into());
        defs.families.insert(family, list);
        ctx.set_fonts(defs);
    }
    None
}
/// Box drawing and block characters share the Consolas cell width and can join text runs.
fn joins_run(s: &str) -> bool {
    let mut it = s.chars();
    match (it.next(), it.next()) {
        (Some(c), None) => c.is_ascii_graphic() || c == ' ' || ('\u{2500}'..='\u{259F}').contains(&c),
        _ => false,
    }
}
fn draw(p: &Painter, m: &Metrics, s: &vt100::Screen, sel: Option<(Selection, i32)>, cursor: Cursor) {
    let (rows, cols) = (m.rows.min(s.size().0), m.cols.min(s.size().1));
    let cursor_at = s.cursor_position();
    // Default cells show the pane body (t().terminal) underneath; it stays dark in both themes.
    let base = t().terminal;
    for row in 0..rows {
        let y = m.origin.y + row as f32 * m.h;
        let abs = sel.map(|(_, off)| row as i32 - off);
        // Backgrounds and selection, merged into runs.
        let mut run: Option<(u16, Color32)> = None;
        for col in 0..=cols {
            let bg = (col < cols)
                .then(|| s.cell(row, col))
                .flatten()
                .and_then(|c| {
                    let selected = sel.is_some_and(|(sl, _)| sl.contains(abs.unwrap(), col));
                    if selected {
                        return Some(SELECT);
                    }
                    let (fg, bg) = (color(c.fgcolor(), FG, c.bold()), color(c.bgcolor(), base, false));
                    let bg = if c.inverse() { fg } else { bg };
                    (bg != base).then_some(bg)
                });
            if run.map(|r| r.1) != bg || col == cols {
                if let Some((start, fill)) = run.take() {
                    p.rect_filled(
                        Rect::from_min_max(
                            pos2(m.origin.x + start as f32 * m.w, y),
                            pos2(m.origin.x + col as f32 * m.w, y + m.h),
                        ),
                        0,
                        fill,
                    );
                }
                run = bg.map(|b| (col, b));
            }
        }
        // Text: one galley per row for cells that share the grid width, the rest one by one.
        let mut job = LayoutJob::default();
        let mut under: Vec<(u16, f32, Color32)> = vec![];
        let mut job_col: Option<u16> = None;
        let mut gap = 0usize;
        let flush = |job: &mut LayoutJob, at: &mut Option<u16>| {
            if let Some(col) = at.take() {
                let g = p.layout_job(std::mem::take(job));
                p.galley(pos2(m.origin.x + col as f32 * m.w, y + m.baseline), g, FG);
            }
        };
        for col in 0..cols {
            let Some(c) = s.cell(row, col) else { continue };
            if c.is_wide_continuation() {
                continue;
            }
            if !c.has_contents() {
                gap += 1;
                continue;
            }
            let text = c.contents();
            let (mut fg, bg) = (color(c.fgcolor(), FG, c.bold()), color(c.bgcolor(), base, false));
            if c.inverse() {
                fg = bg;
            }
            let format = text::TextFormat {
                font_id: if c.bold() { m.bold.clone() } else { m.regular.clone() },
                color: fg,
                italics: c.italic(),
                ..Default::default()
            };
            if c.underline() {
                let span = if c.is_wide() { 2. } else { 1. };
                under.push((col, span, fg));
            }
            if joins_run(&text) && !c.is_wide() {
                if job_col.is_none() {
                    job_col = Some(col);
                    gap = 0;
                }
                if gap > 0 {
                    job.append(&" ".repeat(gap), 0., text::TextFormat {
                        font_id: m.regular.clone(),
                        ..Default::default()
                    });
                    gap = 0;
                }
                job.append(&text, 0., format);
            } else {
                flush(&mut job, &mut job_col);
                gap = 0;
                let span = if c.is_wide() { 2. } else { 1. };
                let center = pos2(m.origin.x + (col as f32 + span / 2.) * m.w, y + m.h / 2.);
                p.text(center, Align2::CENTER_CENTER, &text, format.font_id.clone(), fg);
            }
        }
        flush(&mut job, &mut job_col);
        // Underlines sit just under the glyphs, inside the cell, at any zoom.
        let line = (m.h / 14.).max(1.);
        let uy = y + m.h - line * 0.5 - (m.h * 0.08).max(1.);
        for (col, span, fg) in under.drain(..) {
            let x = m.origin.x + col as f32 * m.w;
            p.line_segment([pos2(x, uy), pos2(x + span * m.w, uy)], (line, fg));
        }
        if cursor != Cursor::None && cursor_at.0 == row && cursor_at.1 < cols {
            let cell = Rect::from_min_size(
                pos2(m.origin.x + cursor_at.1 as f32 * m.w, y),
                vec2(m.w, m.h),
            );
            if cursor == Cursor::Block {
                p.rect_filled(cell, 1.5, CURSOR);
                if let Some(c) = s.cell(row, cursor_at.1).filter(|c| c.has_contents()) {
                    p.text(cell.center(), Align2::CENTER_CENTER, c.contents(), m.regular.clone(), base);
                }
            } else {
                p.rect_stroke(cell.shrink(0.5), 1.5, (1., CURSOR.gamma_multiply(0.75)), StrokeKind::Inside);
            }
        }
    }
}
/// What the board should do after a pane frame.
#[derive(Default)]
pub struct PaneEvents {
    pub clicked: bool,
    /// Start a session (fresh, or continuing when `resume` is set).
    pub restart: bool,
    /// The person chose to continue the last conversation.
    pub resume: bool,
}
/// Draws a terminal pane body: the live session when there is one, plus a restart overlay
/// once it exited or before it was started in this run. `resume` offers Continue last
/// conversation beside New session, for agents with a conversation to go back to.
#[allow(clippy::too_many_arguments)]
pub fn pane(
    ui: &mut Ui,
    p: &Painter,
    t: Option<&mut Terminal>,
    id: u64,
    body: Rect,
    z: f32,
    scale: f32,
    focus: bool,
    wheel: bool,
    resume: bool,
) -> PaneEvents {
    let mut ev = PaneEvents::default();
    let inner = body.shrink(11. * z);
    let exited = match t {
        Some(t) => {
            ev.clicked = t.view(ui, p, inner, z, scale, focus, wheel, id);
            if !t.ended {
                return ev;
            }
            Some(t.code)
        }
        None => {
            let r = ui
                .interact(body.intersect(p.clip_rect()), Id::new(("term-view", id)), Sense::click())
                .on_hover_cursor(CursorIcon::Default);
            ev.clicked = r.clicked();
            None
        }
    };
    (ev.restart, ev.resume) = overlay(ui, p, body, z, exited, id, resume);
    ev
}
/// Exit banner with a restart button, or the start prompt for a session not running yet.
/// With `resume`, both offer Continue last conversation first and New session beside it.
/// Returns (start a session, continue the last conversation).
fn overlay(ui: &mut Ui, p: &Painter, body: Rect, z: f32, exited: Option<Option<u32>>, id: u64, resume: bool) -> (bool, bool) {
    let s = z.clamp(0.55, 1.4);
    let (title, detail, label, icon) = match exited {
        Some(code) => {
            let detail = match code {
                Some(0) => "Exited normally".to_string(),
                Some(0xC000_013A) => "Stopped with Ctrl+C".to_string(),
                Some(c) => format!("Exited with code {c}"),
                None => "Process ended".to_string(),
            };
            ("Session ended", detail, "Restart session", "rotate-ccw")
        }
        None if resume => (
            "Not running",
            "Pick up the last conversation or start a new one".to_string(),
            "Start session",
            "play",
        ),
        None => (
            "Not running",
            "Sessions do not resume after Folio restarts".to_string(),
            "Start session",
            "play",
        ),
    };
    let band = if exited.is_some() {
        Rect::from_min_max(pos2(body.left() + 1., body.bottom() - 64. * s), body.max - vec2(1., 1.))
    } else {
        body.shrink(1.)
    };
    if exited.is_some() {
        p.rect_filled(
            band,
            CornerRadius { nw: 0, ne: 0, sw: 11, se: 11 },
            fade(mix(t().terminal, Color32::BLACK, 0.25), 0.94),
        );
        p.line_segment([band.left_top(), band.right_top()], (1., Color32::from_white_alpha(22)));
    }
    let bad = matches!(exited, Some(Some(c)) if c != 0 && c != 0xC000_013A);
    // The band is always dark: Night paper tokens read on it in both themes.
    let dot = if bad { NIGHT.danger } else { NIGHT.faint };
    // Two choices: Continue (primary) and New session. Labels shorten in narrow panes.
    let wide = band.width() >= 600. * s;
    let (go_label, go_w, new_label, new_w) = if wide {
        ("Continue last conversation", 236., "New session", 132.)
    } else {
        ("Continue", 118., "New session", 132.)
    };
    let (text_at, button, second) = if exited.is_some() {
        let primary = Rect::from_min_size(
            pos2(band.right() - 14. * s - if resume { go_w } else { 156. } * s, band.center().y - 17. * s),
            vec2(if resume { go_w } else { 156. } * s, 34. * s),
        );
        let second = Rect::from_min_size(pos2(primary.left() - 8. * s - new_w * s, primary.top()), vec2(new_w * s, 34. * s));
        (band.left_center() + vec2(18. * s, 0.), primary, second)
    } else if resume {
        let total = (go_w + 8. + new_w) * s;
        let y = band.center().y + 16. * s;
        let primary = Rect::from_min_size(pos2(band.center().x - total / 2., y - 18. * s), vec2(go_w * s, 36. * s));
        let second = Rect::from_min_size(pos2(primary.right() + 8. * s, y - 18. * s), vec2(new_w * s, 36. * s));
        (band.center() - vec2(0., 34. * s), primary, second)
    } else {
        (
            band.center() - vec2(0., 34. * s),
            Rect::from_center_size(band.center() + vec2(0., 16. * s), vec2(150. * s, 36. * s)),
            Rect::NOTHING,
        )
    };
    let room = if resume && exited.is_some() { second.left() - text_at.x - 26. * s } else { f32::INFINITY };
    let fit = |t: &str, size: f32| -> String {
        let chars = (room / (size * 0.52)) as usize;
        if room.is_finite() { crate::library::short(t, chars.max(4)) } else { t.to_string() }
    };
    if exited.is_some() {
        p.circle_filled(text_at + vec2(4. * s, -8. * s), 4. * s, dot);
        p.text(text_at + vec2(16. * s, -8. * s), Align2::LEFT_CENTER, fit(title, 14. * s), FontId::new(14. * s, FontFamily::Name("bold".into())), FG);
        p.text(text_at + vec2(16. * s, 11. * s), Align2::LEFT_CENTER, fit(&detail, 12. * s), FontId::proportional(12. * s), NIGHT.muted);
    } else {
        p.text(text_at - vec2(0., 10. * s), Align2::CENTER_CENTER, title, FontId::new(15. * s, FontFamily::Name("bold".into())), FG);
        p.text(text_at + vec2(0., 12. * s), Align2::CENTER_CENTER, detail, FontId::proportional(12. * s), NIGHT.muted);
    }
    if !resume {
        return (dark_button(ui, p, button, icon, label, Id::new(("term-restart", id)), s).clicked(), false);
    }
    let fresh = dark_ghost(ui, p, second, "plus", new_label, Id::new(("term-new", id)), s)
        .on_hover_text("Start a fresh conversation in this pane")
        .clicked();
    let cont = dark_button(ui, p, button, "history", go_label, Id::new(("term-continue", id)), s)
        .on_hover_text("Pick up this pane's last conversation where it left off")
        .clicked();
    (fresh || cont, cont)
}
/// A button for the dark terminal surface with hover, press and focus feedback.
pub fn dark_button(ui: &mut Ui, p: &Painter, r: Rect, icon: &str, label: &str, id: Id, s: f32) -> Response {
    dark_tone(ui, p, r, icon, label, id, s, true)
}
/// The quieter choice beside [`dark_button`]: an outline that fills on hover.
pub fn dark_ghost(ui: &mut Ui, p: &Painter, r: Rect, icon: &str, label: &str, id: Id, s: f32) -> Response {
    dark_tone(ui, p, r, icon, label, id, s, false)
}
#[allow(clippy::too_many_arguments)]
fn dark_tone(ui: &mut Ui, p: &Painter, r: Rect, icon: &str, label: &str, id: Id, s: f32, primary: bool) -> Response {
    let res = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    crate::ux::stop(ui, &res);
    let hover = crate::motion::fade(ui.ctx(), id.with("h"), res.hovered(), 0.11);
    let down = crate::motion::fade(ui.ctx(), id.with("d"), res.is_pointer_button_down_on(), 0.07);
    let r = r.shrink(down * 1.5);
    let th = crate::theme::t();
    let ink = if primary {
        // The theme accent: forest green with cream text on Paper, mint with dark text at night.
        p.rect_filled(r, 9. * s, crate::theme::mix(th.accent, th.accent_hover, hover));
        th.accent_ink
    } else {
        p.rect_filled(r, 9. * s, Color32::from_white_alpha((10. + hover * 16.) as u8));
        p.rect_stroke(r, 9. * s, (1., Color32::from_white_alpha((40. + hover * 30.) as u8)), StrokeKind::Inside);
        FG
    };
    if res.has_focus() {
        crate::theme::focus_ring(p, r, (9. * s) as u8, NIGHT.accent);
    }
    let w = ui.ctx().fonts(|f| f.layout_no_wrap(label.to_string(), FontId::new(14. * s, FontFamily::Name("bold".into())), FG).size().x);
    // Center icon and label together.
    let x = r.center().x - (w + 22. * s) / 2.;
    crate::theme::icon(p, pos2(x + 8. * s, r.center().y), icon, 15. * s, ink);
    p.text(pos2(x + 22. * s, r.center().y), Align2::LEFT_CENTER, label, FontId::new(14. * s, FontFamily::Name("bold".into())), ink);
    res
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pty() {
        for k in [3, 0, 1, 2] {
            // CI runners have no agent CLIs (FOLIO_CI is set there); the shell still runs.
            if k != 3 && std::env::var_os("FOLIO_CI").is_some() {
                println!("FOLIO_CI: {} skipped", NAMES[k]);
                continue;
            }
            let mut t = Terminal::spawn(k, Path::new(crate::terminal::root()), Context::default(), k != 3).unwrap();
            t.resize(28, 94);
            if k == 3 {
                t.send(b"Write-Output (41+1); exit\r").unwrap();
            }
            for _ in 0..240 {
                t.poll_exit();
                if t.ended {
                    break;
                }
                thread::sleep(std::time::Duration::from_millis(100))
            }
            thread::sleep(std::time::Duration::from_millis(160));
            let txt = t.parser.lock().unwrap().screen().contents();
            println!("{} {}", NAMES[k], txt.chars().take(185).collect::<String>());
            assert!(txt.contains(if k == 3 { "42" } else { "." }));
            assert_eq!(t.status(), Status::Exited(Some(0)));
        }
    }
    #[test]
    fn colors_map_to_palette() {
        let def = Color32::from_rgb(1, 2, 3);
        assert_eq!(color(vt100::Color::Default, def, false), def);
        assert_eq!(color(vt100::Color::Rgb(10, 20, 30), def, true), Color32::from_rgb(10, 20, 30));
        // Bold uses the bright half of the first eight colors only.
        assert_eq!(color(vt100::Color::Idx(1), def, true), color(vt100::Color::Idx(9), def, false));
        assert_eq!(color(vt100::Color::Idx(12), def, true), color(vt100::Color::Idx(12), def, false));
        // xterm 6x6x6 cube and grayscale ramp.
        assert_eq!(color(vt100::Color::Idx(16), def, false), Color32::from_rgb(0, 0, 0));
        assert_eq!(color(vt100::Color::Idx(21), def, false), Color32::from_rgb(0, 0, 255));
        assert_eq!(color(vt100::Color::Idx(196), def, false), Color32::from_rgb(255, 0, 0));
        assert_eq!(color(vt100::Color::Idx(208), def, false), Color32::from_rgb(255, 135, 0));
        assert_eq!(color(vt100::Color::Idx(231), def, false), Color32::from_rgb(255, 255, 255));
        assert_eq!(color(vt100::Color::Idx(232), def, false), Color32::from_gray(8));
        assert_eq!(color(vt100::Color::Idx(255), def, false), Color32::from_gray(238));
        // The parser hands truecolor and 256-color SGR through unchanged.
        let mut p = vt100::Parser::new(4, 20, 0);
        p.process(b"\x1b[38;2;250;100;5mA\x1b[0m\x1b[48;5;208;1;3;4;7mB");
        let a = p.screen().cell(0, 0).unwrap();
        assert_eq!(color(a.fgcolor(), FG, a.bold()), Color32::from_rgb(250, 100, 5));
        let b = p.screen().cell(0, 1).unwrap();
        assert!(b.bold() && b.italic() && b.underline() && b.inverse());
        assert_eq!(color(b.bgcolor(), DARK, false), Color32::from_rgb(255, 135, 0));
    }
    #[test]
    fn selection_to_text() {
        let mut p = vt100::Parser::new(5, 12, 50);
        p.process(b"alpha beta  \r\nsecond line\r\nwrapped-long-line!\r\nend");
        let s = p.screen();
        assert_eq!(text_between(s, (0, 6), (0, 9)), "beta");
        assert_eq!(text_between(s, (0, 0), (1, 5)), "alpha beta\nsecond");
        // A soft-wrapped row joins its continuation without a newline.
        assert!(s.row_wrapped(2));
        assert_eq!(text_between(s, (2, 0), (3, 5)), "wrapped-long-line!");
        assert_eq!(word_bounds(s, 1, 2), (0, 5));
        // Selections keep working after the first row scrolled into history.
        p.process(b"\r\nmore\r\nand more\r\nlast");
        let sel = Selection {
            anchor: (-2, 0),
            head: (-1, 4),
            dragging: false,
        };
        assert_eq!(selection_text(&mut p, &sel), "second line\nwrapp");
        assert_eq!(p.screen().scrollback(), 0);
        // Reversed drags read the same text.
        let back = Selection { anchor: sel.head, head: sel.anchor, dragging: false };
        assert_eq!(selection_text(&mut p, &back), "second line\nwrapp");
    }
    #[test]
    fn keys_follow_xterm() {
        let none = Modifiers::NONE;
        assert_eq!(key_bytes(Key::A, Modifiers::CTRL, false, true, false).unwrap(), vec![1]);
        assert_eq!(key_bytes(Key::ArrowUp, none, true, true, false).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes(Key::ArrowLeft, Modifiers::CTRL, false, true, false).unwrap(), b"\x1b[1;5D");
        assert_eq!(key_bytes(Key::Tab, Modifiers::SHIFT, false, true, false).unwrap(), b"\x1b[Z");
        assert_eq!(key_bytes(Key::Enter, Modifiers::SHIFT, false, true, false).unwrap(), b"\x1b\r");
        assert_eq!(key_bytes(Key::Enter, Modifiers::SHIFT, false, false, true).unwrap(), b"\r");
        assert_eq!(key_bytes(Key::F5, none, false, true, false).unwrap(), b"\x1b[15~");
        assert_eq!(key_bytes(Key::B, Modifiers::ALT, false, true, false).unwrap(), b"\x1bb");
        assert!(key_bytes(Key::Q, Modifiers::CTRL | Modifiers::ALT, false, true, false).is_none());
    }
    /// Screens as each CLI draws them in an 18 by 61 pane (a crew pane at 100%). The trust
    /// prompts of Claude Code and Gemini and the idle screen of Codex are copied from real
    /// startup screens; the others follow each CLI's approval, choice and working layouts.
    const CLAUDE_TRUST: &str = "─────────────────────────────────────────────────────────────
 Accessing workspace:
 C:\\Projects\\checkout\\build\\terminal-qa
 Quick safety check: Is this a project you created or one
 you trust? (Like your own code, a well-known open source
 project, or work from your team). If not, take a moment to
 review what's in this folder first.
 Claude Code'll be able to read, edit, and execute files
 here.
 Security guide
 Trust the whole repository:
 C:/Projects/checkout
 ❯ No, exit
   Yes, I trust this folder and its repository
 enter to confirm · esc to cancel";
    const CLAUDE_BASH: &str = "╭───────────────────────────────────────────────────────────╮
│ Bash command                                              │
│                                                           │
│   cargo test --release                                    │
│   Run the test suite                                      │
│                                                           │
│ Do you want to proceed?                                   │
│ ❯ 1. Yes                                                  │
│   2. Yes, and don't ask again for cargo test commands     │
│   3. No, and tell Claude what to do differently (esc)     │
╰───────────────────────────────────────────────────────────╯";
    const CLAUDE_EDIT: &str = " Edit file src/onboarding.rs
╭───────────────────────────────────────────────────────────╮
│  12 -    let screens = 1;                                 │
│  12 +    let screens = 3;                                 │
╰───────────────────────────────────────────────────────────╯
 Do you want to make this edit to onboarding.rs?
 ❯ 1. Yes
   2. Yes, allow all edits during this session (shift+tab)
   3. No, and tell Claude what to do differently (esc)";
    const CLAUDE_THEME: &str = " Let's get started.

 Choose the text style that looks best with your terminal
 To change this later, run /theme

 ❯ 1. Dark mode ✔
   2. Light mode
   3. Dark mode (colorblind-friendly)
   4. Light mode (colorblind-friendly)";
    const CLAUDE_WORKING: &str = " ● I'll split the onboarding into three screens.

 ✻ Pondering… (12s · ↑ 1.2k tokens · esc to interrupt)

╭───────────────────────────────────────────────────────────╮
│ >                                                         │
╰───────────────────────────────────────────────────────────╯
  ? for shortcuts";
    const CLAUDE_IDLE: &str = " ● Done. The plan is in the brief note.

╭───────────────────────────────────────────────────────────╮
│ > Try \"write a test for onboarding.rs\"                    │
╰───────────────────────────────────────────────────────────╯
  ? for shortcuts";
    const CODEX_TRUST: &str = "> You are running Codex in C:\\Projects\\checkout

  Since this folder is version controlled, you may wish to
  allow Codex to work in this folder without asking for
  approval.

› 1. Yes, allow Codex to work in this folder without asking
     for approval
  2. No, ask me to approve edits and commands

  Press enter to continue";
    const CODEX_EXEC: &str = "• Running cargo test --release

  Would you like to run the following command?

  $ cargo test --release

› 1. Yes, proceed (y)
  2. Yes, and don't ask again for this command (a)
  3. No, and tell Codex what to do differently (esc)

  Press enter to confirm or esc to cancel";
    const CODEX_WORKING: &str = "• Explored
  └ Read onboarding.rs

• Working (8s • esc to interrupt)


› Ask Codex to do anything

  gpt-5 medium · C:\\Projects\\checkout";
    const CODEX_IDLE: &str = "╭─────────────────────────────────────────────────────────╮
│ >_ OpenAI Codex (v0.154.0)                              │
│                                                         │
│ model:     gpt-5 medium   /model to change              │
│ directory: C:\\Projects\\checkout                         │
╰─────────────────────────────────────────────────────────╯

  Tip: Try the Desktop app. Run 'codex app' or visit
  https://chatgpt.com/codex?app-landing-page=true

› Ask Codex to do anything

  gpt-5 medium · C:\\Projects\\checkout";
    const GEMINI_TRUST: &str = " ╭─────────────────────────────────────────────────────────╮
 │                                                         │
 │ Do you trust the files in this folder?                  │
 │                                                         │
 │ Trusting a folder allows Gemini CLI to load its local   │
 │ configurations, including custom commands, hooks, MCP   │
 │ servers, agent skills, and settings. These              │
 │ configurations could execute code on your behalf or     │
 │ change the behavior of the CLI.                         │
 │                                                         │
 │ ● 1. Trust folder (terminal-qa)                         │
 │   2. Trust parent folder (build)                        │
 │   3. Don't trust                                        │
 │                                                         │
 ╰─────────────────────────────────────────────────────────╯";
    const GEMINI_SHELL: &str = " ╭─────────────────────────────────────────────────────────╮
 │ ?  Shell cargo test --release                           │
 │                                                         │
 │ cargo test --release                                    │
 │                                                         │
 │ Allow execution of: 'cargo'?                            │
 │                                                         │
 │ ● 1. Yes, allow once                                    │
 │   2. Yes, allow always ...                              │
 │   3. No, suggest changes (esc)                          │
 ╰─────────────────────────────────────────────────────────╯
 {spin} Waiting for user confirmation...";
    const GEMINI_AUTH: &str = " ╭─────────────────────────────────────────────────────────╮
 │ Get started                                             │
 │                                                         │
 │ How would you like to authenticate for this project?    │
 │                                                         │
 │ ● 1. Login with Google                                  │
 │   2. Use Gemini API Key                                 │
 │   3. Vertex AI                                          │
 ╰─────────────────────────────────────────────────────────╯";
    const GEMINI_WORKING: &str = " ✦ I'll read the onboarding module first.

 {spin} Reading the project files (esc to cancel, {secs}s)

 ╭─────────────────────────────────────────────────────────╮
 │ >   Type your message or @path/to/file                  │
 ╰─────────────────────────────────────────────────────────╯
 ~\\checkout          no sandbox          gemini-2.5-pro";
    const GEMINI_IDLE: &str = " ✦ The tests pass. Anything else?

 ╭─────────────────────────────────────────────────────────╮
 │ >   Type your message or @path/to/file                  │
 ╰─────────────────────────────────────────────────────────╯
 ~\\checkout          no sandbox          gemini-2.5-pro";
    /// A screen as 18 rows: the snapshot at the top and blank rows below, like a tall pane.
    fn screen(s: &str, spin: &str, secs: u32) -> Vec<String> {
        let s = s.replace("{spin}", spin).replace("{secs}", &secs.to_string());
        let mut rows: Vec<String> = s.lines().map(str::to_string).collect();
        rows.resize(rows.len().max(18), String::new());
        rows
    }
    #[test]
    fn prompts_of_each_cli_read_as_needs_input() {
        for (name, snap, asks) in [
            ("Claude trust", CLAUDE_TRUST, true),
            ("Claude bash approval", CLAUDE_BASH, true),
            ("Claude edit approval", CLAUDE_EDIT, true),
            ("Claude theme choice", CLAUDE_THEME, true),
            ("Claude working", CLAUDE_WORKING, false),
            ("Claude idle", CLAUDE_IDLE, false),
            ("Codex trust", CODEX_TRUST, true),
            ("Codex command approval", CODEX_EXEC, true),
            ("Codex working", CODEX_WORKING, false),
            ("Codex idle", CODEX_IDLE, false),
            ("Gemini trust", GEMINI_TRUST, true),
            ("Gemini shell approval", GEMINI_SHELL, true),
            ("Gemini sign-in choice", GEMINI_AUTH, true),
            ("Gemini working", GEMINI_WORKING, false),
            ("Gemini idle", GEMINI_IDLE, false),
        ] {
            let mut w = Watch::default();
            let t0 = Instant::now();
            w.observe(&screen(snap, "⠋", 3), t0);
            assert_eq!(w.asks, asks, "{name}");
            // Once the screen holds still, prompts need the user and the rest is idle.
            let later = w.status(t0 + Duration::from_secs(2), None);
            assert_eq!(later, if asks { Status::NeedsInput } else { Status::Idle }, "{name}");
        }
        // A numbered list being typed at a prompt is not a choice list.
        assert!(!asks_for_input("│ > 1. fix the build │\n? for shortcuts"));
        assert!(!asks_for_input("> \n? for shortcuts"));
        assert!(asks_for_input("Allow command? [Y/n]"));
    }
    #[test]
    fn status_follows_the_screen_not_the_output() {
        let ms = |n: u64| Duration::from_millis(n);
        let t0 = Instant::now();
        let mut w = Watch::default();
        assert_eq!(w.status(t0, None), Status::Starting);
        // Escape sequences that draw nothing are not a first screen.
        w.observe(&screen("", "", 0), t0);
        assert_eq!(w.status(t0 + ms(2000), None), Status::Starting);
        // Gemini's trust prompt: drawing it is work, a moment later it needs the user.
        w.observe(&screen(GEMINI_TRUST, "", 0), t0);
        assert_eq!(w.status(t0 + ms(100), None), Status::Working);
        assert_eq!(w.status(t0 + ms(600), None), Status::NeedsInput);
        assert_eq!(w.due(t0 + ms(100), true), Some(ms(400)));
        // Gemini keeps writing (identical redraws, cursor and title updates): still a prompt.
        for i in 1..20 {
            w.observe(&screen(GEMINI_TRUST, "", 0), t0 + ms(600 + 100 * i));
            assert_eq!(w.status(t0 + ms(650 + 100 * i), None), Status::NeedsInput);
        }
        // An approval with a spinner beside it changes the screen every frame: once the
        // prompt itself held still for half a second it needs the user.
        let t1 = t0 + ms(5000);
        let spin = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        for (i, s) in spin.iter().enumerate() {
            w.observe(&screen(GEMINI_SHELL, s, 0), t1 + ms(100 * i as u64));
            let expect = if i < 5 { Status::Working } else { Status::NeedsInput };
            assert_eq!(w.status(t1 + ms(100 * i as u64 + 10), None), expect, "frame {i}");
        }
        // Working spinners without a question stay Working while they move, then go Idle.
        let t2 = t1 + ms(5000);
        for i in 0..20u64 {
            w.observe(&screen(GEMINI_WORKING, spin[i as usize % 10], 3 + i as u32 / 10), t2 + ms(100 * i));
            assert_eq!(w.status(t2 + ms(100 * i + 50), None), Status::Working, "Gemini working {i}");
        }
        w.observe(&screen(GEMINI_IDLE, "", 0), t2 + ms(2000));
        assert_eq!(w.status(t2 + ms(2100), None), Status::Working);
        assert_eq!(w.status(t2 + ms(3300), None), Status::Idle);
        // Claude's timer changes only digits: still work.
        let t3 = t2 + ms(5000);
        w.observe(&screen(CLAUDE_WORKING, "", 0), t3);
        w.observe(&screen(&CLAUDE_WORKING.replace("12s", "13s"), "", 0), t3 + ms(1000));
        assert_eq!(w.status(t3 + ms(1500), None), Status::Working);
        assert_eq!(w.status(t3 + ms(2300), None), Status::Idle);
        // The echo of typing at the prompt is not work.
        let t4 = t3 + ms(5000);
        w.observe(&screen(&CLAUDE_IDLE.replace("Try \"write a test for onboarding.rs\"", "hello"), "", 0), t4 + ms(80));
        assert_eq!(w.status(t4 + ms(200), Some(t4)), Status::Idle);
        assert_eq!(w.status(t4 + ms(200), Some(t4 - ms(2000))), Status::Working);
    }
}
/// One egui pass over a pane, routing keyboard events like the board does.
#[cfg(test)]
fn pane_frame(ctx: &Context, t: Option<&mut Terminal>, events: Vec<Event>) -> (PaneEvents, FullOutput) {
    pane_frame_with(ctx, t, events, false)
}
#[cfg(test)]
fn pane_frame_with(ctx: &Context, mut t: Option<&mut Terminal>, events: Vec<Event>, resume: bool) -> (PaneEvents, FullOutput) {
    let mut ev = PaneEvents::default();
    let out = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 500.))),
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter().clone();
                let body = Rect::from_min_size(pos2(20., 20.), vec2(640., 360.));
                ev = pane(ui, &p, t.as_deref_mut(), 7, body, 1., 1., true, true, resume);
            });
            if let Some(t) = t.as_deref() {
                if !t.ended {
                    t.keyboard(ctx).unwrap();
                }
            }
        },
    );
    (ev, out)
}
#[cfg(test)]
#[test]
fn pane_selects_copies_and_restarts() {
    let ctx = Context::default();
    let mut f = FontDefinitions::default();
    for name in ["bold", "lucide"] {
        f.families.insert(FontFamily::Name(name.into()), f.families[&FontFamily::Proportional].clone());
    }
    ctx.set_fonts(f);
    let mut t = Terminal::open(3, Path::new(root()), ctx.clone(), false, "").unwrap();
    // The first passes size the session to the pane.
    for _ in 0..3 {
        pane_frame(&ctx, Some(&mut t), vec![]);
    }
    let (rows, cols) = t.size;
    assert!(rows >= 18 && cols >= 70, "{rows}x{cols}");
    t.send(b"Write-Output folio-select-test\r").unwrap();
    let row = (0..60)
        .find_map(|_| {
            thread::sleep(std::time::Duration::from_millis(150));
            let p = t.parser.lock().unwrap();
            let found = p.screen().rows(0, cols).position(|l| l.trim() == "folio-select-test");
            found
        })
        .expect("command output");
    // Drag across the output word, as a person would with the mouse.
    let unit = ctx.fonts(|f| f.glyph_width(&FontId::monospace(13.), 'M'));
    let y = 31. + row as f32 * 16. + 8.;
    let (a, b) = (pos2(31. + unit * 0.4, y), pos2(31. + unit * 16.6, y));
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    pane_frame(&ctx, Some(&mut t), vec![Event::PointerMoved(a)]);
    pane_frame(&ctx, Some(&mut t), vec![press(a, true)]);
    pane_frame(&ctx, Some(&mut t), vec![Event::PointerMoved(a + vec2(unit * 6., 0.))]);
    pane_frame(&ctx, Some(&mut t), vec![Event::PointerMoved(b)]);
    pane_frame(&ctx, Some(&mut t), vec![press(b, false)]);
    assert_eq!(t.selected_text().as_deref(), Some("folio-select-test"));
    // Ctrl+Shift+C arrives as Copy and puts the selection on the clipboard.
    let (_, out) = pane_frame(&ctx, Some(&mut t), vec![Event::Copy]);
    assert!(out
        .platform_output
        .commands
        .contains(&OutputCommand::CopyText("folio-select-test".into())));
    assert!(t.selected_text().is_none(), "copying clears the selection");
    // An exited session offers Restart session in the pane.
    t.send(b"exit 3\r").unwrap();
    for _ in 0..60 {
        if matches!(t.status(), Status::Exited(_)) {
            break;
        }
        thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(t.status(), Status::Exited(Some(3)));
    let button = pos2(660. - 1. - 170. + 78., 380. - 1. - 32.);
    pane_frame(&ctx, Some(&mut t), vec![Event::PointerMoved(button)]);
    pane_frame(&ctx, Some(&mut t), vec![press(button, true)]);
    let (ev, _) = pane_frame(&ctx, Some(&mut t), vec![press(button, false)]);
    assert!(ev.restart);
    // Panes without a session in this run offer Start session at the center.
    let center = pos2(340., 200. + 16.);
    pane_frame(&ctx, None, vec![Event::PointerMoved(center)]);
    pane_frame(&ctx, None, vec![press(center, true)]);
    let (ev, _) = pane_frame(&ctx, None, vec![press(center, false)]);
    assert!(ev.restart && !ev.resume);
    // Agents with a conversation to go back to offer Continue first, New session beside it.
    // The pane is 640 wide: Continue last conversation (236) then New session (132), centered.
    let click = |at: Pos2| {
        pane_frame_with(&ctx, None, vec![Event::PointerMoved(at)], true);
        pane_frame_with(&ctx, None, vec![press(at, true)], true);
        pane_frame_with(&ctx, None, vec![press(at, false)], true).0
    };
    let left = 340. - (236. + 8. + 132.) / 2.;
    let ev = click(pos2(left + 118., 216.));
    assert!(ev.restart && ev.resume, "Continue");
    let ev = click(pos2(left + 236. + 8. + 66., 216.));
    assert!(ev.restart && !ev.resume, "New session");
    // Same choice on the exit band: Continue at the right edge, New session to its left.
    let mut t = Terminal::open(3, Path::new(root()), ctx.clone(), false, "").unwrap();
    t.kill();
    for _ in 0..40 {
        if t.ended {
            break;
        }
        t.status();
        thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(t.ended);
    let y = 380. - 1. - 32.;
    let mut at = |x: f32| {
        pane_frame_with(&ctx, Some(&mut t), vec![Event::PointerMoved(pos2(x, y))], true);
        pane_frame_with(&ctx, Some(&mut t), vec![press(pos2(x, y), true)], true);
        pane_frame_with(&ctx, Some(&mut t), vec![press(pos2(x, y), false)], true).0
    };
    let right = 660. - 1. - 14.;
    let ev = at(right - 118.);
    assert!(ev.restart && ev.resume);
    let ev = at(right - 236. - 8. - 66.);
    assert!(ev.restart && !ev.resume);
}
#[cfg(test)]
#[test]
fn interactive_startup_no_prompt() {
    // Needs Claude Code, Codex and Gemini CLI installed; CI runners (FOLIO_CI) have none.
    if std::env::var_os("FOLIO_CI").is_some() {
        println!("FOLIO_CI: agent CLI startup skipped");
        return;
    }
    for k in 0..3 {
        let path = Path::new(crate::terminal::root()).join("build/terminal-qa");
        std::fs::create_dir_all(&path).unwrap();
        let mut t = Terminal::spawn(k, &path, Context::default(), false).unwrap();
        t.resize(27, 88);
        let mut visible = false;
        for _ in 0..100 {
            thread::sleep(std::time::Duration::from_millis(150));
            let txt = t.parser.lock().unwrap().screen().contents();
            if txt.trim().len() > 55 {
                visible = true;
                break;
            }
        }
        let status = t.status();
        let alive = !t.ended;
        println!("{} running={alive} rendered={visible} status={status:?}", NAMES[k]);
        assert!(alive && visible);
        assert_ne!(status, Status::Idle, "a session that just rendered is not idle yet");
        // Closing the pane interrupts the program instead of killing it outright.
        t.stop();
        assert!(t.stopping());
    }
}

#[test]
#[ignore = "Requires the local WSL checkout"]
fn ubuntu_workspace() {
    // FOLIO_WSL_PROJECT="Distro:/abs/linux/repo" names a local checkout with CLAUDE.md and AGENTS.md.
    let spec = std::env::var("FOLIO_WSL_PROJECT").expect("set FOLIO_WSL_PROJECT=Distro:/path");
    let (distro, linux) = spec.split_once(':').unwrap();
    let target = crate::workspace::unc(distro, linux);
    let folder = Path::new(&target);
    assert!(folder.join("CLAUDE.md").is_file() && folder.join("AGENTS.md").is_file());
    for k in [3, 0, 1, 2] {
        let mut t = Terminal::open(
            k,
            folder,
            Context::default(),
            k != 3,
            if k == 3 {
                "pwd; git rev-parse --show-toplevel; git branch --show-current"
            } else {
                ""
            },
        )
        .unwrap();
        for _ in 0..240 {
            t.poll_exit();
            if t.ended {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(100))
        }
        thread::sleep(std::time::Duration::from_millis(250));
        let txt = t.visible_text();
        println!(
            "WSL {} {}",
            NAMES[k],
            txt.chars().take(400).collect::<String>()
        );
        assert_eq!(t.code, Some(0));
        if k == 3 {
            assert!(txt.matches(linux).count() >= 2 && txt.contains("main"));
        } else {
            assert!(txt.contains('.'))
        }
    }
}
