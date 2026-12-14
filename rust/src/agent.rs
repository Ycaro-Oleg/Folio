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
        thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                if !ready.load(Ordering::Acquire) && inbox(&dir).is_some() {
                    ready.store(true, Ordering::Release);
                    ctx.request_repaint();
                }
                thread::sleep(Duration::from_millis(175));
            }
        });
        Ok(b)
    }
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
                format!("{}/build/runtime/node_modules/node-win-x64/bin/node.exe", crate::terminal::root())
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
    fn next(&self) -> Option<PathBuf> {
        if !self.ready.swap(false, Ordering::AcqRel) {
            return None;
        }
        inbox(&self.dir)
    }
}
fn inbox(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "in"))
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
        .ok_or("Expected a coordinate".into())
}
fn string(v: &Value) -> Result<String> {
    v.as_str()
        .filter(|s| s.len() <= 8192)
        .map(String::from)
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
impl App {
    pub fn service(&mut self, ctx: &Context) {
        let requests: Vec<_> = self
            .terms
            .iter()
            .filter_map(|(&id, t)| {
                let b = t.bridge.as_ref()?;
                Some((id, b.next()?, b.enabled && !t.ended))
            })
            .collect();
        for (id, path, enabled) in requests {
            let result = (|| -> Result<Value> {
                if !enabled {
                    return Err(
                        "Canvas access off. Enable the canvas icon in this terminal header.".into(),
                    );
                }
                if !self.data.items.iter().any(|o| o.id == id && o.kind < 3) {
                    return Err("This terminal's project is not active.".into());
                }
                if path.metadata().map_err(err)?.len() > 524288 {
                    return Err("Request too large".into());
                }
                let args: Value =
                    serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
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
            let _ = fs::remove_file(&path);
            let tmp = path.with_extension("reply");
            if fs::write(&tmp, result.to_string()).is_ok() {
                let _ = fs::rename(tmp, path.with_extension("out"));
            }
            ctx.request_repaint();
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
    fn batch(&mut self, ctx: &Context, agent: u64, ops: &[Value]) -> Result<Value> {
        if ops.is_empty() || ops.len() > 96 {
            return Err("Send 1..96 operations".into());
        }
        let folder = self.find(agent).folder.clone();
        let mut items = self.data.items.clone();
        let mut links = self.data.links.clone();
        let mut next = self.data.next;
        let mut created = vec![];
        let mut pictures = vec![];
        for op in ops {
            let name = op[0].as_str().ok_or("Expected operation array")?;
            match name {
                "note" | "sketch" | "image" => {
                    let k = match name {
                        "note" => NOTE,
                        "image" => IMAGE,
                        _ => SKETCH,
                    };
                    let i = if k == SKETCH { 1 } else { 2 };
                    let mut o =
                        Item::new(next, k, number(&op[i])?, number(&op[i + 1])?, String::new());
                    if k == NOTE {
                        o.body = string(&op[1])?;
                    }
                    if k == SKETCH {
                        if op.get(3).is_some() {
                            o.w = number(&op[3])?;
                            o.h = number(&op[4])?;
                            dims(o.w, o.h)?;
                        }
                    }
                    if k == IMAGE {
                        if pictures.len() >= 4 {
                            return Err("Max four image imports per call".into());
                        }
                        let (title, pix) = read_image(&folder, &op[1])?;
                        o.w = 340.;
                        o.h = (340. * pix.height() as f32 / pix.width() as f32).clamp(130., 450.)
                            + 38.;
                        o.body = title;
                        while o.asset().exists() {
                            o.id += 1;
                        }
                        pictures.push((o.id, o.asset(), pix));
                    }
                    next = o.id + 1;
                    created.push(o.id);
                    items.push(o);
                }
                "link" | "unlink" => {
                    let a = item_id(&op[1], &created)?;
                    let b = item_id(&op[2], &created)?;
                    if a == b || ![a, b].iter().all(|id| items.iter().any(|o| o.id == *id)) {
                        return Err("Invalid endpoints".into());
                    }
                    if [a, b].iter().any(|id| {
                        items.iter().any(|o| o.id == *id && o.kind < SKETCH) && *id != agent
                    }) {
                        return Err("Link other terminals manually".into());
                    }
                    links.retain(|v| *v != (a, b) && *v != (b, a));
                    if name == "link" {
                        links.push(if a == agent { (b, a) } else { (a, b) })
                    }
                }
                _ => {
                    let id = item_id(&op[1], &created)?;
                    let o = items
                        .iter_mut()
                        .find(|o| o.id == id)
                        .ok_or("Unknown item")?;
                    match name {
                        "move" => {
                            o.x = number(&op[2])?;
                            o.y = number(&op[3])?;
                        }
                        "size" => {
                            o.w = number(&op[2])?;
                            o.h = number(&op[3])?;
                            dims(o.w, o.h)?;
                            if o.kind < SKETCH && (o.w < 380. || o.h < 204.) {
                                return Err("Terminal requires at least 380x204".into());
                            }
                        }
                        "text" if o.kind == NOTE => o.body = string(&op[2])?,
                        "draw" | "rect" if o.kind == SKETCH => {
                            let mut stroke = vec![];
                            if name == "draw" {
                                let coords = op[2].as_array().ok_or("Expected flat x,y pairs")?;
                                if coords.len() < 4 || coords.len() > 4096 || coords.len() % 2 != 0
                                {
                                    return Err("Expected 2..2048 coordinate pairs".into());
                                }
                                for xy in coords.chunks(2) {
                                    stroke.push([number(&xy[0])?, number(&xy[1])?])
                                }
                            } else {
                                let x = number(&op[2])?;
                                let y = number(&op[3])?;
                                let r = x + number(&op[4])?;
                                let b = y + number(&op[5])?;
                                stroke = vec![[x, y], [r, y], [r, b], [x, b], [x, y]];
                            }
                            if stroke
                                .iter()
                                .any(|[x, y]| *x < 0. || *y < 0. || *x > o.w || *y > o.h - 38.)
                            {
                                return Err("Stroke outside sketch. Drawing height is sheet height minus 38.".into());
                            }
                            o.lines.push(stroke);
                        }
                        "remove" if o.kind >= SKETCH => {
                            items.retain(|o| o.id != id);
                            links.retain(|&(a, b)| a != id && b != id);
                        }
                        _ => return Err(format!("Unsupported {name} on this node")),
                    }
                }
            }
        }
        let mut previews = vec![];
        for (id, path, img) in pictures {
            fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
            img.save(&path).map_err(err)?;
            previews.push((id, context::texture(ctx, img)));
        }
        self.history = Some((self.data.items.clone(), self.data.links.clone()));
        self.data.items = items;
        self.data.links = links;
        self.data.next = next;
        self.lib.images.extend(previews);
        self.lib
            .images
            .retain(|id, _| self.data.items.iter().any(|o| o.id == *id));
        self.source = None;
        self.dirty = true;
        self.notice = format!(
            "{} made {} canvas edits",
            self.find(agent).name(),
            ops.len()
        );
        Ok(json!({"ok":ops.len(),"created":created}))
    }
}
