//! The "canvas" MCP bridge. Each agent terminal gets a private folder with `folio.mjs`, a
//! stdio MCP server the CLI starts. The server writes each tool call to `<uuid>.in`; Folio
//! validates it, applies board edits as one undoable batch and answers in `<uuid>.out`.
//! Access is opt-in per terminal from its header.
use super::*;
use base64::Engine;
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
type Result<T> = std::result::Result<T, String>;
/// Most operations in one request.
pub const MAX_OPS: usize = 96;
/// Largest request file Folio reads.
pub const MAX_REQUEST: u64 = 512 * 1024;
const MAX_ITEMS: usize = 1500;
const MAX_CREATE: usize = 48;
const MAX_REMOVE: usize = 24;
const MAX_IMAGES: usize = 4;
const MAX_LINKS: usize = 4000;
const MAX_STROKES: usize = 4000;
const MAX_POINTS: usize = 200_000;
pub struct Bridge {
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    pub enabled: bool,
}
impl Bridge {
    pub fn new(ctx: Context, linux: bool, enabled: bool) -> Result<Self> {
        let dir = Path::new(crate::terminal::root())
            .join("data/live")
            .join(format!("{:032x}", rand::random::<u128>()));
        fs::create_dir_all(&dir).map_err(err)?;
        let b = Self {
            dir,
            ready: Default::default(),
            stop: Default::default(),
            enabled,
        };
        fs::write(b.dir.join("folio.mjs"), include_str!("folio.mjs")).map_err(err)?;
        let (bin, script, _) = b.paths(linux);
        let cfg = json!({"mcpServers":{"folio":{"command":bin,"args":[script]}}});
        fs::write(b.dir.join("server.json"), cfg.to_string()).map_err(err)?;
        let dir = b.dir.clone();
        let stop = b.stop.clone();
        let ready = b.ready.clone();
        thread::spawn(move || watch(&dir, &stop, &ready, &ctx));
        Ok(b)
    }
    /// Node, the server script and the MCP config, as the CLI on this target sees them.
    pub fn paths(&self, linux: bool) -> (String, String, String) {
        let base = self.dir.to_string_lossy().replace('\\', "/");
        let path = if linux {
            crate::terminal::wsl_mount(&base)
        } else {
            base
        };
        (
            if linux {
                "node".to_string()
            } else {
                crate::providers::node()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|| "node".into())
            },
            format!("{path}/folio.mjs"),
            format!("{path}/server.json"),
        )
    }
    pub fn configure(&self, k: usize, linux: bool, args: &mut Vec<PathBuf>) -> Option<String> {
        let (bin, script, config) = self.paths(linux);
        match k {
            0 => args.extend(["--mcp-config".into(), config.into()]),
            1 => args.extend([
                PathBuf::from("-c"),
                format!("mcp_servers.folio.command={}", json!(bin)).into(),
                "-c".into(),
                format!("mcp_servers.folio.args={}", json!([script])).into(),
            ]),
            2 => return Some(config),
            _ => {}
        }
        None
    }
    /// The next pending request file, if the watcher saw one. Stays armed while more wait,
    /// since their change notifications may have arrived while this one was pending.
    fn next(&self) -> Option<PathBuf> {
        if !self.ready.swap(false, Ordering::AcqRel) {
            return None;
        }
        let waiting = requests(&self.dir);
        if waiting.len() > 1 {
            self.ready.store(true, Ordering::Release);
        }
        waiting.into_iter().next()
    }
}
/// Request files waiting in a bridge folder, oldest name first.
fn requests(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "in"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}
fn inbox(dir: &Path) -> Option<PathBuf> {
    requests(dir).into_iter().next()
}
/// Wakes when a request arrives instead of polling: a change notification on the bridge
/// folder fires when the server renames a request into place. The wait times out every
/// 250 ms only to notice that the terminal closed. Without notifications (unusual file
/// systems) it falls back to a poll that slows to once a second while idle.
fn watch(dir: &Path, stop: &AtomicBool, ready: &AtomicBool, ctx: &Context) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
        Storage::FileSystem::{
            FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
            FILE_NOTIFY_CHANGE_FILE_NAME,
        },
        System::Threading::WaitForSingleObject,
    };
    let check = || {
        if !ready.load(Ordering::Acquire) && inbox(dir).is_some() {
            ready.store(true, Ordering::Release);
            ctx.request_repaint();
            true
        } else {
            false
        }
    };
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call.
    let handle = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 0, FILE_NOTIFY_CHANGE_FILE_NAME) };
    if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
        check();
        let mut quiet = 0u32;
        while !stop.load(Ordering::Acquire) {
            // SAFETY: `handle` is a live change notification handle until closed below.
            if unsafe { WaitForSingleObject(handle, 250) } == WAIT_OBJECT_0 {
                quiet = 0;
                check();
                // SAFETY: re-arms the same live handle.
                if unsafe { FindNextChangeNotification(handle) } == 0 {
                    break;
                }
            } else {
                // A look every second in case a write arrived without a notification
                // (network or WSL mounts can drop them).
                quiet += 1;
                if quiet % 4 == 0 {
                    check();
                }
            }
        }
        // SAFETY: closes the handle opened above exactly once.
        unsafe { FindCloseChangeNotification(handle) };
    }
    let mut idle = 0u32;
    while !stop.load(Ordering::Acquire) {
        idle = if check() { 0 } else { idle.saturating_add(1) };
        thread::sleep(Duration::from_millis(if idle < 40 { 175 } else { 1000 }));
    }
    // The terminal closed: Drop removed the files; the folder goes once nothing watches it.
    let _ = fs::remove_dir(dir);
}
/// Reads one request, refusing oversized files before parsing them.
pub fn read_request(path: &Path) -> Result<Value> {
    if path.metadata().map_err(err)?.len() > MAX_REQUEST {
        return Err("Request too large".into());
    }
    serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)
}
/// Answers a request: removes `.in` and atomically publishes `.out`.
pub fn respond(path: &Path, result: &Value) {
    let _ = fs::remove_file(path);
    let tmp = path.with_extension("reply");
    if fs::write(&tmp, result.to_string()).is_ok() {
        let _ = fs::rename(tmp, path.with_extension("out"));
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for name in ["folio.mjs", "server.json"] {
            let _ = fs::remove_file(self.dir.join(name));
        }
        let _ = fs::remove_dir(&self.dir);
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn number(v: &Value) -> Result<f32> {
    v.as_f64()
        .filter(|n| n.abs() <= 1_000_000.)
        .map(|n| n as f32)
        .ok_or("Expected a coordinate within ±1000000".into())
}
/// Text up to 8 KB with control characters other than newline and tab removed.
fn string(v: &Value) -> Result<String> {
    v.as_str()
        .filter(|s| s.len() <= 8192)
        .map(|s| s.chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').collect())
        .ok_or("Expected text up to 8192 bytes".into())
}
fn dims(w: f32, h: f32) -> Result<()> {
    if !(214.0..=2400.).contains(&w) || !(150.0..=1800.).contains(&h) {
        return Err("Use width 214..2400 and height 150..1800".into());
    }
    Ok(())
}
fn item_id(v: &Value, created: &[u64]) -> Result<u64> {
    let n = v.as_i64().ok_or("Expected node ID")?;
    if n >= 0 {
        return Ok(n as u64);
    }
    created
        .get((n.unsigned_abs() - 1) as usize)
        .copied()
        .ok_or("Unknown new node".into())
}
fn read_image(folder: &str, v: &Value) -> Result<(String, image::DynamicImage)> {
    let name = string(v)?;
    let path = Path::new(&name);
    if !path.components().all(|v| {
        matches!(
            v,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    }) {
        return Err("Use a project-relative image file".into());
    }
    let root = fs::canonicalize(folder).map_err(err)?;
    let src = fs::canonicalize(root.join(path)).map_err(err)?;
    if !src.starts_with(&root) || !src.is_file() || src.metadata().map_err(err)?.len() > 32_000_000
    {
        return Err("Choose an image inside this project, max 32 MB".into());
    }
    let mut reader = image::ImageReader::open(&src).map_err(err)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96_000_000);
    reader.limits(limits);
    Ok((
        src.file_name().unwrap().to_string_lossy().into_owned(),
        reader.decode().map_err(err)?,
    ))
}
/// The result of agent board edits waiting in the banner until kept or undone.
#[derive(Clone, Debug, Default)]
pub struct BoardEdit {
    pub agents: Vec<u64>,
    pub ops: usize,
    pub touched: Vec<u64>,
    pub images: Vec<PathBuf>,
}
/// A fully validated batch. Nothing touches the board until it is committed.
pub struct Plan {
    pub items: Vec<Item>,
    pub links: Vec<(u64, u64)>,
    pub next: u64,
    pub created: Vec<u64>,
    pub touched: Vec<u64>,
    pub pictures: Vec<(u64, PathBuf, image::DynamicImage)>,
    pub summary: String,
}
#[derive(Default)]
struct Tally {
    notes: usize,
    sketches: usize,
    images: usize,
    moved: usize,
    resized: usize,
    texts: usize,
    strokes: usize,
    linked: usize,
    unlinked: usize,
    removed: usize,
}
impl Tally {
    fn summary(&self) -> String {
        let parts = [
            (self.notes, "note added", "notes added"),
            (self.sketches, "sketch added", "sketches added"),
            (self.images, "image added", "images added"),
            (self.texts, "note edited", "notes edited"),
            (self.strokes, "stroke drawn", "strokes drawn"),
            (self.moved, "item moved", "items moved"),
            (self.resized, "item resized", "items resized"),
            (self.linked, "link", "links"),
            (self.unlinked, "link removed", "links removed"),
            (self.removed, "item removed", "items removed"),
        ];
        parts
            .iter()
            .filter(|p| p.0 > 0)
            .map(|(n, one, many)| format!("{n} {}", if *n == 1 { one } else { many }))
            .collect::<Vec<_>>()
            .join(" · ")
    }
}
/// Validates `ops` against a copy of the board. Fails on the first invalid operation, naming
/// it, so a batch applies completely or not at all.
pub fn plan(
    items: &[Item],
    links: &[(u64, u64)],
    next: u64,
    agent: u64,
    folder: &str,
    ops: &[Value],
) -> Result<Plan> {
    if ops.is_empty() || ops.len() > MAX_OPS {
        return Err(format!("Send 1..{MAX_OPS} operations"));
    }
    let mut p = Plan {
        items: items.to_vec(),
        links: links.to_vec(),
        next,
        created: vec![],
        touched: vec![],
        pictures: vec![],
        summary: String::new(),
    };
    let mut tally = Tally::default();
    for (i, op) in ops.iter().enumerate() {
        let name = op
            .as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string();
        step(&mut p, &mut tally, agent, folder, op)
            .map_err(|e| format!("op {} ({name}): {e}", i + 1))?;
    }
    let present: std::collections::HashSet<u64> = p.items.iter().map(|o| o.id).collect();
    let mut seen = std::collections::HashSet::new();
    p.touched.retain(|id| present.contains(id) && seen.insert(*id));
    p.summary = tally.summary();
    Ok(p)
}
fn step(p: &mut Plan, tally: &mut Tally, agent: u64, folder: &str, op: &Value) -> Result<()> {
    let arr = op.as_array().ok_or("Expected an operation array")?;
    let name = arr.first().and_then(Value::as_str).ok_or("Expected an operation name")?;
    let arity: &[usize] = match name {
        "note" | "image" | "move" | "size" => &[4],
        "sketch" => &[3, 5],
        "text" | "draw" | "link" | "unlink" => &[3],
        "rect" => &[6],
        "remove" => &[2],
        _ => {
            return Err(
                "Unsupported operation. Use note, sketch, image, draw, rect, move, size, text, link, unlink or remove"
                    .into(),
            )
        }
    };
    if !arity.contains(&arr.len()) {
        return Err(format!("takes {} values", arity[0] - 1));
    }
    let is_terminal = |items: &[Item], id: u64| items.iter().any(|o| o.id == id && o.kind < SKETCH);
    match name {
        "note" | "sketch" | "image" => {
            if p.created.len() >= MAX_CREATE || p.items.len() >= MAX_ITEMS {
                return Err(format!("Create at most {MAX_CREATE} items per call and {MAX_ITEMS} per board"));
            }
            let k = match name {
                "note" => NOTE,
                "image" => IMAGE,
                _ => SKETCH,
            };
            let i = if k == SKETCH { 1 } else { 2 };
            let mut o = Item::new(p.next, k, number(&arr[i])?, number(&arr[i + 1])?, String::new());
            match k {
                NOTE => {
                    o.body = string(&arr[1])?;
                    tally.notes += 1;
                }
                SKETCH => {
                    if arr.len() == 5 {
                        o.w = number(&arr[3])?;
                        o.h = number(&arr[4])?;
                        dims(o.w, o.h)?;
                    }
                    tally.sketches += 1;
                }
                _ => {
                    if p.pictures.len() >= MAX_IMAGES {
                        return Err(format!("Max {MAX_IMAGES} image imports per call"));
                    }
                    let (title, pix) = read_image(folder, &arr[1])?;
                    o.w = 340.;
                    o.h = (340. * pix.height() as f32 / pix.width() as f32).clamp(130., 450.) + 38.;
                    o.body = title;
                    while o.asset().exists() || p.items.iter().any(|v| v.id == o.id) {
                        o.id += 1;
                    }
                    p.pictures.push((o.id, o.asset(), pix));
                    tally.images += 1;
                }
            }
            p.next = o.id + 1;
            p.created.push(o.id);
            p.touched.push(o.id);
            p.items.push(o);
        }
        "link" | "unlink" => {
            let a = item_id(&arr[1], &p.created)?;
            let b = item_id(&arr[2], &p.created)?;
            if a == b || ![a, b].iter().all(|id| p.items.iter().any(|o| o.id == *id)) {
                return Err("Invalid endpoints".into());
            }
            if [a, b].iter().any(|&id| is_terminal(&p.items, id) && id != agent) {
                return Err("Link other terminals manually".into());
            }
            p.links.retain(|v| *v != (a, b) && *v != (b, a));
            if name == "link" {
                if p.links.len() >= MAX_LINKS {
                    return Err(format!("Boards hold at most {MAX_LINKS} links"));
                }
                // Links into this agent point at it, so context direction stays explicit.
                p.links.push(if a == agent { (b, a) } else { (a, b) });
                tally.linked += 1;
            } else {
                tally.unlinked += 1;
            }
            p.touched.extend([a, b].into_iter().filter(|&id| id != agent));
        }
        _ => {
            let id = item_id(&arr[1], &p.created)?;
            if is_terminal(&p.items, id) && id != agent {
                return Err("Leave other terminals to the user".into());
            }
            if name == "remove" {
                let o = p.items.iter().find(|o| o.id == id).ok_or("Unknown item")?;
                if o.kind < SKETCH {
                    return Err("Terminals can only be closed by the user".into());
                }
                tally.removed += 1;
                if tally.removed > MAX_REMOVE {
                    return Err(format!("Remove at most {MAX_REMOVE} items per call"));
                }
                p.items.retain(|o| o.id != id);
                p.links.retain(|&(a, b)| a != id && b != id);
                return Ok(());
            }
            let o = p.items.iter_mut().find(|o| o.id == id).ok_or("Unknown item")?;
            match name {
                "move" => {
                    o.x = number(&arr[2])?;
                    o.y = number(&arr[3])?;
                    tally.moved += 1;
                }
                "size" => {
                    o.w = number(&arr[2])?;
                    o.h = number(&arr[3])?;
                    dims(o.w, o.h)?;
                    if o.kind < SKETCH && (o.w < 380. || o.h < 204.) {
                        return Err("Terminal requires at least 380x204".into());
                    }
                    if o.lines.iter().flatten().any(|[x, y]| *x > o.w || *y > o.h - 38.) {
                        return Err("Sketch strokes would fall outside the new size".into());
                    }
                    tally.resized += 1;
                }
                "text" if o.kind == NOTE => {
                    o.body = string(&arr[2])?;
                    tally.texts += 1;
                }
                "draw" | "rect" if o.kind == SKETCH => {
                    let stroke = if name == "draw" {
                        let coords = arr[2].as_array().ok_or("Expected flat x,y pairs")?;
                        if coords.len() < 4 || coords.len() > 4096 || coords.len() % 2 != 0 {
                            return Err("Expected 2..2048 coordinate pairs".into());
                        }
                        coords
                            .chunks(2)
                            .map(|xy| Ok([number(&xy[0])?, number(&xy[1])?]))
                            .collect::<Result<Vec<_>>>()?
                    } else {
                        let x = number(&arr[2])?;
                        let y = number(&arr[3])?;
                        let r = x + number(&arr[4])?;
                        let b = y + number(&arr[5])?;
                        vec![[x, y], [r, y], [r, b], [x, b], [x, y]]
                    };
                    if stroke
                        .iter()
                        .any(|[x, y]| *x < 0. || *y < 0. || *x > o.w || *y > o.h - 38.)
                    {
                        return Err(
                            "Stroke outside sketch. Drawing height is sheet height minus 38.".into(),
                        );
                    }
                    let points: usize = o.lines.iter().map(Vec::len).sum();
                    if o.lines.len() >= MAX_STROKES || points + stroke.len() > MAX_POINTS {
                        return Err("This sketch is full".into());
                    }
                    o.lines.push(stroke);
                    tally.strokes += 1;
                }
                _ => return Err(format!("Unsupported {name} on this node")),
            }
            if id != agent {
                p.touched.push(id);
            }
        }
    }
    Ok(())
}
impl App {
    /// Answers pending requests from agent terminals: `canvas` (needs canvas access),
    /// `terminals` and `message` (linked agents only, see relay.rs). Also advances message
    /// delivery and keeps crew records in step with the boards.
    pub fn service(&mut self, ctx: &Context) {
        self.crew_upkeep();
        if let Some(id) = self.crew.zoom.take() {
            // A compact message notice asked for its pane: glide to a zoom where the card fits.
            if let Some(b) = self.data.items.iter().find(|o| o.id == id).map(|o| o.rect()) {
                self.ed.goal = Some(self.framing(ctx.screen_rect(), b.expand(48.), 1.));
                ctx.request_repaint();
            }
        }
        let requests: Vec<_> = self
            .terms
            .iter()
            .filter_map(|(&id, t)| {
                let b = t.bridge.as_ref()?;
                Some((id, b.next()?, b.enabled, !t.ended))
            })
            .collect();
        for (id, path, enabled, live) in requests {
            let result = (|| -> Result<Value> {
                if !live {
                    return Err("This terminal's session ended.".into());
                }
                if !self.data.items.iter().any(|o| o.id == id && o.kind < 3) {
                    return Err("This terminal's project is not active.".into());
                }
                let args = read_request(&path)?;
                match args["tool"].as_str().unwrap_or("canvas") {
                    "terminals" => return self.peers(ctx, id, &args),
                    "message" => return self.relay_submit(ctx, id, &args),
                    "canvas" => {}
                    other => return Err(format!("Unknown tool {other}")),
                }
                if !enabled {
                    return Err(
                        "Canvas access off. Enable the canvas icon in this terminal header.".into(),
                    );
                }
                if args.get("ops").is_some()
                    && (self.dialog.is_some()
                        || ctx.input(|i| i.pointer.any_down())
                        || ctx.wants_keyboard_input())
                {
                    return Err("Canvas is busy. Retry when editing finishes.".into());
                }
                self.request(ctx, id, &args)
            })()
            .unwrap_or_else(|e| json!({"error":e}));
            respond(&path, &result);
            ctx.request_repaint();
        }
        self.relay_tick(ctx);
        if !self.crew.notice.is_empty() {
            self.notice = std::mem::take(&mut self.crew.notice);
        }
    }
    pub fn request(&mut self, ctx: &Context, agent: u64, args: &Value) -> Result<Value> {
        let offset = args["offset"].as_u64().unwrap_or(0) as usize;
        if let Some(ops) = args.get("ops") {
            return self.batch(ctx, agent, ops.as_array().ok_or("ops must be an array")?);
        }
        if let Some(id) = args["id"].as_u64() {
            let o = self
                .data
                .items
                .iter()
                .find(|i| i.id == id)
                .ok_or("Unknown item")?;
            if args["image"] == true {
                let img = match o.kind {
                    IMAGE => image::open(o.asset()).map_err(err)?,
                    SKETCH => image::load_from_memory(&o.image()?).map_err(err)?,
                    _ => return Err("Only images and sketches have previews".into()),
                };
                let mut png = std::io::Cursor::new(vec![]);
                img.thumbnail(768, 768)
                    .write_to(&mut png, image::ImageFormat::Png)
                    .map_err(err)?;
                return Ok(
                    json!({"png":base64::engine::general_purpose::STANDARD.encode(png.into_inner())}),
                );
            }
            let strokes: Vec<_> = o
                .lines
                .iter()
                .enumerate()
                .skip(offset)
                .take(24)
                .map(|(i, l)| {
                    let mut b = Rect::NOTHING;
                    for pt in l {
                        b.extend_with(Pos2::from(*pt))
                    }
                    json!([i, l.len(), b.min.x, b.min.y, b.width(), b.height()])
                })
                .collect();
            return Ok(
                json!({"id":id,"type":o.category(),"text":if o.kind==NOTE{o.body.chars().skip(offset).take(1800).collect::<String>()}else{o.caption()},"segments":strokes,"rect":[o.x,o.y,o.w,o.h],"links":self.data.links.iter().filter(|(a,b)|*a==id||*b==id).take(64).collect::<Vec<_>>()}),
            );
        }
        let mut items: Vec<_> = self.data.items.iter().collect();
        items.sort_by_key(|o| o.id);
        let nodes: Vec<_> = items
            .iter()
            .skip(offset)
            .take(32)
            .map(|o| {
                json!([
                    o.id,
                    o.category(),
                    o.x.round(),
                    o.y.round(),
                    o.w.round(),
                    o.h.round(),
                    short(&o.caption(), 42),
                    o.lines.len()
                ])
            })
            .collect();
        Ok(
            json!({"you":agent,"count":items.len(),"nodes":nodes,"links":self.data.links.iter().skip(offset).take(32).collect::<Vec<_>>(),"edgeCount":self.data.links.len()}),
        )
    }
    /// Applies a validated batch. Consecutive agent edits with no user change in between
    /// share one undo snapshot, so the banner's Undo restores the board as the user left it.
    fn batch(&mut self, ctx: &Context, agent: u64, ops: &[Value]) -> Result<Value> {
        let folder = self.find(agent).folder.clone();
        let plan = plan(
            &self.data.items,
            &self.data.links,
            self.data.next,
            agent,
            &folder,
            ops,
        )?;
        let mut written = vec![];
        let mut previews = vec![];
        for (id, path, img) in plan.pictures {
            let saved = fs::create_dir_all(path.parent().unwrap())
                .map_err(err)
                .and_then(|_| img.save(&path).map_err(err));
            if let Err(e) = saved {
                for f in &written {
                    let _ = fs::remove_file(f);
                }
                return Err(e);
            }
            written.push(path);
            previews.push((id, context::texture(ctx, img)));
        }
        let merge = self.history.is_some() && self.crew.edit.is_some();
        if !merge {
            self.history = Some((self.data.items.clone(), self.data.links.clone()));
            self.crew.edit = Some(Default::default());
        }
        if let Some(edit) = self.crew.edit.as_mut() {
            if !edit.agents.contains(&agent) {
                edit.agents.push(agent);
            }
            edit.ops += ops.len();
            edit.touched.extend(plan.touched.iter().copied());
            edit.images.extend(written);
        }
        self.data.items = plan.items;
        self.data.links = plan.links;
        self.data.next = plan.next;
        self.lib.images.extend(previews);
        self.lib
            .images
            .retain(|id, _| self.data.items.iter().any(|o| o.id == *id));
        self.source = None;
        self.dirty = true;
        let time = ctx.input(|i| i.time);
        flow::board_edited(&mut self.crew, agent, &plan.touched, plan.summary.clone(), time);
        self.notice.clear();
        Ok(json!({"ok":ops.len(),"created":plan.created,"summary":plan.summary,"undo":"The user can undo this batch from the banner"}))
    }
    /// Restores the board from before the agent's edits and deletes images they imported.
    pub fn undo_agent_edit(&mut self, ctx: &Context) {
        if let Some((items, links)) = self.history.take() {
            self.data.items = items;
            self.data.links = links;
            if let Some(edit) = self.crew.edit.take() {
                for f in edit.images {
                    let _ = fs::remove_file(f);
                }
            }
            self.load_images(ctx);
            self.dirty = true;
            self.reset();
            self.notice = "Agent edits undone".into();
        }
    }
    /// Frames the items an agent touched and outlines them briefly.
    pub fn review_agent_edit(&mut self, ctx: &Context) {
        let Some(edit) = &self.crew.edit else { return };
        let ids: Vec<u64> = edit
            .touched
            .iter()
            .copied()
            .filter(|id| self.data.items.iter().any(|o| o.id == *id))
            .collect();
        let mut b = Rect::NOTHING;
        for o in self.data.items.iter().filter(|o| ids.contains(&o.id) || edit.agents.contains(&o.id)) {
            b = b.union(rr(o.x, o.y, o.w, o.h));
        }
        if b.is_positive() {
            let view = self.viewport(ctx.screen_rect());
            self.z = ((view.width() - 160.) / b.width())
                .min((view.height() - 260.) / b.height())
                .clamp(0.28, 1.25);
            self.pan = -b.center().to_vec2() * self.z;
        }
        self.crew.highlight = Some((ids, ctx.input(|i| i.time)));
    }
    /// "Codex edited the board · Undo · Review" while an agent edit can still be undone.
    pub fn edit_banner(&mut self, ui: &mut Ui, view: Rect, ctx: &Context) {
        if self.history.is_none() {
            self.crew.edit = None;
        }
        let shown = self.history.is_some();
        // Linear progress: the slide applies its own ease-out below.
        let a = motion::linear(ctx, Id::new("edit-banner"), shown, 0.18);
        if !shown {
            return;
        }
        let edit = self.crew.edit.clone().unwrap_or_default();
        let who = match edit.agents.as_slice() {
            [one] => self
                .data
                .items
                .iter()
                .find(|o| o.id == *one)
                .map(|o| o.name().to_string())
                .or_else(|| self.crew.names.get(one).cloned())
                .unwrap_or_else(|| "An agent".into()),
            [] => "An agent".into(),
            many => format!("{} agents", many.len()),
        };
        let kind = edit
            .agents
            .first()
            .and_then(|id| self.terms.get(id))
            .map(|t| t.kind)
            .unwrap_or(1);
        let p = ui.painter().clone();
        let title = format!("{who} edited the board");
        let detail = if edit.ops > 0 {
            format!("{} change{}", edit.ops, if edit.ops == 1 { "" } else { "s" })
        } else {
            String::new()
        };
        let bold = FontId::new(14., FontFamily::Name("bold".into()));
        let th = t();
        let tw = p.layout_no_wrap(title.clone(), bold, th.ink).size().x;
        let dw = p.layout_no_wrap(format!("· {detail}"), FontId::proportional(13.), th.muted).size().x;
        let room = view.width() - 14. - 196.;
        let compact = 48. + tw + 12. + 92. + 102. + 40. > room;
        let width = 48. + tw + if compact { 0. } else { dw + 8. } + 12. + if compact { 36. + 36. } else { 92. + 102. } + 40.;
        let e = 1. - (1. - a).powi(3);
        let r = Rect::from_min_size(pos2(view.left() + 14., 72. - (1. - e) * 10.), vec2(width, 44.));
        elevated(&p, r, 22, th.raised, th.line_soft, 2);
        let tile = Rect::from_center_size(r.left_center() + vec2(24., 0.), vec2(26., 26.));
        crew::provider_tile(&p, tile.center(), 26., kind);
        text(&p, pos2(tile.right() + 10., r.center().y), &title, 14., th.ink, true);
        if !compact && !detail.is_empty() {
            text(&p, pos2(tile.right() + 18. + tw, r.center().y), &format!("· {detail}"), 13., th.muted, false);
        }
        let mut x = r.right() - 40.;
        if btn(ui, rr(x, r.top() + 7., 32., 30.), "x", "", "Keep the edits", false) {
            self.history = None;
            self.crew.edit = None;
            return;
        }
        let (review_w, undo_w) = if compact { (36., 36.) } else { (98., 88.) };
        x -= review_w + 4.;
        if btn(
            ui,
            rr(x, r.top() + 7., review_w, 30.),
            "scan-eye",
            if compact { "" } else { "Review" },
            "Show and outline what changed",
            false,
        ) {
            self.review_agent_edit(ctx);
        }
        x -= undo_w + 4.;
        if btn(
            ui,
            rr(x, r.top() + 7., undo_w, 30.),
            "undo-2",
            if compact { "" } else { "Undo" },
            "Restore the board from before these edits",
            false,
        ) {
            self.undo_agent_edit(ctx);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, Write};
    fn board() -> (Vec<Item>, Vec<(u64, u64)>) {
        let items = vec![
            Item::new(1, NOTE, 0., 0., String::new()),
            Item::new(2, SKETCH, 0., 0., String::new()),
            Item::new(10, 1, 0., 0., String::new()),
            Item::new(11, 0, 0., 0., String::new()),
        ];
        (items, vec![(1, 10)])
    }
    #[test]
    fn ops_are_validated_and_bounded() {
        let (items, links) = board();
        let ok = plan(
            &items,
            &links,
            20,
            10,
            ".",
            &[
                json!(["note", "Plan\u{7}\nnext", 10, 20]),
                json!(["link", -1, 10]),
                json!(["draw", 2, [1, 1, 50, 50]]),
                json!(["move", 1, 300, 40]),
                json!(["move", 10, 5, 5]),
            ],
        )
        .unwrap();
        assert_eq!(ok.created, vec![20]);
        let note = ok.items.iter().find(|o| o.id == 20).unwrap();
        assert_eq!(note.body, "Plan\nnext");
        assert!(ok.links.contains(&(20, 10)));
        assert_eq!(ok.items.iter().find(|o| o.id == 2).unwrap().lines.len(), 1);
        assert_eq!(ok.touched, vec![20, 2, 1]);
        assert_eq!(ok.summary, "1 note added · 1 stroke drawn · 2 items moved · 1 link");
        for (op, why) in [
            (json!(["teleport", 1]), "Unsupported operation"),
            (json!("note"), "operation array"),
            (json!(["note", "x", 1e9, 0]), "coordinate"),
            (json!(["note", "x", 0]), "takes 3 values"),
            (json!(["move", 11, 0, 0]), "other terminals"),
            (json!(["link", 1, 11]), "other terminals"),
            (json!(["remove", 10]), "closed by the user"),
            (json!(["text", 2, "hi"]), "Unsupported text"),
            (json!(["draw", 2, [1, 1, 5000, 5]]), "outside sketch"),
            (json!(["draw", 2, [1, 1, 2]]), "coordinate pairs"),
            (json!(["size", 10, 300, 300]), "380x204"),
            (json!(["link", 1, -3]), "Unknown new node"),
            (json!(["link", 1, 1]), "Invalid endpoints"),
            (json!(["move", 99, 0, 0]), "Unknown item"),
            (json!(["image", "../secret.png", 0, 0]), "project-relative"),
            (json!(["note", "x".repeat(9000), 0, 0]), "8192"),
        ] {
            let e = plan(&items, &links, 20, 10, ".", &[json!(["note", "ok", 0, 0]), op.clone()])
                .err()
                .unwrap_or_else(|| panic!("{op} should fail"));
            assert!(e.starts_with("op 2 "), "{e}");
            assert!(e.contains(why), "{op}: {e}");
        }
        assert!(plan(&items, &links, 20, 10, ".", &[]).is_err());
        let many: Vec<Value> = (0..97).map(|i| json!(["move", 1, i, 0])).collect();
        assert!(plan(&items, &links, 20, 10, ".", &many).err().unwrap().contains("1..96"));
        let notes: Vec<Value> = (0..49).map(|i| json!(["note", "n", i, 0])).collect();
        assert!(plan(&items, &links, 20, 10, ".", &notes).err().unwrap().contains("op 49"));
        let removes: Vec<Value> = (0..25)
            .map(|i| json!(["note", "n", i, 0]))
            .chain((1..=25).map(|i| json!(["remove", -i])))
            .collect();
        assert!(plan(&items, &links, 20, 10, ".", &removes).err().unwrap().contains("at most 24"));
    }
    fn wait_request(b: &Bridge) -> PathBuf {
        for _ in 0..80 {
            if let Some(p) = b.next() {
                return p;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("no request arrived");
    }
    fn answer(path: &Path, items: &[Item], links: &[(u64, u64)]) {
        let result = read_request(path)
            .and_then(|args| {
                let ops = args["ops"].as_array().cloned().unwrap_or_default();
                plan(items, links, 20, 10, ".", &ops)
            })
            .map(|p| json!({"ok": p.created.len(), "created": p.created, "summary": p.summary}))
            .unwrap_or_else(|e| json!({ "error": e }));
        respond(path, &result);
    }
    #[test]
    fn inbox_outbox_protocol() {
        let (items, links) = board();
        let b = Bridge::new(Context::default(), false, true).unwrap();
        let req = b.dir.join("t1.in");
        fs::write(&req, json!({"ops": [["note", "From the agent", 0, 0], ["link", -1, 10]]}).to_string()).unwrap();
        let path = wait_request(&b);
        assert_eq!(path, req);
        answer(&path, &items, &links);
        assert!(!req.exists());
        let out: Value = serde_json::from_slice(&fs::read(req.with_extension("out")).unwrap()).unwrap();
        assert_eq!(out["created"], json!([20]));
        // Oversized requests are refused before parsing.
        let big = b.dir.join("t2.in");
        fs::write(&big, vec![b' '; MAX_REQUEST as usize + 1]).unwrap();
        let path = wait_request(&b);
        assert_eq!(read_request(&path).unwrap_err(), "Request too large");
        respond(&path, &json!({"error": "Request too large"}));
        for f in ["t1.out", "t2.out"] {
            fs::remove_file(b.dir.join(f)).unwrap();
        }
    }
    #[test]
    fn mcp_server_round_trip() {
        // Runs folio.mjs under Node and plays the client; no model is involved.
        let Some(node) = crate::providers::node() else {
            println!("Node not found; skipped");
            return;
        };
        let (items, links) = board();
        let b = Bridge::new(Context::default(), false, true).unwrap();
        let mut child = std::process::Command::new(node)
            .arg(b.dir.join("folio.mjs"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(|l| l.ok()) {
                let _ = tx.send(line);
            }
        });
        let calls = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"canvas","arguments":{"ops":[["note","Hello board",40,40],["link",-1,10]]}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"canvas","arguments":{"ops":[["remove",11]]}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"canvas","arguments":{"ops":"nope"}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"terminals","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"message","arguments":{"to":11}}}),
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"shell","arguments":{}}}),
        ];
        let mut replies = HashMap::new();
        for call in calls {
            writeln!(stdin, "{call}").unwrap();
            let id = call["id"].as_u64().unwrap();
            let start = std::time::Instant::now();
            while !replies.contains_key(&id) && start.elapsed() < Duration::from_secs(15) {
                if let Some(p) = b.next() {
                    // Each request names its tool; the messaging tools get a stand-in answer.
                    match read_request(&p).ok().and_then(|v| v["tool"].as_str().map(String::from)).as_deref() {
                        Some("terminals") => respond(&p, &json!({"you": 10, "terminals": [[11, "Codex", "Codex", "Builder", "Idle", "you → them"]], "outbox": []})),
                        Some("canvas") => answer(&p, &items, &links),
                        other => respond(&p, &json!({"error": format!("unexpected tool {other:?}")})),
                    }
                }
                while let Ok(line) = rx.try_recv() {
                    let v: Value = serde_json::from_str(&line).unwrap();
                    replies.insert(v["id"].as_u64().unwrap(), v);
                }
                thread::sleep(Duration::from_millis(30));
            }
        }
        let _ = child.kill();
        assert_eq!(replies[&1]["result"]["serverInfo"]["name"], "folio");
        let names: Vec<_> = replies[&2]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["canvas", "terminals", "message"]);
        let ok = &replies[&3]["result"];
        assert_eq!(ok["isError"], false, "{ok}");
        assert!(ok["content"][0]["text"].as_str().unwrap().contains("1 note added · 1 link"));
        let bad = &replies[&4]["result"];
        assert_eq!(bad["isError"], true);
        assert!(bad["content"][0]["text"].as_str().unwrap().contains("op 1 (remove)"));
        assert_eq!(replies[&5]["result"]["isError"], true);
        let list = &replies[&6]["result"];
        assert_eq!(list["isError"], false, "{list}");
        assert!(list["content"][0]["text"].as_str().unwrap().contains("Builder"));
        // A message without text is refused before it reaches Folio; unknown tools are errors.
        assert!(replies[&7]["result"]["content"][0]["text"].as_str().unwrap().contains("needs to"));
        assert_eq!(replies[&8]["error"]["code"], -32602);
    }
}
