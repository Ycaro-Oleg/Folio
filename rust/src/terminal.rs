use eframe::egui::*;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
};
pub const NAMES: [&str; 4] = ["Claude", "Codex", "Gemini", "PowerShell"];
/// Folio's home folder: data/, build/ runtimes and captures live under it.
/// FOLIO_HOME wins. A copy under <repo>/build or a cargo target uses the source checkout.
/// Any other installed copy keeps its data in %LOCALAPPDATA%/Folio.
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
pub fn root() -> &'static str {
    static R: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let norm = |p: &Path| p.to_string_lossy().replace('\\', "/");
        if let Some(h) = std::env::var_os("FOLIO_HOME").filter(|h| !h.is_empty()) {
            return norm(Path::new(&h));
        }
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
fn command(k: usize) -> (PathBuf, Vec<PathBuf>) {
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
    let app = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
    let root = Path::new(crate::terminal::root());
    match k{
  0=>(home.join(".local/bin/claude.exe"),vec![]),
  1=>(app.join("npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin/codex.exe"),vec![]),
  2=>(root.join("build/runtime/node_modules/node-win-x64/bin/node.exe"),vec![root.join("build/providers/node_modules/@google/gemini-cli/bundle/gemini.js")]),
  _=>(PathBuf::from("C:/Windows/System32/WindowsPowerShell/v1.0/powershell.exe"),vec!["-NoLogo".into(),"-NoProfile".into()])
 }
}
type Output = Arc<Mutex<Box<dyn Write + Send>>>;
pub struct Terminal {
    pub bridge: Option<crate::agent::Bridge>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    writer: Output,
    parser: Arc<Mutex<vt100::Parser>>,
    size: (u16, u16),
    pub ended: bool,
    last: Arc<Mutex<Option<std::time::Instant>>>,
}
fn size(r: u16, c: u16) -> PtySize {
    PtySize {
        rows: r,
        cols: c,
        pixel_width: 0,
        pixel_height: 0,
    }
}
impl Terminal {
    pub fn spawn(k: usize, folder: &Path, ctx: Context, version: bool) -> Result<Self, String> {
        Self::open(k, folder, ctx, version, "")
    }
    pub fn active(&self) -> bool {
        self.last
            .lock()
            .unwrap()
            .is_some_and(|s| s.elapsed().as_millis() < 1300)
    }
    pub fn open(
        k: usize,
        folder: &Path,
        ctx: Context,
        version: bool,
        startup: &str,
    ) -> Result<Self, String> {
        let linux = crate::workspace::split(&folder.to_string_lossy());
        let bridge = if !version && k < 3 {
            Some(crate::agent::Bridge::new(
                ctx.clone(),
                linux.is_some(),
                false,
            )?)
        } else {
            None
        };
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
                let pinned = |name: &str| {
                    let local = Path::new(root()).join("build/linux-agents/node_modules/.bin").join(name);
                    if local.exists() {
                        wsl_mount(&local.to_string_lossy())
                    } else {
                        name.to_string()
                    }
                };
                let bin = match k {
                    0 => "claude".to_string(),
                    1 => pinned("codex"),
                    _ => pinned("gemini"),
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
            command(k)
        };
        if k == 3 && linux.is_none() && !startup.is_empty() {
            args.extend(["-NoExit".into(), "-Command".into(), startup.into()]);
        }
        if !folder.is_dir() {
            return Err("Choose an existing working directory".into());
        }
        if !exe.exists() {
            return Err(format!("Missing {}", exe.display()));
        }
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
        let last = Arc::new(Mutex::new(None));
        let pulse = last.clone();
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
                *pulse.lock().unwrap() = Some(std::time::Instant::now());
                parser.process(&buf[start..n]);
                drop(parser);
                ctx.request_repaint();
            }
            ctx.request_repaint();
        });
        Ok(Self {
            bridge,
            master: pair.master,
            child,
            writer,
            parser,
            size: (24, 80),
            ended: false,
            last,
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
        if self.size != (rows, cols) && self.master.resize(size(rows, cols)).is_ok() {
            self.size = (rows, cols);
            self.parser.lock().unwrap().set_size(rows, cols);
        }
    }
    pub fn send(&self, bytes: &[u8]) -> Result<(), String> {
        if self.ended {
            return Err("Session closed".into());
        }
        self.parser.lock().unwrap().set_scrollback(0);
        self.writer
            .lock()
            .unwrap()
            .write_all(bytes)
            .map_err(|e| e.to_string())
    }
    pub fn paste(&self, s: &str) -> Result<(), String> {
        let bracket = self.parser.lock().unwrap().screen().bracketed_paste();
        if bracket {
            self.send(format!("\x1b[200~{}\x1b[201~", s.replace('\x1b', "")).as_bytes())
        } else {
            self.send(s.as_bytes())
        }
    }
    pub fn keyboard(&self, ctx: &Context) -> Result<(), String> {
        let app = self.parser.lock().unwrap().screen().application_cursor();
        for e in ctx.input(|i| i.events.clone()) {
            match e {
                Event::Text(t) => self.send(t.as_bytes())?,
                Event::Paste(s) => self.paste(&s)?,
                Event::Copy => self.send(&[3])?,
                Event::Cut => self.send(&[24])?,
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if modifiers.ctrl && matches!(key, Key::C | Key::V | Key::X) {
                        continue;
                    }
                    if modifiers.ctrl && key.name().len() == 1 {
                        let c = key.name().as_bytes()[0].to_ascii_uppercase();
                        if c.is_ascii_uppercase() {
                            self.send(&[c - 64])?;
                            continue;
                        }
                    }
                    let s = match key {
                        Key::Enter => "\r",
                        Key::Escape => "\x1b",
                        Key::Tab => "\t",
                        Key::Backspace => "\x7f",
                        Key::Delete => "\x1b[3~",
                        Key::Home => "\x1b[H",
                        Key::End => "\x1b[F",
                        Key::PageUp => "\x1b[5~",
                        Key::PageDown => "\x1b[6~",
                        Key::ArrowUp => {
                            if app {
                                "\x1bOA"
                            } else {
                                "\x1b[A"
                            }
                        }
                        Key::ArrowDown => {
                            if app {
                                "\x1bOB"
                            } else {
                                "\x1b[B"
                            }
                        }
                        Key::ArrowRight => {
                            if app {
                                "\x1bOC"
                            } else {
                                "\x1b[C"
                            }
                        }
                        Key::ArrowLeft => {
                            if app {
                                "\x1bOD"
                            } else {
                                "\x1b[D"
                            }
                        }
                        _ => continue,
                    };
                    self.send(s.as_bytes())?;
                }
                _ => {}
            }
        }
        Ok(())
    }
    pub fn paint(&mut self, p: &Painter, r: Rect, z: f32, focus: bool, scroll: f32) {
        self.ended = self.ended || self.child.try_wait().ok().flatten().is_some();
        let font = FontId::monospace(13. * z);
        let w = p.ctx().fonts(|f| f.glyph_width(&font, 'M'));
        let h = 16. * z;
        self.resize(
            (r.height() / h).floor().max(4.) as u16,
            (r.width() / w).floor().max(10.) as u16,
        );
        let mut data = self.parser.lock().unwrap();
        if scroll != 0. {
            let old = data.screen().scrollback();
            data.set_scrollback((old as i32 + (scroll / 10.).round() as i32).max(0) as usize);
        }
        let s = data.screen();
        let p = p.with_clip_rect(p.clip_rect().intersect(r));
        for row in 0..self.size.0 {
            for col in 0..self.size.1 {
                let Some(c) = s.cell(row, col) else { continue };
                let xy = r.min + vec2(col as f32 * w, row as f32 * h);
                let area = Rect::from_min_size(xy, vec2(w, h));
                let mut fg = color(c.fgcolor(), Color32::from_rgb(232, 233, 224));
                let mut bg = color(c.bgcolor(), DARK);
                if c.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if bg != DARK {
                    p.rect_filled(area, 0, bg);
                }
                if c.has_contents() && !c.is_wide_continuation() {
                    p.text(xy, Align2::LEFT_TOP, c.contents(), font.clone(), fg);
                }
                if focus
                    && !s.hide_cursor()
                    && s.scrollback() == 0
                    && s.cursor_position() == (row, col)
                {
                    p.line_segment(
                        [area.left_bottom(), area.right_bottom()],
                        (2., Color32::LIGHT_GREEN),
                    );
                }
            }
        }
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        if !self.ended {
            let _ = self.child.kill();
        }
    }
}
pub const DARK: Color32 = Color32::from_rgb(32, 34, 32);
fn color(c: vt100::Color, default: Color32) -> Color32 {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(a) => {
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pty() {
        for k in [3, 0, 1, 2] {
            let mut t = Terminal::spawn(k, Path::new(crate::terminal::root()), Context::default(), k != 3).unwrap();
            t.resize(28, 94);
            if k == 3 {
                t.send(b"Write-Output (41+1); exit\r").unwrap();
            }
            for _ in 0..240 {
                if t.child.try_wait().unwrap().is_some() {
                    break;
                }
                thread::sleep(std::time::Duration::from_millis(100))
            }
            thread::sleep(std::time::Duration::from_millis(160));
            let txt = t.parser.lock().unwrap().screen().contents();
            println!("{} {}", NAMES[k], txt.chars().take(185).collect::<String>());
            assert!(txt.contains(if k == 3 { "42" } else { "." }));
            assert!(t.child.try_wait().unwrap().unwrap().success());
        }
    }
}
#[cfg(test)]
#[test]
fn interactive_startup_no_prompt() {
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
        let alive = t.child.try_wait().unwrap().is_none();
        println!("{} running={alive} rendered={visible}", NAMES[k]);
        assert!(alive && visible);
    }
}
impl Terminal {
    pub fn visible_text(&self) -> String {
        self.parser.lock().unwrap().screen().contents()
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
            if t.child.try_wait().unwrap().is_some() {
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
        assert!(t.child.try_wait().unwrap().unwrap().success());
        if k == 3 {
            assert!(txt.matches(linux).count() >= 2 && txt.contains("main"));
        } else {
            assert!(txt.contains('.'))
        }
    }
}
