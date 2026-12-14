//! Provider discovery for Claude Code, Codex, Gemini CLI and the shell.
//!
//! Windows lookup order for each agent CLI:
//! 1. a user override: `FOLIO_CLAUDE`, `FOLIO_CODEX` or `FOLIO_GEMINI`, or the same keys
//!    (`claude`, `codex`, `gemini`) in `data/providers.json`;
//! 2. `where.exe <name>` on PATH, mapping npm shims (`codex.cmd`) to the real program;
//! 3. known install locations (the native Claude installer, the npm global Codex vendor
//!    binary, the bundled `build/runtime` Node with `build/providers` Gemini).
//!
//! WSL lookup runs `command -v` inside the distribution's interactive Bash, preferring the
//! pinned `build/linux-agents` binaries the launcher also prefers.
//! Every probe runs on a background thread and lands in a process-wide cache, so the picker
//! never blocks. `resolve` is the synchronous path used when a terminal actually starts.
use eframe::egui::Context;
use std::{
    collections::HashMap,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

/// Lowercase command names, indexed by terminal kind.
pub const IDS: [&str; 4] = ["claude", "codex", "gemini", "shell"];
/// Product names, indexed by terminal kind.
pub const LABELS: [&str; 4] = ["Claude Code", "Codex", "Gemini CLI", "Shell"];
const NO_WINDOW: u32 = 0x0800_0000;

/// How to start a provider: a program plus leading arguments.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Launch {
    pub exe: PathBuf,
    pub args: Vec<PathBuf>,
    /// Where the program came from, shown in the picker tooltip.
    pub via: &'static str,
}
/// Readiness of one provider on one target.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    Checking,
    Ready(Launch),
    Missing,
    Failed(String),
}
#[derive(Default)]
struct Wsl {
    found: Option<[Found; 4]>,
    home: Option<String>,
    busy: bool,
}
#[derive(Default)]
struct Cache {
    windows: Option<[Found; 4]>,
    windows_busy: bool,
    windows_at: Option<Instant>,
    distros: Option<Vec<String>>,
    distros_busy: bool,
    wsl: HashMap<String, Wsl>,
    forced: [bool; 4],
}
fn cache() -> std::sync::MutexGuard<'static, Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
/// One-line install hint for a missing provider.
pub fn hint(k: usize, wsl: bool) -> &'static str {
    match (k, wsl) {
        (0, false) => "irm https://claude.ai/install.ps1 | iex",
        (0, true) => "curl -fsSL https://claude.ai/install.sh | bash",
        (1, _) => "npm install -g @openai/codex",
        (2, _) => "npm install -g @google/gemini-cli",
        _ => "",
    }
}
/// Treats a provider as missing regardless of what is installed. Used by the `install`
/// capture so the not-installed state can be reviewed on a machine that has every CLI.
pub fn simulate_missing(k: usize) {
    let mut c = cache();
    c.forced[k.min(3)] = true;
    if let Some(found) = c.windows.as_mut() {
        found[k.min(3)] = Found::Missing;
    }
}
/// Starts (or restarts) Windows detection and the WSL distribution list in the background.
/// Results stay visible while a refresh runs, so reopening the picker never flickers.
pub fn refresh(ctx: &Context) {
    let mut c = cache();
    let fresh = c.windows_at.is_some_and(|t| t.elapsed() < Duration::from_secs(4));
    if !c.windows_busy && !fresh {
        c.windows_busy = true;
        let ctx = ctx.clone();
        thread::spawn(move || {
            let found = [0, 1, 2, 3].map(detect);
            let mut c = cache();
            c.windows = Some(found);
            c.windows_busy = false;
            c.windows_at = Some(Instant::now());
            drop(c);
            ctx.request_repaint();
        });
    }
    if !c.distros_busy && c.distros.is_none() {
        c.distros_busy = true;
        let ctx = ctx.clone();
        thread::spawn(move || {
            let list = crate::workspace::distribution_list();
            let mut c = cache();
            c.distros = Some(list);
            c.distros_busy = false;
            drop(c);
            ctx.request_repaint();
        });
    }
}
/// Blocking Windows detection, so capture modes show settled readiness.
pub fn warm() {
    let found = [0, 1, 2, 3].map(detect);
    let list = crate::workspace::distribution_list();
    let mut c = cache();
    c.windows = Some(found);
    c.windows_at = Some(Instant::now());
    c.distros = Some(list);
}
/// Cached Windows readiness. `Checking` until the first background probe finishes.
pub fn windows(k: usize) -> Found {
    cache()
        .windows
        .as_ref()
        .map(|f| f[k.min(3)].clone())
        .unwrap_or(Found::Checking)
}
/// Installed WSL distributions, or `None` while the list is still loading.
pub fn distros() -> Option<Vec<String>> {
    cache().distros.clone()
}
/// Cached WSL readiness for a distribution. The first call starts a background probe.
pub fn wsl(distro: &str, ctx: &Context) -> [Found; 4] {
    if distro.is_empty() {
        return [0, 1, 2, 3].map(|_| Found::Failed("No WSL distribution".into()));
    }
    let mut c = cache();
    let entry = c.wsl.entry(distro.to_string()).or_default();
    if let Some(found) = &entry.found {
        return found.clone();
    }
    if !entry.busy {
        entry.busy = true;
        let name = distro.to_string();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let (found, home) = detect_wsl(&name);
            let mut c = cache();
            let e = c.wsl.entry(name).or_default();
            e.found = Some(found);
            e.home = home;
            e.busy = false;
            drop(c);
            ctx.request_repaint();
        });
    }
    [0, 1, 2, 3].map(|_| Found::Checking)
}

/// The Linux home directory found during WSL detection, if any.
pub fn wsl_home(distro: &str) -> Option<String> {
    cache().wsl.get(distro).and_then(|w| w.home.clone())
}
/// Synchronous lookup for starting a Windows terminal. Uses the cache when it already holds
/// a ready program, probes otherwise, and explains how to install a missing CLI.
pub fn resolve(k: usize) -> Result<Launch, String> {
    let k = k.min(3);
    if let Some(Found::Ready(l)) = cache().windows.as_ref().map(|f| f[k].clone()) {
        if l.exe.exists() {
            return Ok(l);
        }
    }
    let found = detect(k);
    if let Some(all) = cache().windows.as_mut() {
        all[k] = found.clone();
    }
    match found {
        Found::Ready(l) => Ok(l),
        Found::Failed(e) => Err(e),
        _ => Err(format!(
            "{} is not installed · {}",
            LABELS[k],
            hint(k, false)
        )),
    }
}
/// Node for running JavaScript CLIs: the bundled runtime first, then PATH.
pub fn node() -> Option<PathBuf> {
    let bundled = Path::new(crate::terminal::root())
        .join("build/runtime/node_modules/node-win-x64/bin/node.exe");
    if bundled.is_file() {
        return Some(bundled);
    }
    where_exe("node")
        .into_iter()
        .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
}
fn launch(exe: PathBuf, args: Vec<PathBuf>, via: &'static str) -> Option<Launch> {
    exe.is_file().then_some(Launch { exe, args, via })
}
fn script(js: PathBuf, via: &'static str) -> Option<Launch> {
    if !js.is_file() {
        return None;
    }
    launch(node()?, vec![js], via)
}
/// Turns a user-provided path into a launch: `.js` runs with Node, `.cmd`/`.bat` with cmd.
fn from_file(p: PathBuf, via: &'static str) -> Option<Launch> {
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "js" | "mjs" | "cjs" => script(p, via),
        "cmd" | "bat" => {
            if !p.is_file() {
                return None;
            }
            launch(system32("cmd.exe"), vec!["/d".into(), "/c".into(), p], via)
        }
        _ => launch(p, vec![], via),
    }
}
fn system32(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&root).join("System32").join(name)
}
fn user_override(k: usize) -> Option<PathBuf> {
    let key = IDS[k];
    if let Some(v) = std::env::var_os(format!("FOLIO_{}", key.to_ascii_uppercase())) {
        if !v.is_empty() {
            return Some(PathBuf::from(v));
        }
    }
    let file = Path::new(crate::terminal::root()).join("data/providers.json");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    v.get(key)?.as_str().map(PathBuf::from)
}
/// All matches for a command on PATH, in `where.exe` order.
fn where_exe(name: &str) -> Vec<PathBuf> {
    let Ok(out) = Command::new(system32("where.exe"))
        .arg(name)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .output()
    else {
        return vec![];
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}
/// Maps a PATH hit to a program ConPTY can run directly. npm shims point at a package
/// folder next to them: prefer the native binary inside it, then its JavaScript entry.
fn from_path_hit(k: usize, hit: &Path) -> Option<Launch> {
    let ext = hit
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "exe" {
        return launch(hit.to_path_buf(), vec![], "PATH");
    }
    let dir = hit.parent()?.join("node_modules");
    let native = match k {
        1 => [
            "@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin/codex.exe",
            "@openai/codex/vendor/x86_64-pc-windows-msvc/codex/codex.exe",
        ]
        .iter()
        .find_map(|p| launch(dir.join(p), vec![], "npm")),
        _ => None,
    };
    native
        .or_else(|| {
            let js: &[&str] = match k {
                0 => &["@anthropic-ai/claude-code/cli.js"],
                1 => &["@openai/codex/bin/codex.js"],
                _ => &[
                    "@google/gemini-cli/bundle/gemini.js",
                    "@google/gemini-cli/dist/index.js",
                ],
            };
            js.iter().find_map(|p| script(dir.join(p), "npm"))
        })
        .or_else(|| (ext == "cmd").then(|| from_file(hit.to_path_buf(), "PATH")).flatten())
}
fn known(k: usize) -> Option<Launch> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
    let app = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
    let npm = app.join("npm");
    let root = Path::new(crate::terminal::root());
    match k {
        0 => launch(home.join(".local/bin/claude.exe"), vec![], "installer")
            .or_else(|| from_path_hit(0, &npm.join("claude.cmd"))),
        1 => from_path_hit(1, &npm.join("codex.cmd")),
        _ => from_path_hit(2, &npm.join("gemini.cmd")).or_else(|| {
            let js = root.join("build/providers/node_modules/@google/gemini-cli/bundle/gemini.js");
            let node = root.join("build/runtime/node_modules/node-win-x64/bin/node.exe");
            (js.is_file() && node.is_file()).then(|| Launch {
                exe: node,
                args: vec![js],
                via: "bundled",
            })
        }),
    }
}
/// Blocking Windows probe for one provider.
pub fn detect(k: usize) -> Found {
    let k = k.min(3);
    if cache().forced[k] {
        return Found::Missing;
    }
    if k == 3 {
        let ps = system32("WindowsPowerShell/v1.0/powershell.exe");
        return launch(ps, vec!["-NoLogo".into(), "-NoProfile".into()], "system")
            .map(Found::Ready)
            .unwrap_or(Found::Missing);
    }
    if let Some(p) = user_override(k) {
        return match from_file(p.clone(), "override") {
            Some(l) => Found::Ready(l),
            None => Found::Failed(format!("Override {} not found", p.display())),
        };
    }
    where_exe(IDS[k])
        .iter()
        .find_map(|hit| from_path_hit(k, hit))
        .or_else(|| known(k))
        .map(Found::Ready)
        .unwrap_or(Found::Missing)
}
/// The Linux program the launcher runs for a WSL agent: pinned build/linux-agents first.
pub fn pinned(name: &str) -> Option<String> {
    let local = Path::new(crate::terminal::root())
        .join("build/linux-agents/node_modules/.bin")
        .join(name);
    local
        .exists()
        .then(|| crate::terminal::wsl_mount(&local.to_string_lossy()))
}
/// Parses the `FOLIO:<key>=<value>` lines printed by the WSL probe script.
pub fn parse_probe(out: &str) -> HashMap<String, String> {
    out.lines()
        .filter_map(|l| l.trim().strip_prefix("FOLIO:")?.split_once('='))
        .map(|(k, v)| (k.to_string(), v.trim().to_string()))
        .collect()
}
fn detect_wsl(distro: &str) -> ([Found; 4], Option<String>) {
    let script = r#"echo "FOLIO:home=$HOME"; for c in claude codex gemini; do echo "FOLIO:$c=$(command -v "$c" 2>/dev/null)"; done"#;
    let child = Command::new(crate::workspace::WSL)
        .args(["-d", distro, "--cd", "~", "--exec", "/bin/bash", "-ic", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn();
    let fail = |e: String| ([0, 1, 2, 3].map(|_| Found::Failed(e.clone())), None);
    let Ok(mut child) = child else {
        return fail("WSL is unavailable".into());
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(25) => {
                thread::sleep(Duration::from_millis(60))
            }
            _ => {
                let _ = child.kill();
                return fail(format!("{distro} did not respond"));
            }
        }
    }
    let Ok(out) = child.wait_with_output() else {
        return fail(format!("{distro} did not respond"));
    };
    let v = parse_probe(&String::from_utf8_lossy(&out.stdout));
    let Some(home) = v.get("home").filter(|h| h.starts_with('/')).cloned() else {
        return fail(format!("Could not open {distro}"));
    };
    let found = [0, 1, 2, 3].map(|k| {
        if k == 3 {
            return Found::Ready(Launch {
                exe: "/bin/bash".into(),
                args: vec![],
                via: "system",
            });
        }
        let name = IDS[k];
        let pin = if k == 0 { None } else { pinned(name) };
        let path = v.get(name).filter(|p| p.starts_with('/'));
        match (pin, path) {
            (Some(p), _) => Found::Ready(Launch {
                exe: p.into(),
                args: vec![],
                via: "pinned",
            }),
            (None, Some(p)) => Found::Ready(Launch {
                exe: p.into(),
                args: vec![],
                via: "PATH",
            }),
            _ => Found::Missing,
        }
    });
    (found, Some(home))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probe_lines_and_shims() {
        let v = parse_probe(
            "bash: no job control\nFOLIO:home=/home/dev\nFOLIO:claude=/home/dev/.local/bin/claude\nFOLIO:codex=\nnoise=1\n",
        );
        assert_eq!(v["home"], "/home/dev");
        assert_eq!(v["claude"], "/home/dev/.local/bin/claude");
        assert_eq!(v["codex"], "");
        assert!(!v.contains_key("noise"));
        // A missing npm shim never resolves, and a real exe resolves to itself.
        assert!(from_path_hit(1, Path::new("Z:/nowhere/codex.cmd")).is_none());
        let shell = detect(3);
        assert!(matches!(shell, Found::Ready(_)), "{shell:?}");
        let Found::Ready(l) = shell else { unreachable!() };
        assert_eq!(from_path_hit(3, &l.exe).unwrap().exe, l.exe);
        assert!(hint(1, false).contains("@openai/codex"));
    }
    #[test]
    fn installed_providers_resolve() {
        // Every provider the pty tests start must resolve through discovery.
        for k in 0..4 {
            // CI runners (FOLIO_CI) only have the shell.
            if k != 3 && std::env::var_os("FOLIO_CI").is_some() {
                continue;
            }
            let l = resolve(k).unwrap();
            assert!(l.exe.is_file(), "{} {:?}", IDS[k], l);
            println!("{} via {} {}", IDS[k], l.via, l.exe.display());
        }
    }
}
