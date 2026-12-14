//! The library: projects in nested folders, a recoverable trash, and the sidebar that
//! browses them (tree, search, inline rename, drag and drop, context menus, canvas items).
//!
//! The active project's board lives in [`Book`] itself (items, links, folder) while every
//! other project is a [`Page`] in `library.others`; [`Book::switch`] swaps them. Projects
//! have stable ids so rows, menus and live-session badges survive switching.
use super::*;
use eframe::egui::{
    emath::easing,
    text::{CCursor, CCursorRange, LayoutJob, LayoutSection, TextFormat, TextWrapping},
    text_edit::TextEditState,
};
use std::collections::HashSet;
use std::sync::Arc;

/// Persisted library: sidebar placement, folders, all projects and the trash.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Library {
    pub right: bool,
    pub hidden: bool,
    /// Folder path of the active project ("" is the top level).
    pub group: String,
    /// Name of the active project.
    pub project: String,
    pub others: Vec<Page>,
    /// Folder paths. Nested folders use `/`, e.g. `Work/Client A`.
    pub folders: Vec<String>,
    /// Stable id of the active project.
    pub id: u64,
    /// Last board edit of the active project (Unix seconds, 0 when unknown).
    pub edited: u64,
    /// Manual position of the active project within its folder.
    pub order: i64,
    /// Collapsed folder paths.
    pub closed: Vec<String>,
    pub trash: Vec<Trashed>,
    /// Next project or trash id.
    pub serial: u64,
    /// Share of the sidebar height given to the project tree (0 = default).
    pub split: f32,
}

/// A project that is not open right now.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Page {
    pub group: String,
    pub project: String,
    pub(crate) items: Vec<Item>,
    pub(crate) links: Vec<(u64, u64)>,
    /// Default working directory for this project's terminals.
    pub folder: String,
    pub id: u64,
    pub edited: u64,
    pub order: i64,
}

/// A deleted project, or a deleted folder with everything that was inside it.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Trashed {
    pub id: u64,
    /// Unix seconds.
    pub when: u64,
    /// The deleted folder path, empty when a single project was deleted.
    pub folder: String,
    /// The folder and its subfolders, recreated on restore.
    pub folders: Vec<String>,
    pub pages: Vec<Page>,
}

impl Trashed {
    pub fn name(&self) -> String {
        if !self.folder.is_empty() {
            leaf(&self.folder).to_string()
        } else {
            self.pages.first().map(|p| p.project.clone()).unwrap_or_default()
        }
    }
}

/// One project row, active or not.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: u64,
    pub name: String,
    pub group: String,
    pub edited: u64,
    pub order: i64,
    /// Index in `library.others`, `None` for the active project.
    pub index: Option<usize>,
}

pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map(|(a, _)| a).unwrap_or("")
}
pub fn leaf(path: &str) -> &str {
    path.rsplit_once('/').map(|(_, b)| b).unwrap_or(path)
}
pub fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}
/// True when `path` is `folder` or lies inside it.
pub fn within(path: &str, folder: &str) -> bool {
    path == folder || (path.len() > folder.len() && path.starts_with(folder) && path.as_bytes()[folder.len()] == b'/')
}
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
fn place_name(group: &str) -> String {
    if group.is_empty() {
        "the top level".into()
    } else {
        leaf(group).to_string()
    }
}
fn check_name(name: &str, folder: bool) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name".into());
    }
    if name.chars().count() > 48 {
        return Err("Use 48 characters or fewer".into());
    }
    if name.chars().any(char::is_control) {
        return Err("Names can't contain control characters".into());
    }
    if folder && name.contains('/') {
        return Err("Folder names can't contain /".into());
    }
    Ok(name.to_string())
}
/// Adds `path` and every parent of it to `folders`.
fn ensure_path(folders: &mut Vec<String>, path: &str) {
    let mut acc = String::new();
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        acc = join(&acc, seg);
        if !folders.contains(&acc) {
            folders.push(acc.clone());
        }
    }
}

impl Book {
    /// Fills defaults and repairs invariants after loading or creating a book.
    pub fn init(&mut self) {
        if self.library.project.is_empty() && self.library.others.is_empty() {
            self.library.project = "Sketchbook".into();
            self.library.group = "Personal".into();
        }
        self.normalize();
    }
    /// Unique project ids, folders for every group and parent, no stale collapse state.
    pub fn normalize(&mut self) {
        let l = &mut self.library;
        let highest = l
            .others
            .iter()
            .map(|p| p.id)
            .chain([l.id])
            .chain(l.trash.iter().flat_map(|t| t.pages.iter().map(|p| p.id).chain([t.id])))
            .max()
            .unwrap_or(0);
        let mut serial = l.serial.max(highest + 1).max(1);
        let mut seen = HashSet::new();
        let mut fresh = |id: &mut u64| {
            if *id == 0 || !seen.insert(*id) {
                *id = serial;
                seen.insert(serial);
                serial += 1;
            }
        };
        fresh(&mut l.id);
        for p in &mut l.others {
            fresh(&mut p.id)
        }
        for t in &mut l.trash {
            fresh(&mut t.id);
            for p in &mut t.pages {
                fresh(&mut p.id)
            }
        }
        l.serial = serial;
        let groups: Vec<String> = std::iter::once(l.group.clone())
            .chain(l.others.iter().map(|p| p.group.clone()))
            .chain(l.folders.clone())
            .collect();
        let mut folders = vec![];
        for f in l.folders.iter().chain(&groups) {
            ensure_path(&mut folders, f);
        }
        l.folders = folders;
        let known: HashSet<&String> = l.folders.iter().collect();
        l.closed.retain(|c| known.contains(c));
        l.closed.dedup();
        if !(0.15..=0.85).contains(&l.split) {
            l.split = 0.;
        }
    }
    fn serial(&mut self) -> u64 {
        let id = self.library.serial.max(1);
        self.library.serial = id + 1;
        id
    }
    /// Swaps the active board with `library.others[i]`.
    pub fn switch(&mut self, i: usize) {
        let other = &mut self.library.others[i];
        std::mem::swap(&mut self.items, &mut other.items);
        std::mem::swap(&mut self.links, &mut other.links);
        std::mem::swap(&mut self.folder, &mut other.folder);
        std::mem::swap(&mut self.library.group, &mut other.group);
        std::mem::swap(&mut self.library.project, &mut other.project);
        std::mem::swap(&mut self.library.id, &mut other.id);
        std::mem::swap(&mut self.library.edited, &mut other.edited);
        std::mem::swap(&mut self.library.order, &mut other.order);
    }
    /// Every project, the active one first.
    pub fn entries(&self) -> Vec<Entry> {
        let l = &self.library;
        let mut v = vec![Entry {
            id: l.id,
            name: l.project.clone(),
            group: l.group.clone(),
            edited: l.edited,
            order: l.order,
            index: None,
        }];
        v.extend(l.others.iter().enumerate().map(|(i, p)| Entry {
            id: p.id,
            name: p.project.clone(),
            group: p.group.clone(),
            edited: p.edited,
            order: p.order,
            index: Some(i),
        }));
        v
    }
    pub fn entry(&self, id: u64) -> Option<Entry> {
        self.entries().into_iter().find(|e| e.id == id)
    }
    /// Group, name and order of a project.
    fn meta(&mut self, id: u64) -> Option<(&mut String, &mut String, &mut i64)> {
        let l = &mut self.library;
        if l.id == id {
            return Some((&mut l.group, &mut l.project, &mut l.order));
        }
        l.others
            .iter_mut()
            .find(|p| p.id == id)
            .map(|p| (&mut p.group, &mut p.project, &mut p.order))
    }
    fn taken(&self, group: &str, name: &str, except: u64) -> bool {
        self.entries()
            .iter()
            .any(|e| e.id != except && e.group == group && same(&e.name, name))
    }
    pub fn unique_name(&self, group: &str, base: &str) -> String {
        let mut name = base.to_string();
        let mut n = 2;
        while self.taken(group, &name, 0) {
            name = format!("{base} {n}");
            n += 1;
        }
        name
    }
    fn folder_taken(&self, path: &str, except: &str) -> bool {
        self.library
            .folders
            .iter()
            .any(|f| f != except && parent(f) == parent(path) && same(leaf(f), leaf(path)))
    }
    /// Renumbers a folder's projects so `id` sits next to `anchor` (after it when the flag
    /// is set) or at the end.
    fn place(&mut self, id: u64, group: &str, anchor: Option<(u64, bool)>) {
        let mut list: Vec<Entry> = self
            .entries()
            .into_iter()
            .filter(|e| e.group == group && e.id != id)
            .collect();
        sort_entries(&mut list);
        let mut ids: Vec<u64> = list.iter().map(|e| e.id).collect();
        let at = anchor
            .and_then(|(a, after)| ids.iter().position(|&x| x == a).map(|p| p + usize::from(after)))
            .unwrap_or(ids.len());
        ids.insert(at, id);
        for (n, pid) in ids.into_iter().enumerate() {
            if let Some((_, _, order)) = self.meta(pid) {
                *order = n as i64;
            }
        }
    }
    pub fn add_folder(&mut self, parent_path: &str, name: &str) -> Result<String, String> {
        let name = check_name(name, true)?;
        let path = join(parent_path, &name);
        if self.folder_taken(&path, "") {
            return Err(format!("{} already has a folder named {name}", place_name(parent_path)));
        }
        ensure_path(&mut self.library.folders, &path);
        self.library.closed.retain(|c| !within(parent_path, c));
        Ok(path)
    }
    pub fn new_folder(&mut self, parent_path: &str) -> String {
        let mut n = 1;
        loop {
            let name = if n == 1 { "New folder".to_string() } else { format!("New folder {n}") };
            if let Ok(path) = self.add_folder(parent_path, &name) {
                return path;
            }
            n += 1;
        }
    }
    /// Rewrites a folder path prefix everywhere it is referenced.
    fn repath(&mut self, from: &str, to: &str) {
        let swap = |s: &mut String| {
            if within(s, from) {
                *s = format!("{to}{}", &s[from.len()..]);
            }
        };
        let l = &mut self.library;
        l.folders.iter_mut().for_each(swap);
        l.closed.iter_mut().for_each(swap);
        swap(&mut l.group);
        for p in &mut l.others {
            swap(&mut p.group)
        }
    }
    pub fn rename_folder(&mut self, path: &str, name: &str) -> Result<String, String> {
        let name = check_name(name, true)?;
        let new = join(parent(path), &name);
        if new == path {
            return Ok(new);
        }
        if self.folder_taken(&new, path) {
            return Err(format!("{} already has a folder named {name}", place_name(parent(path))));
        }
        self.repath(path, &new);
        Ok(new)
    }
    /// Moves a folder (with everything inside) into another folder, or to the top level.
    pub fn move_folder(&mut self, path: &str, into: &str) -> Result<String, String> {
        if within(into, path) {
            return Err("A folder can't move into itself".into());
        }
        if parent(path) == into {
            return Ok(path.to_string());
        }
        let new = join(into, leaf(path));
        if self.folder_taken(&new, path) {
            return Err(format!("{} already has a folder named {}", place_name(into), leaf(path)));
        }
        self.repath(path, &new);
        self.library.closed.retain(|c| !within(into, c));
        Ok(new)
    }
    pub fn rename_project(&mut self, id: u64, name: &str) -> Result<(), String> {
        let name = check_name(name, false)?;
        let group = self.entry(id).ok_or("Project not found")?.group;
        if self.taken(&group, &name, id) {
            return Err(format!("{} already has a project named {name}", place_name(&group)));
        }
        *self.meta(id).ok_or("Project not found")?.1 = name;
        Ok(())
    }
    /// Moves a project into `group`, next to `anchor` when given.
    pub fn move_project(&mut self, id: u64, group: &str, anchor: Option<(u64, bool)>) -> Result<(), String> {
        let e = self.entry(id).ok_or("Project not found")?;
        if !group.is_empty() && !self.library.folders.iter().any(|f| f == group) {
            return Err("That folder no longer exists".into());
        }
        if anchor.is_some_and(|(a, _)| a == id) {
            return Ok(());
        }
        if self.taken(group, &e.name, id) {
            return Err(format!("{} already has a project named {}", place_name(group), e.name));
        }
        *self.meta(id).unwrap().0 = group.to_string();
        self.place(id, group, anchor);
        self.library.closed.retain(|c| !within(group, c));
        Ok(())
    }
    /// Creates an empty project with its own working directory under `boards`.
    pub fn new_project(&mut self, group: &str, boards: &str) -> Result<u64, String> {
        let name = self.unique_name(group, "Untitled");
        let dir = format!("{boards}/board-{}", self.next);
        self.next += 1;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let id = self.serial();
        ensure_path(&mut self.library.folders, group);
        self.library.others.push(Page {
            id,
            group: group.to_string(),
            project: name,
            folder: dir,
            edited: storage::now(),
            ..Default::default()
        });
        self.place(id, group, None);
        Ok(id)
    }
    /// Copies a project with fresh item ids and its own image files, right after the original.
    pub fn duplicate(&mut self, id: u64, images: &Path) -> Result<u64, String> {
        let e = self.entry(id).ok_or("Project not found")?;
        let (items, links, folder) = match e.index {
            None => (self.items.clone(), self.links.clone(), self.folder.clone()),
            Some(i) => {
                let p = &self.library.others[i];
                (p.items.clone(), p.links.clone(), p.folder.clone())
            }
        };
        let mut map = HashMap::new();
        let mut copies = vec![];
        for mut o in items {
            let mut new = self.next;
            while images.join(format!("{new}.png")).exists() {
                new += 1;
            }
            self.next = new + 1;
            if o.kind == IMAGE {
                let src = images.join(format!("{}.png", o.id));
                if src.exists() {
                    fs::copy(&src, images.join(format!("{new}.png"))).map_err(|e| format!("Couldn't copy an image: {e}"))?;
                }
            }
            map.insert(o.id, new);
            o.id = new;
            copies.push(o);
        }
        let links = links
            .iter()
            .filter_map(|(a, b)| Some((*map.get(a)?, *map.get(b)?)))
            .collect();
        let name = self.unique_name(&e.group, &format!("{} copy", e.name));
        let pid = self.serial();
        self.library.others.push(Page {
            id: pid,
            group: e.group.clone(),
            project: name,
            items: copies,
            links,
            folder,
            edited: storage::now(),
            order: 0,
        });
        self.place(pid, &e.group, Some((id, true)));
        Ok(pid)
    }
    /// Moves an inactive project to the trash. Returns its terminal item ids so their
    /// sessions can be stopped.
    pub fn trash_project(&mut self, id: u64) -> Result<Vec<u64>, String> {
        if self.library.id == id {
            return Err("Open another project before deleting this one".into());
        }
        let i = self
            .library
            .others
            .iter()
            .position(|p| p.id == id)
            .ok_or("Project not found")?;
        let page = self.library.others.remove(i);
        let terms = page.items.iter().filter(|o| o.kind < SKETCH).map(|o| o.id).collect();
        let tid = self.serial();
        self.library.trash.push(Trashed {
            id: tid,
            when: storage::now(),
            pages: vec![page],
            ..Default::default()
        });
        Ok(terms)
    }
    /// Moves a folder, its subfolders and their projects to the trash as one entry.
    pub fn trash_folder(&mut self, path: &str) -> Result<Vec<u64>, String> {
        if path.is_empty() || !self.library.folders.iter().any(|f| f == path) {
            return Err("Folder not found".into());
        }
        if within(&self.library.group, path) {
            return Err("Open a project outside this folder first".into());
        }
        let l = &mut self.library;
        let folders: Vec<String> = l.folders.iter().filter(|f| within(f, path)).cloned().collect();
        l.folders.retain(|f| !within(f, path));
        l.closed.retain(|f| !within(f, path));
        let (pages, keep): (Vec<Page>, Vec<Page>) =
            std::mem::take(&mut l.others).into_iter().partition(|p| within(&p.group, path));
        l.others = keep;
        let terms = pages
            .iter()
            .flat_map(|p| p.items.iter())
            .filter(|o| o.kind < SKETCH)
            .map(|o| o.id)
            .collect();
        let tid = self.serial();
        self.library.trash.push(Trashed {
            id: tid,
            when: storage::now(),
            folder: path.to_string(),
            folders,
            pages,
        });
        Ok(terms)
    }
    /// Puts a trash entry back where it was, recreating missing folders. Names that are
    /// taken in the meantime get a "(restored)" suffix.
    pub fn restore(&mut self, tid: u64) -> Result<String, String> {
        let i = self
            .library
            .trash
            .iter()
            .position(|t| t.id == tid)
            .ok_or("Already restored")?;
        let t = self.library.trash.remove(i);
        for f in &t.folders {
            ensure_path(&mut self.library.folders, f);
        }
        let mut names = vec![];
        for mut p in t.pages {
            ensure_path(&mut self.library.folders, &p.group);
            let base = p.project.clone();
            let mut n = 1;
            while self.taken(&p.group, &p.project, p.id) {
                p.project = if n == 1 { format!("{base} (restored)") } else { format!("{base} (restored {n})") };
                n += 1;
            }
            let (id, group) = (p.id, p.group.clone());
            names.push(p.project.clone());
            self.library.others.push(p);
            self.place(id, &group, None);
        }
        Ok(if t.folder.is_empty() {
            format!("Restored {}", names.join(", "))
        } else {
            format!("Restored folder {} · {} projects", leaf(&t.folder), names.len())
        })
    }
    /// Removes a trash entry for good. Image files stay on disk.
    pub fn purge(&mut self, tid: u64) -> Option<Trashed> {
        let i = self.library.trash.iter().position(|t| t.id == tid)?;
        Some(self.library.trash.remove(i))
    }
    /// Imports a `.folio` bundle as a new project in `group`.
    pub fn import_bundle(&mut self, bytes: &[u8], group: &str, images: &Path, boards: &str) -> Result<u64, String> {
        let dir = format!("{boards}/board-{}", self.next);
        let mut next = self.next + 1;
        let board = export::unpack(bytes, images, &mut next, &dir)?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        self.next = next;
        let base = check_name(&board.name, false).unwrap_or_else(|_| "Imported board".into());
        let name = self.unique_name(group, &base);
        let id = self.serial();
        ensure_path(&mut self.library.folders, group);
        self.library.others.push(Page {
            id,
            group: group.to_string(),
            project: name,
            items: board.items,
            links: board.links,
            folder: dir,
            edited: storage::now(),
            order: 0,
        });
        self.place(id, group, None);
        Ok(id)
    }
    /// Name, items and links of any project.
    pub fn board(&self, id: u64) -> Option<(String, Vec<Item>, Vec<(u64, u64)>)> {
        let e = self.entry(id)?;
        Some(match e.index {
            None => (e.name, self.items.clone(), self.links.clone()),
            Some(i) => {
                let p = &self.library.others[i];
                (e.name, p.items.clone(), p.links.clone())
            }
        })
    }
}

fn sort_entries(v: &mut [Entry]) {
    v.sort_by(|a, b| {
        a.order
            .cmp(&b.order)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then(a.id.cmp(&b.id))
    });
}

/// Something in the sidebar that can be selected, renamed, or carry a menu.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Target {
    Project(u64),
    Folder(String),
    Trash(u64),
    /// Fixed controls, recorded for menu anchoring and tests.
    Ui(&'static str),
}

/// Drag-and-drop payload for sidebar rows.
#[derive(Clone, PartialEq, Debug)]
enum Drag {
    Project(u64),
    Folder(String),
}

struct Rename {
    target: Target,
    text: String,
    fresh: bool,
}

#[derive(Clone)]
struct Menu {
    target: Target,
    /// Top-left corner; `None` anchors under the target's row.
    at: Option<Pos2>,
    confirm: bool,
    serial: u64,
    born: bool,
}

/// Item type groups for the "On canvas" filter.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Agent,
    Note,
    Sketch,
    Image,
    Other,
}
impl Kind {
    pub fn of(kind: usize) -> Self {
        match kind {
            k if k < SKETCH => Kind::Agent,
            SKETCH => Kind::Sketch,
            NOTE => Kind::Note,
            IMAGE => Kind::Image,
            _ => Kind::Other,
        }
    }
    pub fn glyph(self) -> &'static str {
        match self {
            Kind::Agent => "square-terminal",
            Kind::Note => "sticky-note",
            Kind::Sketch => "notebook-pen",
            Kind::Image => "image",
            Kind::Other => "shapes",
        }
    }
    fn plural(self) -> &'static str {
        match self {
            Kind::Agent => "Agents and terminals",
            Kind::Note => "Notes",
            Kind::Sketch => "Sketches",
            Kind::Image => "Images",
            Kind::Other => "Other items",
        }
    }
}

/// Title shown on an item's header, safe for item kinds this module doesn't know.
pub fn heading(o: &Item) -> String {
    if o.kind < SKETCH {
        return o.name().to_string();
    }
    if !o.label.is_empty() {
        return o.label.clone();
    }
    match Kind::of(o.kind) {
        Kind::Sketch => "Sketch",
        Kind::Note => "Note",
        Kind::Image => "Image",
        _ if (RECT..=DRAWING).contains(&o.kind) => o.name(),
        _ => "Item",
    }
    .into()
}
/// One-line caption for lists: a note's first line, an image's file name, else the heading.
pub fn title(o: &Item) -> String {
    let first = o.body.lines().next().unwrap_or_default().trim();
    let text = match Kind::of(o.kind) {
        Kind::Note | Kind::Image | Kind::Other if o.label.is_empty() => first,
        _ => "",
    };
    if !text.is_empty() {
        text.to_string()
    } else {
        heading(o)
    }
}

/// Sidebar and preview state that is not saved.
#[derive(Default)]
pub struct Browser {
    pub images: HashMap<u64, TextureHandle>,
    pub screens: HashMap<u64, String>,
    /// Text of the create dialog.
    pub edit: String,
    /// Folder the create dialog adds to.
    pub group: String,
    /// The library changed without a board edit (rename, move, collapse...).
    pub touched: bool,
    pub store: storage::Store,
    pub query: String,
    hit: usize,
    /// Results of the current search, best first.
    pub hits: Vec<u64>,
    find: bool,
    rename: Option<Rename>,
    menu: Option<Menu>,
    menus: u64,
    pub selected: Option<Target>,
    pub filter: Option<Kind>,
    pub trash_open: bool,
    /// Screen rects of rows and controls drawn this frame.
    pub rects: HashMap<Target, Rect>,
    /// The `export` capture mode writes its PNG once frames are running.
    capture_export: bool,
    /// A row to scroll into view when it is next drawn (the opened project, a rename).
    reveal: Option<Target>,
    /// The tree has been drawn once (the active project is revealed on the first draw).
    shown: bool,
    reveal_frames: u8,
}

impl Browser {
    /// A row or library context menu is open.
    pub(crate) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }
    /// Closes an open context menu (Escape closes the topmost layer only, see ux.rs).
    /// Returns whether one was open.
    pub(crate) fn close_menu(&mut self) -> bool {
        self.menu.take().is_some()
    }
    /// A project or folder name is being edited in place.
    #[cfg(test)]
    pub(crate) fn renaming(&self) -> bool {
        self.rename.is_some()
    }
}

#[cfg(test)]
impl App {
    pub(crate) fn lib_query(&self) -> &str {
        &self.lib.query
    }
}

/// Library commands offered by the palette (palette.rs), run through the sidebar's actions.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum LibCmd {
    Find,
    Rename,
    ExportPng,
    ExportBundle,
    Import,
    Trash,
    ShowTrash,
}
impl App {
    /// Runs a palette library command on the active project. Commands that work in the
    /// sidebar (find, rename, trash) show the library first.
    pub(crate) fn library_cmd(&mut self, cmd: LibCmd, ctx: &Context, r: Rect) {
        let id = self.data.library.id;
        if matches!(cmd, LibCmd::Find | LibCmd::Rename | LibCmd::Trash | LibCmd::ShowTrash) && self.data.library.hidden {
            self.data.library.hidden = false;
            self.lib.touched = true;
            self.fit(r);
        }
        match cmd {
            LibCmd::Find => self.lib.find = true,
            LibCmd::Rename => self.apply(Action::Rename(Target::Project(id)), ctx, r),
            LibCmd::ExportPng => self.apply(Action::ExportPng(id), ctx, r),
            LibCmd::ExportBundle => self.apply(Action::ExportBundle(id), ctx, r),
            LibCmd::Import => self.apply(Action::Import(String::new()), ctx, r),
            LibCmd::ShowTrash => {
                self.lib.trash_open = true;
                self.lib.reveal = Some(Target::Ui("trash"));
                self.lib.reveal_frames = 30;
            }
            LibCmd::Trash => {
                // The same confirmation card as the row menu, under the project's row when it
                // is visible, else under the search box.
                let at = match self.lib.rects.get(&Target::Project(id)) {
                    Some(_) => None,
                    None => Some(self.lib.rects.get(&Target::Ui("search")).map_or(pos2(16., TOP + 84.), |s| s.left_bottom() + vec2(0., 6.))),
                };
                self.lib.menus += 1;
                self.lib.menu = Some(Menu { target: Target::Project(id), at, confirm: true, serial: self.lib.menus, born: false });
            }
        }
    }
}

enum Action {
    Open(u64),
    Toggle(String),
    Select(Target),
    Rename(Target),
    Commit(Target, String, bool),
    CancelRename,
    Menu(Target, Option<Pos2>),
    NewProject(String),
    NewFolder(String),
    MoveProject(u64, String, Option<(u64, bool)>),
    MoveFolder(String, String),
    Duplicate(u64),
    ExportPng(u64),
    ExportSelection,
    ExportBundle(u64),
    Import(String),
    Trash(Target),
    Restore(u64),
    Purge(u64),
    Side,
    Fold(bool),
    Jump(u64),
    Review(u64),
    Pick,
    Paste,
    Filter(Option<Kind>),
}

const ROW: f32 = 30.;
const INDENT: f32 = 14.;
const TOP: f32 = 58.;
/// Collapse and menu animation time.
const EASE: f32 = 0.16;

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
/// Single-line galley cut with an ellipsis at `max` points.
fn line(ui: &Ui, s: &str, font: FontId, color: Color32, max: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(s.to_owned(), TextFormat::simple(font, color));
    job.wrap = TextWrapping {
        max_width: max.max(10.),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.fonts(|f| f.layout_job(job))
}
fn put(p: &Painter, g: Arc<Galley>, left: f32, cy: f32) -> f32 {
    let w = g.size().x;
    p.galley(pos2(left, cy - g.size().y / 2.), g, t().ink);
    w
}
/// Chevron that rotates from right (0) to down (1).
fn chevron(p: &Painter, c: Pos2, t: f32, col: Color32) {
    let a = t * std::f32::consts::FRAC_PI_2;
    let (s, k) = a.sin_cos();
    let pts = [vec2(-1.7, -3.8), vec2(2.1, 0.), vec2(-1.7, 3.8)]
        .map(|v| c + vec2(v.x * k - v.y * s, v.x * s + v.y * k))
        .to_vec();
    p.add(Shape::line(pts, Stroke::new(1.5_f32, col)));
}
/// Soft fades where a list continues above or below its visible part.
fn edges<R>(ui: &Ui, out: &eframe::egui::scroll_area::ScrollAreaOutput<R>) {
    let r = out.inner_rect;
    let off = out.state.offset.y;
    let card = t().surface;
    let fade = |band: Rect, top: bool| {
        let (a, b) = if top { (card, Color32::TRANSPARENT) } else { (Color32::TRANSPARENT, card) };
        let mut m = eframe::egui::Mesh::default();
        m.colored_vertex(band.left_top(), a);
        m.colored_vertex(band.right_top(), a);
        m.colored_vertex(band.right_bottom(), b);
        m.colored_vertex(band.left_bottom(), b);
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        ui.painter().add(m);
    };
    let k = (off / 18.).clamp(0., 1.);
    if k > 0. {
        fade(Rect::from_min_size(r.min, vec2(r.width() - 8., 18. * k)), true);
    }
    let rest = out.content_size.y - off - r.height();
    let k = (rest / 18.).clamp(0., 1.);
    if k > 0. {
        let h = 18. * k;
        fade(Rect::from_min_max(pos2(r.left(), r.bottom() - h), pos2(r.right() - 8., r.bottom())), false);
    }
}
/// Live-session pill: a green dot and a count, right-aligned at `right`.
fn badge(p: &Painter, right: f32, cy: f32, n: usize) -> Rect {
    let th = t();
    let g = p.layout_no_wrap(n.to_string(), bold(10.5), th.accent);
    let r = Rect::from_min_max(pos2(right - g.size().x - 17., cy - 8.), pos2(right, cy + 8.));
    // A tint of the accent reads on plain, hovered and active rows alike.
    p.rect_filled(r, 8, fade(th.accent, 0.12));
    p.circle_filled(pos2(r.left() + 6.5, cy), 2.6, th.accent);
    p.galley(pos2(r.left() + 11.5, cy - g.size().y / 2.), g, th.accent);
    r
}
/// Action button on a sidebar row. Its id is stable so keyboard focus can rest on it.
fn row_btn(ui: &mut Ui, r: Rect, ic: &str, tip: &str, target: &Target, slot: u8, on: bool) -> bool {
    Btn::icon(ic)
        .tip(tip)
        .tone(if on { Tone::Soft } else { Tone::Ghost })
        .radius(9)
        .id(("row-act", target, slot))
        .show(ui, r)
        .clicked()
}
/// One of the row's action buttons has keyboard focus (keep them visible).
fn row_focus(ui: &Ui, target: &Target) -> bool {
    let focused = ui.memory(|m| m.focused());
    focused.is_some_and(|f| (0..2u8).any(|s| f == ui.id().with(Id::new(("row-act", target, s)))))
}
/// Hover, press, selection and keyboard-focus feedback for a sidebar row.
fn row_bg(ui: &Ui, rect: Rect, resp: &Response, active: bool, selected: bool) {
    let th = t();
    let ctx = ui.ctx();
    let over = ui.rect_contains_pointer(rect) && !DragAndDrop::has_any_payload(ctx);
    let hover = motion::fade(ctx, resp.id.with("hover"), over, 0.1);
    let press = motion::fade(ctx, resp.id.with("press"), resp.is_pointer_button_down_on(), 0.06);
    let p = ui.painter();
    let r = rect.shrink2(vec2(3., 1.));
    if active {
        p.rect_filled(r, 7, th.accent_soft);
    } else if selected {
        p.rect_filled(r, 7, fade(th.hover, 0.7));
    }
    if hover > 0. {
        let base = if active { th.tint_hover } else { th.hover };
        p.rect_filled(r, 7, fade(base, hover));
    }
    if press > 0. {
        p.rect_filled(r, 7, fade(th.tint_press, press));
    }
    if resp.has_focus() {
        focus_ring_inside(p, r, 7);
    }
}
/// Scores a search against a name: contiguous matches beat scattered ones, earlier and
/// word-start matches beat later ones. Returns the score and matched char positions.
fn score(name: &str, query: &str) -> Option<(i32, Vec<usize>)> {
    let low = |s: &str| -> Vec<char> { s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect() };
    let n = low(name);
    let q = low(query.trim());
    if q.is_empty() {
        return None;
    }
    if q.len() <= n.len() {
        for start in 0..=n.len() - q.len() {
            if n[start..start + q.len()] == q[..] {
                let word = start == 0 || !n[start - 1].is_alphanumeric();
                let s = 1000 - start as i32 * 4 + if start == 0 { 400 } else if word { 200 } else { 0 };
                return Some((s, (start..start + q.len()).collect()));
            }
        }
    }
    let mut at = vec![];
    let mut i = 0;
    for c in &q {
        while i < n.len() && n[i] != *c {
            i += 1;
        }
        if i == n.len() {
            return None;
        }
        at.push(i);
        i += 1;
    }
    let spread = at.last().unwrap() - at[0];
    Some((300 - spread as i32 * 6 - at[0] as i32 * 2, at))
}

/// Per-frame snapshot of the tree for drawing.
struct Tree {
    kids: HashMap<String, Vec<String>>,
    projects: HashMap<String, Vec<Entry>>,
    total: HashMap<String, usize>,
    live: HashMap<u64, usize>,
    closed: HashSet<String>,
    active: u64,
    now: u64,
    drag: Option<Drag>,
}
impl Tree {
    fn subfolders(&self, path: &str) -> &[String] {
        self.kids.get(path).map(Vec::as_slice).unwrap_or(&[])
    }
    fn projects(&self, path: &str) -> &[Entry] {
        self.projects.get(path).map(Vec::as_slice).unwrap_or(&[])
    }
    fn fold(&self, ctx: &Context, f: &str) -> f32 {
        ctx.animate_bool_with_time_and_easing(Id::new(("fold", f)), !self.closed.contains(f), EASE, easing::cubic_out)
    }
    /// Height of a folder's children at their current animation state.
    fn height(&self, ctx: &Context, path: &str) -> f32 {
        let mut h = self.projects(path).len() as f32 * ROW;
        for f in self.subfolders(path) {
            h += ROW + self.fold(ctx, f) * self.height(ctx, f);
        }
        h
    }
}

impl App {
    pub fn viewport(&self, r: Rect) -> Rect {
        if self.data.library.hidden {
            return r;
        }
        let mut out = r;
        let width = (r.width() * 0.255).clamp(222., 272.);
        if self.data.library.right {
            out.max.x -= width;
        } else {
            out.min.x += width;
        }
        out
    }
    fn images_dir() -> PathBuf {
        Path::new(crate::terminal::root()).join("data/images")
    }
    fn boards_dir() -> String {
        format!("{}/data/Projects", crate::terminal::root())
    }
    /// Live terminal sessions per project.
    fn live(&self) -> HashMap<u64, usize> {
        let alive = |items: &[Item]| {
            items
                .iter()
                .filter(|o| o.kind < SKETCH && self.terms.get(&o.id).is_some_and(|t| !t.ended))
                .count()
        };
        let l = &self.data.library;
        std::iter::once((l.id, alive(&self.data.items)))
            .chain(l.others.iter().map(|p| (p.id, alive(&p.items))))
            .filter(|(_, n)| *n > 0)
            .collect()
    }
    fn tree(&self, ctx: &Context) -> Tree {
        let l = &self.data.library;
        let mut kids: HashMap<String, Vec<String>> = HashMap::new();
        for f in &l.folders {
            kids.entry(parent(f).to_string()).or_default().push(f.clone());
        }
        for v in kids.values_mut() {
            v.sort_by_cached_key(|f| leaf(f).to_lowercase());
        }
        let mut projects: HashMap<String, Vec<Entry>> = HashMap::new();
        for e in self.data.entries() {
            projects.entry(e.group.clone()).or_default().push(e);
        }
        let mut total = HashMap::new();
        for (g, v) in projects.iter_mut() {
            sort_entries(v);
            let mut p = g.as_str();
            while !p.is_empty() {
                *total.entry(p.to_string()).or_insert(0) += v.len();
                p = parent(p);
            }
        }
        Tree {
            kids,
            projects,
            total,
            live: self.live(),
            closed: l.closed.iter().cloned().collect(),
            active: l.id,
            now: storage::now(),
            drag: DragAndDrop::payload::<Drag>(ctx).map(|d| (*d).clone()),
        }
    }
    /// Opens a project by id. Running terminals of the previous project keep running.
    pub fn open(&mut self, id: u64, ctx: &Context) {
        let Some(i) = self.data.library.others.iter().position(|p| p.id == id) else {
            return;
        };
        // Pending board edits belong to the project being left.
        if self.dirty {
            self.dirty = false;
            self.data.library.edited = storage::now();
            self.lib.touched = true;
        }
        self.data.switch(i);
        self.reset();
        self.dialog = None;
        self.history = None;
        self.lib.touched = true;
        let g = self.data.library.group.clone();
        self.data.library.closed.retain(|c| !within(&g, c));
        self.lib.reveal = Some(Target::Project(id));
        self.lib.reveal_frames = 30;
        self.load_images(ctx);
        self.fit(ctx.screen_rect());
    }
    /// Kept for the create dialog: adds a folder or a project named `lib.edit`.
    pub fn create(&mut self, folder: bool, ctx: &Context) -> Result<(), String> {
        let name = self.lib.edit.clone();
        if folder {
            self.lib.group = self.data.add_folder("", &name)?;
            self.lib.edit.clear();
            self.lib.touched = true;
            self.dialog = Some(Dialog::Create(false));
            self.notice.clear();
        } else {
            let group = self.lib.group.clone();
            let id = self.data.new_project(&group, &Self::boards_dir())?;
            if let Err(e) = self.data.rename_project(id, &name) {
                self.data.library.others.retain(|p| p.id != id);
                return Err(e);
            }
            self.open(id, ctx);
        }
        Ok(())
    }
    pub fn jump(&mut self, id: u64, screen: Rect) {
        if self.tool == 2 {
            self.choose_link(id);
            return;
        }
        if self.data.items.iter().any(|o| o.id == id && o.kind == FRAME) {
            self.reset();
            return self.go_frame(id, screen);
        }
        self.reset();
        self.focus = Some(id);
        let area = self.viewport(screen);
        let index = self.data.items.iter().position(|v| v.id == id).unwrap();
        let o = self.data.items.remove(index);
        self.z = ((area.width() - 80.) / o.w)
            .min((area.height() - 195.) / o.h)
            .clamp(0.28, 1.25);
        self.pan = -vec2(o.x + o.w / 2., o.y + o.h / 2.) * self.z;
        self.data.items.push(o);
    }
    fn start_rename(&mut self, target: Target) {
        let text = match &target {
            Target::Project(id) => self.data.entry(*id).map(|e| e.name),
            Target::Folder(f) => Some(leaf(f).to_string()),
            _ => None,
        };
        let Some(text) = text else { return };
        if let Target::Project(id) = &target {
            if let Some(e) = self.data.entry(*id) {
                let g = e.group;
                self.data.library.closed.retain(|c| !within(&g, c));
            }
        }
        if let Target::Folder(f) = &target {
            let up = parent(f).to_string();
            self.data.library.closed.retain(|c| !within(&up, c));
        }
        self.lib.reveal = Some(target.clone());
        self.lib.reveal_frames = 30;
        self.lib.menu = None;
        self.lib.selected = Some(target.clone());
        // Typing must not reach a focused terminal.
        self.focus = None;
        self.lib.rename = Some(Rename { target, text, fresh: true });
    }
    /// Leaves the active project when it is about to go away: opens the most recently
    /// edited project that `gone` does not cover, or a new empty one.
    fn leave(&mut self, gone: impl Fn(&Entry) -> bool, ctx: &Context) -> Result<(), String> {
        let next = self
            .data
            .entries()
            .into_iter()
            .filter(|e| e.index.is_some() && !gone(e))
            .max_by_key(|e| (e.edited, e.id))
            .map(|e| e.id);
        let id = match next {
            Some(id) => id,
            None => self.data.new_project("", &Self::boards_dir())?,
        };
        self.open(id, ctx);
        Ok(())
    }
    fn trash(&mut self, target: Target, ctx: &Context) {
        let result = match target {
            Target::Project(id) => {
                let name = self.data.entry(id).map(|e| e.name).unwrap_or_default();
                (if id == self.data.library.id { self.leave(|e| e.id == id, ctx) } else { Ok(()) })
                    .and_then(|_| self.data.trash_project(id))
                    .map(|t| (t, name))
            }
            Target::Folder(f) => {
                let inside = within(&self.data.library.group, &f);
                (if inside { self.leave(|e| within(&e.group, &f), ctx) } else { Ok(()) })
                    .and_then(|_| self.data.trash_folder(&f))
                    .map(|t| (t, leaf(&f).to_string()))
            }
            _ => return,
        };
        match result {
            Ok((terms, name)) => {
                for id in terms {
                    self.terms.remove(&id);
                }
                self.notice = format!("Moved {name} to Trash · restore it from the bottom of the list");
                self.lib.touched = true;
                self.lib.selected = None;
            }
            Err(e) => self.notice = e,
        }
    }
    fn export_png(&mut self, id: u64, ctx: &Context) {
        let Some((name, items, links)) = self.data.board(id) else { return };
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export board as PNG")
            .set_file_name(format!("{}.png", export::file_stem(&name)))
            .add_filter("PNG image", &["png"])
            .save_file()
        else {
            return;
        };
        let screens = self.screens(&items);
        self.notice = match export::png(ctx, &items, &links, &Self::images_dir(), &screens)
            .and_then(|bytes| fs::write(&path, bytes).map_err(|e| e.to_string()))
        {
            Ok(()) => format!("Exported {}", path.file_name().unwrap_or_default().to_string_lossy()),
            Err(e) => format!("Export failed: {e}"),
        };
    }
    /// Visible text of each live terminal among `items`.
    pub fn screens(&self, items: &[Item]) -> HashMap<u64, String> {
        items
            .iter()
            .filter(|o| o.kind < SKETCH)
            .filter_map(|o| Some((o.id, self.terms.get(&o.id)?.visible_text())))
            .collect()
    }
    fn export_bundle(&mut self, id: u64) {
        let Some((name, items, links)) = self.data.board(id) else { return };
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export a portable .folio bundle")
            .set_file_name(format!("{}.folio", export::file_stem(&name)))
            .add_filter("Folio bundle", &["folio"])
            .save_file()
        else {
            return;
        };
        self.notice = match export::pack(&name, &items, &links, &Self::images_dir())
            .and_then(|(bytes, missing)| {
                fs::write(&path, bytes).map_err(|e| e.to_string())?;
                Ok(missing)
            }) {
            Ok(0) => format!("Exported {}", path.file_name().unwrap_or_default().to_string_lossy()),
            Ok(n) => format!("Exported · {n} missing image{} skipped", if n == 1 { "" } else { "s" }),
            Err(e) => format!("Export failed: {e}"),
        };
    }
    fn import_bundle(&mut self, group: String, ctx: &Context) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import a .folio bundle")
            .add_filter("Folio bundle", &["folio"])
            .pick_file()
        else {
            return;
        };
        match self.import_file(&path, &group) {
            Ok(id) => {
                self.open(id, ctx);
                self.notice = format!("Imported {}", self.data.library.project);
            }
            Err(e) => self.notice = format!("Import failed: {e}"),
        }
    }
    /// Imports a bundle the user picked as a new project in `group`.
    pub fn import_file(&mut self, path: &Path, group: &str) -> Result<u64, String> {
        let size = fs::metadata(path).map_err(|e| e.to_string())?.len();
        if size > 512 * 1024 * 1024 {
            return Err("Bundle is larger than 512 MB".into());
        }
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let id = self.data.import_bundle(&bytes, group, &Self::images_dir(), &Self::boards_dir())?;
        self.lib.touched = true;
        Ok(id)
    }
    fn apply(&mut self, a: Action, ctx: &Context, r: Rect) {
        match a {
            Action::Open(id) => self.open(id, ctx),
            Action::Toggle(f) => {
                let closed = &mut self.data.library.closed;
                if let Some(i) = closed.iter().position(|c| *c == f) {
                    closed.remove(i);
                } else {
                    closed.push(f);
                }
                self.lib.touched = true;
            }
            Action::Select(t) => self.lib.selected = Some(t),
            Action::Rename(t) => self.start_rename(t),
            Action::Commit(t, text, enter) => {
                let result = match &t {
                    Target::Project(id) => self.data.rename_project(*id, &text).map(|_| t.clone()),
                    Target::Folder(f) => self.data.rename_folder(f, &text).map(Target::Folder),
                    _ => Ok(t.clone()),
                };
                match result {
                    Ok(t) => {
                        self.lib.rename = None;
                        self.lib.selected = Some(t);
                        self.lib.touched = true;
                    }
                    Err(e) => {
                        self.notice = e;
                        // Enter keeps the field open to fix the name; clicking away gives up.
                        match self.lib.rename.as_mut() {
                            Some(r) if enter => r.fresh = true,
                            _ => self.lib.rename = None,
                        }
                    }
                }
            }
            Action::CancelRename => self.lib.rename = None,
            Action::Menu(target, at) => {
                self.lib.menus += 1;
                self.lib.menu = Some(Menu { target, at, confirm: false, serial: self.lib.menus, born: false });
            }
            Action::NewProject(group) => match self.data.new_project(&group, &Self::boards_dir()) {
                Ok(id) => {
                    self.open(id, ctx);
                    self.start_rename(Target::Project(id));
                }
                Err(e) => self.notice = e,
            },
            Action::NewFolder(at) => {
                let path = self.data.new_folder(&at);
                self.lib.touched = true;
                self.start_rename(Target::Folder(path));
            }
            Action::MoveProject(id, group, anchor) => match self.data.move_project(id, &group, anchor) {
                Ok(()) => self.lib.touched = true,
                Err(e) => self.notice = e,
            },
            Action::MoveFolder(path, into) => match self.data.move_folder(&path, &into) {
                Ok(new) => {
                    self.lib.touched = true;
                    self.lib.selected = Some(Target::Folder(new));
                }
                Err(e) => self.notice = e,
            },
            Action::Duplicate(id) => match self.data.duplicate(id, &Self::images_dir()) {
                Ok(new) => {
                    self.lib.touched = true;
                    self.notice = format!("Created {}", self.data.entry(new).map(|e| e.name).unwrap_or_default());
                }
                Err(e) => self.notice = e,
            },
            Action::ExportPng(id) => self.export_png(id, ctx),
            Action::ExportSelection => self.export_selection(ctx),
            Action::ExportBundle(id) => self.export_bundle(id),
            Action::Import(group) => self.import_bundle(group, ctx),
            Action::Trash(t) => self.trash(t, ctx),
            Action::Restore(tid) => match self.data.restore(tid) {
                Ok(msg) => {
                    self.notice = msg;
                    self.lib.touched = true;
                }
                Err(e) => self.notice = e,
            },
            Action::Purge(tid) => {
                if let Some(t) = self.data.purge(tid) {
                    self.notice = format!("Deleted {} for good", t.name());
                    self.lib.touched = true;
                }
            }
            Action::Side => {
                self.data.library.right = !self.data.library.right;
                self.lib.touched = true;
            }
            Action::Fold(all) => {
                self.data.library.closed = if all { self.data.library.folders.clone() } else { vec![] };
                self.lib.touched = true;
            }
            Action::Jump(id) => self.jump(id, r),
            Action::Review(id) => self.review(id),
            Action::Pick => self.pick(ctx),
            Action::Paste => self.paste_image(ctx, true),
            Action::Filter(k) => self.lib.filter = k,
        }
    }
    pub fn sidebar(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let right = self.data.library.right;
        let th = t();
        ux::zone(ctx, ux::Zone::TopBar);
        let hidden = self.data.library.hidden;
        let toggle = Btn::icon(if right { "panel-right" } else { "panel-left" })
            .tip(if hidden { "Show library" } else { "Hide library" })
            .hint("Projects, folders and what is on this board")
            .key("Ctrl+B")
            .radius(12)
            .show(ui, rr(278., 12., 34., 34.));
        ux::zone(ctx, ux::Zone::Sidebar);
        if toggle.clicked() {
            self.data.library.hidden = !self.data.library.hidden;
            self.lib.touched = true;
            self.lib.menu = None;
            self.fit(r);
            return;
        }
        self.lib.rects.clear();
        if self.lib.capture_export && self.frames >= 90 {
            self.lib.capture_export = false;
            self.capture_export(ctx);
        }
        if self.data.library.hidden {
            self.lib.menu = None;
            return;
        }
        let v = self.viewport(r);
        let w = r.width() - v.width();
        let x = if right { v.right() } else { 0. };
        let side = rr(x, TOP, w, r.height() - TOP);
        let p = ui.painter().clone();
        p.rect_filled(side, 0, th.surface);
        let cut = if right { x } else { x + w };
        p.line_segment([pos2(cut, TOP), pos2(cut, r.bottom())], (1., th.line));
        let pointer = ctx.pointer_latest_pos();
        if ctx.input(|i| i.pointer.any_pressed()) && pointer.is_some_and(|p| !side.contains(p)) {
            self.lib.selected = None;
        }
        let mut act = vec![];
        let tree = self.tree(ctx);
        self.keys(ctx, &mut act);
        // Header: title, count and actions.
        let count = tree.projects.values().map(Vec::len).sum::<usize>();
        let tw = put(&p, line(ui, "Projects", bold(15.), th.ink, 120.), x + 16., TOP + 22.);
        put(&p, line(ui, &count.to_string(), FontId::proportional(12.5), th.muted, 40.), x + 22. + tw, TOP + 22.5);
        let b = |i: f32| rr(x + w - 12. - 30. * i, TOP + 8., 28., 28.);
        if btn(ui, b(3.), "folder-plus", "", "New folder", false) {
            act.push(Action::NewFolder(String::new()));
        }
        let group = self.data.library.group.clone();
        if btn(ui, b(2.), "plus", "", &format!("New project in {}", place_name(&group)), false) {
            act.push(Action::NewProject(group));
        }
        let more = b(1.);
        self.lib.rects.insert(Target::Ui("more"), more);
        let on = self.menu_on(&Target::Ui("more"));
        if Btn::icon("ellipsis")
            .tip("Library options")
            .hint("Side, folders, trash")
            .tone(if on { Tone::Soft } else { Tone::Ghost })
            .radius(9)
            .show(ui, more)
            .clicked()
        {
            act.push(Action::Menu(Target::Ui("more"), Some(pos2(more.right() - 220., more.bottom() + 4.))));
        }
        // The header also takes drops to the top level, so it stays reachable in long trees.
        let head = rr(x + 8., TOP + 6., w - 16. - 30. * 3., 32.);
        let resp = ui.interact(head, Id::new("library-root-head"), Sense::hover());
        self.root_drop(ui, &resp, head, "root-head", &mut act);
        self.search_box(ui, rr(x + 12., TOP + 44., w - 24., 32.), &mut act);
        // Tree and canvas items share the height; the divider between them can be dragged.
        let lo = TOP + 84.;
        let avail = r.bottom() - lo;
        let share = if self.data.library.split > 0. { self.data.library.split } else { 0.56 };
        let split = (lo + avail * share).clamp(lo + 96., (r.bottom() - 190.).max(lo + 96.));
        let list = Rect::from_min_max(pos2(x + 6., lo), pos2(x + w - 6., split - 5.));
        if self.lib.query.trim().is_empty() {
            self.lib.hits.clear();
            self.projects(ui, list, &tree, &mut act);
        } else {
            self.results(ui, list, &tree, &mut act);
        }
        let grip = Rect::from_center_size(pos2(x + w / 2., split), vec2(w - 24., 9.));
        let drag = ui
            .interact(grip, Id::new("library-split"), Sense::drag())
            .on_hover_cursor(CursorIcon::ResizeVertical);
        let lit = motion::fade(ctx, drag.id, drag.hovered() || drag.dragged(), 0.1);
        p.line_segment(
            [pos2(x + 14., split), pos2(x + w - 14., split)],
            (1. + lit, mix(th.line, th.accent, lit * 0.6)),
        );
        if drag.dragged() {
            if let Some(y) = pointer {
                self.data.library.split = ((y.y - lo) / avail).clamp(0.2, 0.8);
            }
        }
        if drag.drag_stopped() {
            self.lib.touched = true;
        }
        self.canvas_items(ui, Rect::from_min_max(pos2(x, split + 4.), pos2(x + w, r.bottom())), &mut act);
        self.popup(ctx, &mut act);
        if let (Some(d), Some(at)) = (&tree.drag, pointer) {
            ghost(ctx, d, at, &self.data);
        }
        for a in act {
            self.apply(a, ctx, r);
        }
    }
    fn menu_on(&self, t: &Target) -> bool {
        self.lib.menu.as_ref().is_some_and(|m| m.target == *t)
    }
    /// Library shortcuts: Ctrl+P finds a project, F2 renames the selection.
    fn keys(&mut self, ctx: &Context, act: &mut Vec<Action>) {
        let terminal = self.focus.is_some_and(|id| self.terms.get(&id).is_some_and(|t| !t.ended));
        if terminal || self.dialog.is_some() || ctx.wants_keyboard_input() || self.lib.rename.is_some() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::P)) {
            self.lib.find = true;
        }
        if ctx.input(|i| i.key_pressed(Key::F2)) {
            let t = match &self.lib.selected {
                Some(t @ (Target::Project(_) | Target::Folder(_))) => t.clone(),
                _ => Target::Project(self.data.library.id),
            };
            act.push(Action::Rename(t));
        }
    }
    fn search_box(&mut self, ui: &mut Ui, r: Rect, act: &mut Vec<Action>) {
        let th = t();
        let id = Id::new("library-search");
        self.lib.rects.insert(Target::Ui("search"), r);
        let focused = ui.memory(|m| m.has_focus(id));
        let over = ui.rect_contains_pointer(r);
        let hover = motion::fade(ui.ctx(), id.with("hover"), over || focused, 0.1);
        let p = ui.painter();
        p.rect_filled(r, 9, mix(th.sunken, th.raised, hover * 0.6));
        p.rect_stroke(
            r,
            9,
            Stroke::new(if focused { 1.5_f32 } else { 1. }, if focused { th.accent } else { mix(th.line_soft, th.line, hover) }),
            StrokeKind::Inside,
        );
        icon(p, pos2(r.left() + 16., r.center().y), "search", 14., if focused { th.accent } else { th.muted });
        if self.lib.find {
            self.lib.find = false;
            ui.memory_mut(|m| m.request_focus(id));
        }
        let field = Rect::from_min_max(pos2(r.left() + 30., r.top()), pos2(r.right() - 30., r.bottom()));
        let pressed = |k: Key| ui.input(|i| i.key_pressed(k));
        let (down, up, enter, esc) = (pressed(Key::ArrowDown), pressed(Key::ArrowUp), pressed(Key::Enter), pressed(Key::Escape));
        let resp = ui.put(
            field,
            TextEdit::singleline(&mut self.lib.query)
                .id(id)
                .frame(false)
                .margin(vec2(0., 8.))
                .font(FontId::proportional(13.5))
                .text_color(th.ink)
                .hint_text(RichText::new("Search projects").color(th.muted)),
        );
        ux::text_stop(ui, &resp);
        if resp.has_focus() {
            // A focused terminal must not receive these keys.
            self.focus = None;
            let n = self.lib.hits.len();
            if down && n > 0 {
                self.lib.hit = (self.lib.hit + 1) % n;
            }
            if up && n > 0 {
                self.lib.hit = (self.lib.hit + n - 1) % n;
            }
        }
        if resp.changed() {
            self.lib.hit = 0;
        }
        if resp.lost_focus() {
            if enter {
                if let Some(&id) = self.lib.hits.get(self.lib.hit) {
                    act.push(Action::Open(id));
                    self.lib.query.clear();
                }
            } else if esc {
                self.lib.query.clear();
            }
        }
        let clear = Rect::from_center_size(pos2(r.right() - 16., r.center().y), vec2(24., 24.));
        if !self.lib.query.is_empty() {
            if btn(ui, clear, "x", "", "Clear search", false) {
                self.lib.query.clear();
            }
        } else if !focused {
            keys(ui.painter(), pos2(r.right() - 7., r.center().y), &["Ctrl", "P"], &th);
        }
    }
    fn projects(&mut self, ui: &mut Ui, area: Rect, tree: &Tree, act: &mut Vec<Action>) {
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            let out = ScrollArea::vertical()
                .id_salt("projects")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    if !self.lib.shown {
                        self.lib.shown = true;
                        if self.lib.reveal.is_none() {
                            self.lib.reveal = Some(Target::Project(tree.active));
                            self.lib.reveal_frames = 30;
                        }
                    }
                    self.branch(ui, tree, "", 0, act);
                    // Give an expanding folder a moment, but never chase a hidden row later.
                    self.lib.reveal_frames = self.lib.reveal_frames.saturating_sub(1);
                    if self.lib.reveal_frames == 0 {
                        self.lib.reveal = None;
                    }
                    if !self.data.library.trash.is_empty() {
                        self.trash_rows(ui, tree, act);
                    }
                    // The empty space below the tree takes drops to the top level.
                    let rest = ui.available_rect_before_wrap();
                    let visible = ui.clip_rect().bottom() - rest.top();
                    let zone = Rect::from_min_size(rest.min, vec2(rest.width(), visible.max(34.)));
                    let resp = ui.allocate_rect(zone, Sense::hover());
                    let hint = Rect::from_min_size(zone.min + vec2(4., 4.), vec2(zone.width() - 8., 28.));
                    self.root_drop(ui, &resp, hint, "root", act);
                });
            edges(ui, &out);
        });
    }
    fn reveal_row(&mut self, ui: &Ui, target: &Target, rect: Rect) {
        if self.lib.reveal.as_ref() == Some(target) {
            ui.scroll_to_rect(rect, Some(Align::Center));
            self.lib.reveal = None;
        }
    }
    /// A drop target that moves the dragged project or folder to the top level.
    fn root_drop(&mut self, ui: &Ui, resp: &Response, hint: Rect, name: &'static str, act: &mut Vec<Action>) {
        self.lib.rects.insert(Target::Ui(name), resp.rect);
        if let Some(d) = resp.dnd_hover_payload::<Drag>() {
            let movable = match &*d {
                Drag::Project(id) => self.data.entry(*id).is_some_and(|e| !e.group.is_empty()),
                Drag::Folder(f) => f.contains('/'),
            };
            if movable {
                let (p, th) = (ui.painter(), t());
                p.rect(hint, 7, th.accent_soft, Stroke::new(1_f32, th.accent), StrokeKind::Inside);
                p.text(hint.center(), Align2::CENTER_CENTER, "Move to the top level", FontId::proportional(12.5), th.accent);
            }
        }
        if let Some(d) = resp.dnd_release_payload::<Drag>() {
            act.push(match &*d {
                Drag::Project(id) => Action::MoveProject(*id, String::new(), None),
                Drag::Folder(f) => Action::MoveFolder(f.clone(), String::new()),
            });
        }
    }
    fn branch(&mut self, ui: &mut Ui, tree: &Tree, path: &str, depth: usize, act: &mut Vec<Action>) {
        let top = ui.cursor().min.y;
        for f in tree.subfolders(path) {
            self.folder_row(ui, tree, f, depth, act);
            let k = tree.fold(ui.ctx(), f);
            if k <= 0. {
                continue;
            }
            if k >= 1. {
                self.branch(ui, tree, f, depth + 1, act);
                continue;
            }
            let full = tree.height(ui.ctx(), f);
            let width = ui.available_width();
            let start = ui.cursor().min;
            let shown = (full * k).round();
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(start, vec2(width, full.max(1.))))
                    .layout(Layout::top_down(Align::Min)),
            );
            child.set_clip_rect(Rect::from_min_size(start, vec2(width, shown)).intersect(ui.clip_rect()));
            child.spacing_mut().item_spacing = Vec2::ZERO;
            self.branch(&mut child, tree, f, depth + 1, act);
            ui.allocate_space(vec2(width, shown));
        }
        for e in tree.projects(path) {
            self.project_row(ui, tree, e, depth, act);
        }
        // Indent guide under the parent folder's chevron.
        let bottom = ui.cursor().min.y;
        if depth > 0 && bottom > top + 1. {
            let gx = ui.max_rect().left() + 10. + (depth - 1) as f32 * INDENT + 7.;
            ui.painter().line_segment([pos2(gx, top + 3.), pos2(gx, bottom - 3.)], (1., t().line_soft));
        }
    }
    fn folder_row(&mut self, ui: &mut Ui, tree: &Tree, f: &str, depth: usize, act: &mut Vec<Action>) {
        let width = ui.available_width();
        let (_, rect) = ui.allocate_space(vec2(width, ROW));
        let target = Target::Folder(f.to_string());
        self.lib.rects.insert(target.clone(), rect);
        self.reveal_row(ui, &target, rect);
        let renaming = self.lib.rename.as_ref().is_some_and(|r| r.target == target);
        let resp = ui
            .interact(rect, Id::new(("folder", f)), if renaming { Sense::hover() } else { Sense::click_and_drag() })
            .on_hover_cursor(CursorIcon::PointingHand);
        // Valid drops: any project not already here, folders that aren't this one or its parent.
        let accepts = |d: &Drag| match d {
            Drag::Project(id) => self.data.entry(*id).is_some_and(|e| e.group != f),
            Drag::Folder(src) => !within(f, src) && parent(src) != f,
        };
        let hovering = resp.dnd_hover_payload::<Drag>().is_some_and(|d| accepts(&d));
        let selected = self.lib.selected.as_ref() == Some(&target) || self.menu_on(&target);
        ux::stop(ui, &resp);
        row_bg(ui, rect, &resp, false, selected);
        let th = t();
        let p = ui.painter();
        if hovering {
            p.rect(rect.shrink2(vec2(3., 1.)), 7, th.accent_soft, Stroke::new(1.5_f32, th.accent), StrokeKind::Inside);
        }
        if resp.dragged() {
            p.rect_filled(rect, 0, fade(th.surface, 0.55));
        }
        let cy = rect.center().y;
        let left = rect.left() + 10. + depth as f32 * INDENT;
        let k = tree.fold(ui.ctx(), f);
        chevron(p, pos2(left + 7., cy), k, th.muted);
        icon(p, pos2(left + 21., cy), if k > 0.5 { "folder-open" } else { "folder" }, 15., if hovering { th.accent } else { th.muted });
        let mut right = rect.right() - 6.;
        // Row actions show on hover, and while the row has keyboard focus so Tab reaches them.
        let near = (ui.rect_contains_pointer(rect) || resp.has_focus() || row_focus(ui, &target)) && tree.drag.is_none();
        if (near || self.menu_on(&target)) && !renaming {
            let more = Rect::from_center_size(pos2(right - 12., cy), vec2(24., 24.));
            if row_btn(ui, more, "ellipsis", "Folder actions", &target, 0, self.menu_on(&target)) {
                act.push(Action::Menu(target.clone(), None));
            }
            let add = more.translate(vec2(-26., 0.));
            if row_btn(ui, add, "plus", "New project in this folder", &target, 1, false) {
                act.push(Action::NewProject(f.to_string()));
            }
            right = add.left() - 4.;
        } else if let Some(n) = tree.total.get(f) {
            let g = line(ui, &n.to_string(), FontId::proportional(11.5), th.muted, 40.);
            right -= g.size().x + 4.;
            put(ui.painter(), g, right, cy);
            right -= 6.;
        }
        let name_x = left + 33.;
        if renaming {
            self.rename_field(ui, Rect::from_min_max(pos2(name_x - 3., rect.top() + 3.), pos2(right, rect.bottom() - 3.)), act);
            return;
        }
        put(ui.painter(), line(ui, leaf(f), bold(13.5), th.ink, right - name_x - 2.), name_x, cy);
        if resp.clicked() {
            act.push(Action::Toggle(f.to_string()));
            act.push(Action::Select(target.clone()));
        }
        if resp.double_clicked() {
            act.push(Action::Rename(target.clone()));
        }
        if resp.secondary_clicked() {
            act.push(Action::Menu(target.clone(), ui.ctx().pointer_latest_pos()));
        }
        resp.dnd_set_drag_payload(Drag::Folder(f.to_string()));
        if let Some(d) = resp.dnd_release_payload::<Drag>() {
            if accepts(&d) {
                act.push(match &*d {
                    Drag::Project(id) => Action::MoveProject(*id, f.to_string(), None),
                    Drag::Folder(src) => Action::MoveFolder(src.clone(), f.to_string()),
                });
            }
        }
    }
    fn project_row(&mut self, ui: &mut Ui, tree: &Tree, e: &Entry, depth: usize, act: &mut Vec<Action>) {
        let width = ui.available_width();
        let (_, rect) = ui.allocate_space(vec2(width, ROW));
        let target = Target::Project(e.id);
        self.lib.rects.insert(target.clone(), rect);
        self.reveal_row(ui, &target, rect);
        let renaming = self.lib.rename.as_ref().is_some_and(|r| r.target == target);
        let resp = ui
            .interact(rect, Id::new(("project", e.id)), if renaming { Sense::hover() } else { Sense::click_and_drag() })
            .on_hover_cursor(CursorIcon::PointingHand);
        let active = e.id == tree.active;
        let selected = self.lib.selected.as_ref() == Some(&target) || self.menu_on(&target);
        ux::stop(ui, &resp);
        row_bg(ui, rect, &resp, active, selected);
        let th = t();
        let p = ui.painter();
        if resp.dragged() {
            p.rect_filled(rect, 0, fade(th.surface, 0.55));
        }
        // Drop before or after this row.
        let drop = resp
            .dnd_hover_payload::<Drag>()
            .and_then(|d| match &*d {
                Drag::Project(id) if *id != e.id => Some(*id),
                _ => None,
            })
            .map(|id| (id, ui.ctx().pointer_latest_pos().is_some_and(|p| p.y > rect.center().y)));
        if let Some((_, after)) = drop {
            let y = if after { rect.bottom() } else { rect.top() };
            let x0 = rect.left() + 10. + depth as f32 * INDENT + 14.;
            p.line_segment([pos2(x0, y), pos2(rect.right() - 6., y)], (2., th.accent));
            p.circle_stroke(pos2(x0 - 3., y), 3., (1.5, th.accent));
        }
        let cy = rect.center().y;
        let left = rect.left() + 10. + depth as f32 * INDENT;
        icon(p, pos2(left + 21., cy), "panels-top-left", 14., if active { th.accent } else { th.muted });
        let mut right = rect.right() - 6.;
        let near = (ui.rect_contains_pointer(rect) || resp.has_focus() || row_focus(ui, &target)) && tree.drag.is_none();
        if (near || self.menu_on(&target)) && !renaming {
            let more = Rect::from_center_size(pos2(right - 12., cy), vec2(24., 24.));
            if row_btn(ui, more, "ellipsis", "Project actions", &target, 0, self.menu_on(&target)) {
                act.push(Action::Menu(target.clone(), None));
            }
            right = more.left() - 4.;
        } else {
            let when = storage::ago(e.edited, tree.now);
            if !when.is_empty() {
                // In a narrow sidebar the name wins over the time (shown in the tooltip instead).
                let g = line(ui, &when, FontId::proportional(11.5), th.muted, 60.);
                let font = if active { bold(13.5) } else { FontId::proportional(13.5) };
                let full = ui.fonts(|f| f.layout_no_wrap(e.name.clone(), font, th.ink)).size().x;
                let live = if tree.live.contains_key(&e.id) { 34. } else { 0. };
                if left + 33. + full + live + g.size().x + 14. <= right {
                    right -= g.size().x + 4.;
                    put(ui.painter(), g, right, cy);
                    right -= 7.;
                }
            }
        }
        if let Some(&n) = tree.live.get(&e.id) {
            let b = badge(ui.painter(), right, cy, n);
            right = b.left() - 6.;
            ui.interact(b, Id::new(("live", e.id)), Sense::hover()).on_hover_text(format!(
                "{n} live session{} · keeps running while you work in other projects",
                if n == 1 { "" } else { "s" }
            ));
        }
        let name_x = left + 33.;
        if renaming {
            self.rename_field(ui, Rect::from_min_max(pos2(name_x - 3., rect.top() + 3.), pos2(right, rect.bottom() - 3.)), act);
            return;
        }
        let font = if active { bold(13.5) } else { FontId::proportional(13.5) };
        let g = line(ui, &e.name, font, if active { th.accent } else { th.ink }, right - name_x - 2.);
        let cut = g.elided;
        put(ui.painter(), g, name_x, cy);
        if resp.clicked() {
            act.push(Action::Open(e.id));
            act.push(Action::Select(target.clone()));
        }
        if resp.double_clicked() {
            act.push(Action::Rename(target.clone()));
        }
        if resp.secondary_clicked() {
            act.push(Action::Menu(target.clone(), ui.ctx().pointer_latest_pos()));
        }
        resp.dnd_set_drag_payload(Drag::Project(e.id));
        if let (Some(_), Some((id, after))) = (resp.dnd_release_payload::<Drag>(), drop) {
            act.push(Action::MoveProject(id, e.group.clone(), Some((e.id, after))));
        }
        // On hover the time gives way to the actions button, so the tooltip carries it.
        if cut || near {
            resp.on_hover_text(if e.edited == 0 {
                e.name.clone()
            } else {
                format!("{}\nEdited {}", e.name, storage::ago_long(e.edited, tree.now))
            });
        }
    }
    fn rename_field(&mut self, ui: &mut Ui, r: Rect, act: &mut Vec<Action>) {
        let id = Id::new("library-rename");
        let Some(rename) = self.lib.rename.as_mut() else { return };
        let th = t();
        let p = ui.painter();
        p.rect(r, 6, th.raised, Stroke::new(1.5_f32, th.accent), StrokeKind::Inside);
        let fresh = rename.fresh;
        if fresh {
            let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let n = rename.text.chars().count();
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(n))));
            state.store(ui.ctx(), id);
            ui.memory_mut(|m| m.request_focus(id));
            rename.fresh = false;
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let esc = ui.input(|i| i.key_pressed(Key::Escape));
        let resp = ui.put(
            r.shrink2(vec2(3., 0.)),
            TextEdit::singleline(&mut rename.text)
                .id(id)
                .frame(false)
                .margin(vec2(0., 4.))
                .font(FontId::proportional(13.5))
                .text_color(th.ink),
        );
        ux::text_stop(ui, &resp);
        if resp.has_focus() {
            self.focus = None;
        }
        if esc {
            act.push(Action::CancelRename);
        } else if resp.lost_focus() && !fresh {
            act.push(Action::Commit(rename.target.clone(), rename.text.clone(), enter));
        }
    }
    fn trash_rows(&mut self, ui: &mut Ui, tree: &Tree, act: &mut Vec<Action>) {
        let width = ui.available_width();
        ui.add_space(6.);
        let (_, rect) = ui.allocate_space(vec2(width, ROW));
        self.lib.rects.insert(Target::Ui("trash"), rect);
        self.reveal_row(ui, &Target::Ui("trash"), rect);
        let resp = ui
            .interact(rect, Id::new("trash-row"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let drop = resp.dnd_hover_payload::<Drag>();
        ux::stop(ui, &resp);
        row_bg(ui, rect, &resp, false, drop.is_some());
        let th = t();
        let p = ui.painter();
        p.line_segment([pos2(rect.left() + 8., rect.top() - 3.), pos2(rect.right() - 8., rect.top() - 3.)], (1., th.line_soft));
        let cy = rect.center().y;
        let k = ui.ctx().animate_bool_with_time_and_easing(Id::new("trash-open"), self.lib.trash_open, EASE, easing::cubic_out);
        chevron(p, pos2(rect.left() + 17., cy), k, th.muted);
        icon(p, pos2(rect.left() + 31., cy), "trash-2", 14., if drop.is_some() { th.danger } else { th.muted });
        let tw = put(p, line(ui, "Trash", FontId::proportional(13.5), th.muted, 100.), rect.left() + 43., cy);
        let n = self.data.library.trash.len();
        put(p, line(ui, &n.to_string(), FontId::proportional(11.5), th.muted, 40.), rect.left() + 49. + tw, cy);
        if resp.clicked() {
            self.lib.trash_open = !self.lib.trash_open;
        }
        if let Some(d) = resp.dnd_release_payload::<Drag>() {
            let t = match &*d {
                Drag::Project(id) => Target::Project(*id),
                Drag::Folder(f) => Target::Folder(f.clone()),
            };
            act.push(Action::Menu(t.clone(), None));
            act.push(Action::Trash(t));
        }
        if k <= 0. {
            return;
        }
        let mut list = self.data.library.trash.clone();
        list.sort_by_key(|t| std::cmp::Reverse((t.when, t.id)));
        let full = list.len() as f32 * ROW;
        let start = ui.cursor().min;
        let shown = (full * k).round();
        let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(start, vec2(width, full))).layout(Layout::top_down(Align::Min)));
        child.set_clip_rect(Rect::from_min_size(start, vec2(width, shown)).intersect(ui.clip_rect()));
        child.spacing_mut().item_spacing = Vec2::ZERO;
        for t in &list {
            let (_, row) = child.allocate_space(vec2(width, ROW));
            let target = Target::Trash(t.id);
            self.lib.rects.insert(target.clone(), row);
            let resp = child.interact(row, Id::new(("trash", t.id)), Sense::click());
            ux::stop(&child, &resp);
            row_bg(&child, row, &resp, false, self.menu_on(&target));
            let p = child.painter();
            let cy = row.center().y;
            let left = row.left() + 24.;
            icon(p, pos2(left + 7., cy), if t.folder.is_empty() { "panels-top-left" } else { "folder" }, 14., th.faint);
            let mut right = row.right() - 6.;
            if child.rect_contains_pointer(row) || self.menu_on(&target) || resp.has_focus() || row_focus(&child, &target) {
                let more = Rect::from_center_size(pos2(right - 12., cy), vec2(24., 24.));
                if row_btn(&mut child, more, "ellipsis", "Trash actions", &target, 0, self.menu_on(&target)) {
                    act.push(Action::Menu(target.clone(), None));
                }
                let back = more.translate(vec2(-26., 0.));
                if row_btn(&mut child, back, "archive-restore", "Restore", &target, 1, false) {
                    act.push(Action::Restore(t.id));
                }
                right = back.left() - 4.;
            } else {
                let g = line(&child, &storage::ago(t.when, tree.now), FontId::proportional(11.5), th.muted, 60.);
                right -= g.size().x + 4.;
                put(child.painter(), g, right, cy);
                right -= 7.;
            }
            let label = if t.folder.is_empty() {
                t.name()
            } else {
                format!("{} · {}", t.name(), t.pages.len())
            };
            put(child.painter(), line(&child, &label, FontId::proportional(13.5), th.muted, right - left - 22.), left + 19., cy);
            if resp.secondary_clicked() {
                act.push(Action::Menu(target.clone(), child.ctx().pointer_latest_pos()));
            }
            if resp.double_clicked() {
                act.push(Action::Restore(t.id));
            }
        }
        ui.allocate_space(vec2(width, shown));
    }
    /// Search results: best matches first, with their folder and the matched letters.
    fn results(&mut self, ui: &mut Ui, area: Rect, tree: &Tree, act: &mut Vec<Action>) {
        let q = self.lib.query.clone();
        let mut found: Vec<(i32, Vec<usize>, &Entry)> = tree
            .projects
            .values()
            .flatten()
            .filter_map(|e| {
                score(&e.name, &q)
                    .or_else(|| score(&e.group.replace('/', " "), &q).map(|(s, _)| (s / 4, vec![])))
                    .map(|(s, at)| (s, at, e))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(b.2.edited.cmp(&a.2.edited)));
        self.lib.hits = found.iter().map(|f| f.2.id).collect();
        self.lib.hit = self.lib.hit.min(found.len().saturating_sub(1));
        let th = t();
        let p = ui.painter().clone();
        p.text(
            pos2(area.left() + 10., area.top() + 9.),
            Align2::LEFT_CENTER,
            match found.len() {
                0 => "No matches".to_string(),
                1 => "1 project".to_string(),
                n => format!("{n} projects"),
            },
            FontId::proportional(11.5),
            th.muted,
        );
        if found.is_empty() {
            let g = p.layout(
                format!("Nothing is named like “{}”. Try fewer letters, or a folder name.", q.trim()),
                FontId::proportional(12.5),
                th.muted,
                area.width() - 20.,
            );
            p.galley(area.min + vec2(10., 24.), g, th.muted);
            return;
        }
        let list = Rect::from_min_max(area.min + vec2(0., 20.), area.max);
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            let out = ScrollArea::vertical()
                .id_salt("project-results")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for (n, (_, at, e)) in found.iter().enumerate() {
                        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 42.));
                        self.lib.rects.insert(Target::Project(e.id), rect);
                        let resp = ui
                            .interact(rect, Id::new(("hit", e.id)), Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand);
                        ux::stop(ui, &resp);
                        let active = e.id == tree.active;
                        row_bg(ui, rect, &resp, active, n == self.lib.hit);
                        if n == self.lib.hit && ui.memory(|m| m.has_focus(Id::new("library-search"))) {
                            ui.painter().rect_stroke(rect.shrink2(vec2(3., 1.)), 7, Stroke::new(1.2_f32, fade(th.accent, 0.6)), StrokeKind::Inside);
                            ui.scroll_to_rect(rect, None);
                        }
                        let p = ui.painter();
                        icon(p, pos2(rect.left() + 17., rect.top() + 14.), "panels-top-left", 14., if active { th.accent } else { th.muted });
                        let mut right = rect.right() - 8.;
                        if let Some(&live) = tree.live.get(&e.id) {
                            right = badge(p, right, rect.top() + 14., live).left() - 6.;
                        }
                        // Name with the matched letters in green.
                        let mut job = LayoutJob::default();
                        for (i, c) in e.name.chars().enumerate() {
                            let hit = at.contains(&i);
                            let start = job.text.len();
                            job.text.push(c);
                            let font = if hit { bold(13.5) } else { FontId::proportional(13.5) };
                            let color = if hit { th.accent } else { th.ink };
                            let end = job.text.len();
                            let same = job.sections.last().is_some_and(|s| s.format.font_id == font && s.format.color == color);
                            if same {
                                job.sections.last_mut().unwrap().byte_range.end = end;
                            } else {
                                job.sections.push(LayoutSection {
                                    leading_space: 0.,
                                    byte_range: start..end,
                                    format: TextFormat::simple(font, color),
                                });
                            }
                        }
                        job.wrap = TextWrapping { max_width: right - rect.left() - 32., max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                        let g = ui.fonts(|f| f.layout_job(job));
                        put(p, g, rect.left() + 31., rect.top() + 14.);
                        let place = if e.group.is_empty() { "Top level".to_string() } else { e.group.replace('/', "  ›  ") };
                        let when = storage::ago(e.edited, tree.now);
                        let sub = if when.is_empty() { place } else { format!("{place}  ·  {when}") };
                        put(p, line(ui, &sub, FontId::proportional(11.5), th.muted, rect.width() - 40.), rect.left() + 31., rect.top() + 30.);
                        if resp.clicked() {
                            act.push(Action::Open(e.id));
                            self.lib.query.clear();
                        }
                        if resp.secondary_clicked() {
                            act.push(Action::Menu(Target::Project(e.id), ui.ctx().pointer_latest_pos()));
                        }
                    }
                });
            edges(ui, &out);
        });
    }
    /// The active board's items with type filters.
    fn canvas_items(&mut self, ui: &mut Ui, area: Rect, act: &mut Vec<Action>) {
        let th = t();
        let (x, w) = (area.left(), area.width());
        let p = ui.painter().clone();
        let top = area.top();
        let n = self.data.items.len();
        let tw = put(&p, line(ui, "On canvas", bold(14.), th.ink, 120.), x + 16., top + 20.);
        put(&p, line(ui, &n.to_string(), FontId::proportional(12.5), th.muted, 40.), x + 22. + tw, top + 20.5);
        if btn(ui, rr(x + w - 72., top + 6., 28., 28.), "image-plus", "", "Import images", false) {
            act.push(Action::Pick);
        }
        if btn(ui, rr(x + w - 42., top + 6., 28., 28.), "clipboard", "", "Paste screenshot", false) {
            act.push(Action::Paste);
        }
        // Filter chips for the kinds present on this board.
        let mut kinds: Vec<(Kind, usize)> = vec![];
        for o in &self.data.items {
            let k = Kind::of(o.kind);
            match kinds.iter_mut().find(|(c, _)| *c == k) {
                Some((_, c)) => *c += 1,
                None => kinds.push((k, 1)),
            }
        }
        kinds.sort_by_key(|(k, _)| *k as u8);
        if self.lib.filter.is_some_and(|f| !kinds.iter().any(|(k, _)| *k == f)) {
            self.lib.filter = None;
        }
        let mut cx = x + 12.;
        let cy = top + 50.;
        let chips: Vec<(Option<Kind>, usize)> = std::iter::once((None, n)).chain(kinds.iter().map(|(k, c)| (Some(*k), *c))).collect();
        if n > 0 {
            for (k, c) in chips {
                let label = c.to_string();
                let g = p.layout_no_wrap(label, FontId::proportional(12.), th.ink);
                let width = g.size().x + if k.is_some() { 32. } else { 36. };
                if cx + width > x + w - 10. {
                    break;
                }
                let r = Rect::from_min_size(pos2(cx, cy - 12.), vec2(width, 24.));
                let on = self.lib.filter == k;
                let resp = ui
                    .interact(r, Id::new(("chip", k.map(|k| k as u8))), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                ux::stop(ui, &resp);
                let hover = motion::fade(ui.ctx(), resp.id, resp.hovered(), 0.1);
                let fill = if on { th.accent } else { mix(fade(th.hover, 0.45), th.hover, hover) };
                p.rect_filled(r.shrink(if resp.is_pointer_button_down_on() { 1. } else { 0. }), 12, fill);
                if resp.has_focus() {
                    focus_ring(&p, r, 12, th.accent);
                }
                let fg = if on { th.accent_ink } else { th.ink };
                let tx = match k {
                    Some(kind) => {
                        icon(&p, pos2(r.left() + 13., cy), kind.glyph(), 13., if on { th.accent_ink } else { th.muted });
                        r.left() + 22.
                    }
                    None => {
                        let a = p.layout_no_wrap("All".into(), bold(12.), fg);
                        let aw = a.size().x;
                        p.galley(pos2(r.left() + 10., cy - a.size().y / 2.), a, fg);
                        r.left() + 14. + aw
                    }
                };
                let g = p.layout_no_wrap(c.to_string(), FontId::proportional(12.), if on { th.accent_ink } else { th.muted });
                p.galley(pos2(tx, cy - g.size().y / 2.), g, fg);
                if resp.clicked() {
                    act.push(Action::Filter(if on { None } else { k }));
                }
                let tip = k.map(Kind::plural).unwrap_or("Everything on this board");
                resp.on_hover_text(tip);
                cx += width + 5.;
            }
        }
        let list = Rect::from_min_max(pos2(x + 6., top + 68.), pos2(x + w - 6., area.bottom() - 8.));
        if n == 0 {
            let g = p.layout(
                "Nothing on this board yet. Add a sketch, a note or an agent from the dock, or drop images here.".into(),
                FontId::proportional(12.5),
                th.muted,
                w - 40.,
            );
            p.galley(pos2(x + 20., top + 52.), g, th.muted);
            return;
        }
        let filter = self.lib.filter;
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            let out = ScrollArea::vertical()
                .id_salt(("items", self.data.library.id))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let mut order: Vec<&Item> = self
                        .data
                        .items
                        .iter()
                        .filter(|o| filter.is_none_or(|f| Kind::of(o.kind) == f))
                        .collect();
                    // Frames lead the list: they organize the board.
                    order.sort_by_key(|i| (i.kind != FRAME, i.id));
                    for o in order {
                        let (_, row) = ui.allocate_space(vec2(ui.available_width(), 46.));
                        let resp = ui
                            .interact(row, Id::new(("item", o.id)), Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand);
                        ux::stop(ui, &resp);
                        let selected = self.focus == Some(o.id) || self.source == Some(o.id);
                        row_bg(ui, row, &resp, selected, false);
                        let p = ui.painter();
                        let kind = Kind::of(o.kind);
                        let tile = Rect::from_center_size(row.left_center() + vec2(21., 0.), vec2(30., 30.));
                        let bg = match kind {
                            Kind::Note => th.note,
                            Kind::Agent => th.accent_soft,
                            _ => th.sunken,
                        };
                        p.rect_filled(tile, 8, bg);
                        if let Some(t) = self.lib.images.get(&o.id) {
                            fit_image(p, t, tile.shrink(1.))
                        } else {
                            icon(p, tile.center(), if kind == Kind::Other { model::glyph(o.kind) } else { kind.glyph() }, 16., if kind == Kind::Note { th.ink } else { th.accent })
                        }
                        let live = self.terms.get(&o.id).is_some_and(|t| !t.ended);
                        let reserve = if kind == Kind::Agent { 40. } else { 6. };
                        let max = row.width() - 50. - reserve;
                        put(p, line(ui, &title(o), bold(13.), th.ink, max), row.left() + 44., row.center().y - 8.);
                        let n = self
                            .data
                            .links
                            .iter()
                            .filter(|&&(a, b)| a == o.id || b == o.id)
                            .count();
                        let mut tag = o.category().to_string();
                        if o.kind == FRAME {
                            let k = crate::frame::descendants(&self.data.items, &[o.id]).len();
                            tag.push_str(&format!("  ·  {k} item{}", if k == 1 { "" } else { "s" }));
                        }
                        if kind == Kind::Sketch {
                            tag.push_str(&match o.lines.len() {
                                0 => "  ·  empty".to_string(),
                                1 => "  ·  1 stroke".to_string(),
                                s => format!("  ·  {s} strokes"),
                            });
                        }
                        if kind == Kind::Agent {
                            tag.push_str(if live { "  ·  live" } else { "  ·  stopped" });
                        }
                        if n > 0 {
                            tag.push_str(&format!("  ·  {n} link{}", if n == 1 { "" } else { "s" }));
                        }
                        let tx = row.left() + 44.;
                        if kind == Kind::Agent {
                            p.circle_filled(pos2(tx + 3., row.center().y + 9.), 3., if live { th.success } else { th.faint });
                            put(p, line(ui, &tag, FontId::proportional(11.5), th.muted, max - 10.), tx + 10., row.center().y + 9.);
                        } else {
                            put(p, line(ui, &tag, FontId::proportional(11.5), th.muted, max), tx, row.center().y + 9.);
                        }
                        if resp.clicked() {
                            act.push(Action::Jump(o.id));
                        }
                        if kind == Kind::Agent
                            && btn(
                                ui,
                                rr(row.right() - 36., row.center().y - 15., 30., 30.),
                                "send-horizontal",
                                "",
                                "Review linked context",
                                false,
                            )
                        {
                            act.push(Action::Review(o.id));
                        }
                        resp.on_hover_text(title(o));
                    }
                });
            edges(ui, &out);
        });
    }
    /// Context menu and delete confirmation for the row or control it belongs to.
    fn popup(&mut self, ctx: &Context, act: &mut Vec<Action>) {
        let Some(mut m) = self.lib.menu.clone() else { return };
        if self.dialog.is_some() {
            self.lib.menu = None;
            return;
        }
        let anchor = m.at.or_else(|| self.lib.rects.get(&m.target).map(|r| pos2(r.right() - 216., r.bottom() + 2.)));
        let Some(anchor) = anchor else {
            self.lib.menu = None;
            return;
        };
        struct Row {
            icon: &'static str,
            label: String,
            hint: &'static str,
            action: Option<Action>,
            danger: bool,
        }
        let row = |icon, label: &str, hint, action, danger| Row { icon, label: label.to_string(), hint, action, danger };
        let mut rows: Vec<Option<Row>> = vec![];
        let mut subject = String::new();
        let mut detail = String::new();
        match &m.target {
            Target::Project(id) => {
                let Some(e) = self.data.entry(*id) else {
                    self.lib.menu = None;
                    return;
                };
                if e.index.is_some() {
                    rows.push(Some(row("panels-top-left", "Open", "", Some(Action::Open(*id)), false)));
                }
                rows.push(Some(row("pencil", "Rename", "F2", Some(Action::Rename(m.target.clone())), false)));
                rows.push(Some(row("copy", "Duplicate", "", Some(Action::Duplicate(*id)), false)));
                rows.push(None);
                rows.push(Some(row("image-down", "Export PNG…", "", Some(Action::ExportPng(*id)), false)));
                if e.index.is_none() && !self.ed.selected.is_empty() {
                    rows.push(Some(row("crop", "Export selection as PNG…", "Ctrl+Shift+E", Some(Action::ExportSelection), false)));
                }
                rows.push(Some(row("package", "Export .folio…", "", Some(Action::ExportBundle(*id)), false)));
                rows.push(None);
                rows.push(Some(row("trash-2", "Move to trash", "", None, true)));
                subject = format!("Move “{}” to trash?", e.name);
                let live = self.live().get(id).copied().unwrap_or(0);
                detail = "Its board stays in Trash until you restore it.".into();
                if live > 0 {
                    detail.push_str(&format!(" {live} live session{} will stop.", if live == 1 { "" } else { "s" }));
                }
            }
            Target::Folder(f) => {
                rows.push(Some(row("plus", "New project", "", Some(Action::NewProject(f.clone())), false)));
                rows.push(Some(row("folder-plus", "New folder inside", "", Some(Action::NewFolder(f.clone())), false)));
                rows.push(Some(row("pencil", "Rename", "F2", Some(Action::Rename(m.target.clone())), false)));
                rows.push(Some(row("package-open", "Import .folio here…", "", Some(Action::Import(f.clone())), false)));
                rows.push(None);
                rows.push(Some(row("trash-2", "Move to trash", "", None, true)));
                let inside: Vec<Entry> = self.data.entries().into_iter().filter(|e| within(&e.group, f)).collect();
                subject = format!("Move folder “{}” to trash?", leaf(f));
                detail = match inside.len() {
                    0 => "It's empty. You can restore it from Trash.".into(),
                    1 => "It holds 1 project. Everything stays in Trash until you restore it.".into(),
                    n => format!("It holds {n} projects. Everything stays in Trash until you restore it."),
                };
                let live: usize = inside.iter().filter_map(|e| self.live().get(&e.id).copied()).sum();
                if live > 0 {
                    detail.push_str(&format!(" {live} live session{} will stop.", if live == 1 { "" } else { "s" }));
                }
            }
            Target::Trash(tid) => {
                let Some(t) = self.data.library.trash.iter().find(|t| t.id == *tid) else {
                    self.lib.menu = None;
                    return;
                };
                rows.push(Some(row("archive-restore", "Restore", "", Some(Action::Restore(*tid)), false)));
                rows.push(None);
                rows.push(Some(row("trash-2", "Delete forever", "", None, true)));
                subject = format!("Delete “{}” forever?", t.name());
                detail = "This removes it from Trash and can't be undone.".into();
            }
            Target::Ui(_) => {
                rows.push(Some(row("package-open", "Import .folio bundle…", "", Some(Action::Import(String::new())), false)));
                let side = if self.data.library.right { "Move library to the left" } else { "Move library to the right" };
                rows.push(Some(row(if self.data.library.right { "panel-left" } else { "panel-right" }, side, "", Some(Action::Side), false)));
                rows.push(None);
                rows.push(Some(row("list-tree", "Collapse all folders", "", Some(Action::Fold(true)), false)));
                rows.push(Some(row("folder-open", "Expand all folders", "", Some(Action::Fold(false)), false)));
            }
        }
        let w = 224.;
        let h = if m.confirm {
            40.
        } else {
            rows.iter().map(|r| if r.is_some() { 30. } else { 9. }).sum::<f32>() + 12.
        };
        // Wrap the confirmation text to size the card.
        let th = t();
        let title = ctx.fonts(|f| f.layout(subject.clone(), bold(14.), th.ink, w - 32.));
        let body = ctx.fonts(|f| f.layout(detail.clone(), FontId::proportional(12.5), th.muted, w - 32.));
        let h = if m.confirm { 16. + title.size().y + 6. + body.size().y + 16. + 32. + 14. } else { h };
        let screen = ctx.screen_rect();
        let mut pos = anchor;
        pos.x = pos.x.clamp(8., screen.right() - w - 8.);
        if pos.y + h > screen.bottom() - 8. {
            pos.y = (pos.y - h - 36.).max(8.);
        }
        let anim = Id::new(("library-menu", m.serial));
        if !m.born {
            ctx.animate_bool_with_time(anim, false, 0.12);
            m.born = true;
        }
        let t = ctx.animate_bool_with_time_and_easing(anim, true, 0.12, easing::cubic_out);
        let mut close = false;
        let mut confirm = m.confirm;
        let card = Rect::from_min_size(pos, vec2(w, h));
        ux::zone(ctx, ux::Zone::Popover);
        Area::new(Id::new("library-menu"))
            .order(Order::Foreground)
            .fixed_pos(pos - vec2(0., (1. - t) * 6.))
            .show(ctx, |ui| {
                ui.set_opacity(t);
                let origin = ui.max_rect().min;
                let card = Rect::from_min_size(origin, vec2(w, h));
                let (_, _) = ui.allocate_exact_size(card.size(), Sense::hover());
                let p = ui.painter().clone();
                let p = &p;
                elevated(p, card, 12, th.raised, th.line_soft, 2);
                if confirm {
                    let mut y = card.top() + 16.;
                    p.galley(pos2(card.left() + 16., y), title.clone(), th.ink);
                    y += title.size().y + 6.;
                    p.galley(pos2(card.left() + 16., y), body.clone(), th.muted);
                    let by = card.bottom() - 46.;
                    let cancel = rr(card.left() + 16., by, 76., 32.);
                    let go = Rect::from_min_max(pos2(cancel.right() + 8., by), pos2(card.right() - 16., by + 32.));
                    self.lib.rects.insert(Target::Ui("confirm"), go);
                    if Btn::new("", "Cancel").tone(Tone::Soft).radius(9).sizes(15., 13.).id("library-cancel").show(ui, cancel).clicked() {
                        close = true;
                    }
                    let label = if matches!(m.target, Target::Trash(_)) { "Delete forever" } else { "Move to trash" };
                    let resp = Btn::new("trash-2", label)
                        .tone(Tone::Danger)
                        .radius(9)
                        .sizes(15., 13.)
                        .id("library-confirm")
                        .show(ui, go);
                    // Enter confirms, unless keyboard focus is on another control (Cancel).
                    let focus = ui.memory(|mem| mem.focused());
                    let enter = ui.input(|i| i.key_pressed(Key::Enter)) && focus.is_none_or(|f| f == resp.id);
                    if resp.clicked() || enter {
                        act.push(match &m.target {
                            Target::Trash(tid) => Action::Purge(*tid),
                            t => Action::Trash(t.clone()),
                        });
                        close = true;
                    }
                    return;
                }
                let mut y = card.top() + 6.;
                for r in rows.into_iter() {
                    let Some(r) = r else {
                        p.line_segment([pos2(card.left() + 12., y + 4.5), pos2(card.right() - 12., y + 4.5)], (1., th.line_soft));
                        y += 9.;
                        continue;
                    };
                    let rect = rr(card.left() + 6., y, w - 12., 30.);
                    y += 30.;
                    let key: &'static str = match r.label.as_str() {
                        "Rename" => "menu:rename",
                        "Duplicate" => "menu:duplicate",
                        "Move to trash" => "menu:trash",
                        "Restore" => "menu:restore",
                        "Delete forever" => "menu:purge",
                        "Open" => "menu:open",
                        "New project" => "menu:new-project",
                        "New folder inside" => "menu:new-folder",
                        l if l.starts_with("Move library") => "menu:side",
                        _ => "menu:other",
                    };
                    self.lib.rects.insert(Target::Ui(key), rect);
                    let resp = ui
                        .interact(rect, Id::new(("menu-row", &r.label)), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    ux::stop(ui, &resp);
                    let hover = motion::fade(ui.ctx(), resp.id, resp.hovered() || resp.has_focus(), 0.08);
                    let col = if r.danger { th.danger } else { th.ink };
                    let bg = if r.danger { th.danger_soft } else { th.hover };
                    p.rect_filled(rect, 7, fade(bg, hover));
                    if resp.is_pointer_button_down_on() {
                        p.rect_filled(rect, 7, th.tint_press);
                    }
                    if resp.has_focus() {
                        focus_ring_inside(p, rect, 7);
                    }
                    icon(p, pos2(rect.left() + 16., rect.center().y), r.icon, 15., if r.danger { th.danger } else { th.muted });
                    p.text(pos2(rect.left() + 34., rect.center().y), Align2::LEFT_CENTER, &r.label, FontId::proportional(13.5), col);
                    if !r.hint.is_empty() {
                        keys(p, pos2(rect.right() - 8., rect.center().y), &split_keys(r.hint), &th);
                    }
                    if resp.clicked() {
                        match r.action {
                            Some(a) => {
                                act.push(a);
                                close = true;
                            }
                            None => confirm = true,
                        }
                    }
                }
            });
        ux::zone(ctx, ux::Zone::Sidebar);
        let outside = ctx.input(|i| i.pointer.any_pressed())
            && ctx.pointer_latest_pos().is_some_and(|p| !card.expand(4.).contains(p));
        if close || (outside && m.born && t > 0.) || (ctx.input(|i| i.key_pressed(Key::Escape)) && self.lib.rename.is_none()) {
            self.lib.menu = None;
            return;
        }
        m.confirm = confirm;
        self.lib.menu = Some(m);
    }
    pub fn pick(&mut self, ctx: &Context) {
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter("Reference images", &["png", "jpg", "jpeg", "webp", "bmp"])
            .pick_files()
        {
            self.files(ctx, paths)
        }
    }
}

impl App {
    /// Capture modes `library`, `search`, `rename`, `trash` and `export`: a realistic library with
    /// nested folders, recent edits, live sessions and a trash. Capture modes never save.
    pub fn sample_library(&mut self, ctx: &Context) {
        let root = crate::terminal::root();
        let build = format!("{root}/build");
        let now = storage::now();
        let page = |id: u64, group: &str, name: &str, ago: u64, order: i64| Page {
            id,
            group: group.into(),
            project: name.into(),
            folder: build.clone(),
            edited: now - ago,
            order,
            ..Default::default()
        };
        let (m, h, d) = (60, 3600, 86_400);
        let mut onboarding = page(5, "Work/Client A", "Onboarding flows", 12 * m, 1);
        onboarding.items.push(Item { label: "Dev server".into(), ..Item::new(40, 3, 0., 0., build.clone()) });
        let l = &mut self.data.library;
        l.right = false;
        l.hidden = false;
        l.folders = ["Personal", "Work", "Work/Client A", "Work/Client A/Sprint 12", "Research", "Archive"]
            .map(String::from)
            .to_vec();
        l.closed = vec!["Archive".into(), "Research".into()];
        (l.group, l.project, l.id, l.edited, l.order) = ("Work/Client A".into(), "Navigation study".into(), 1, now - 40, 0);
        l.others = vec![
            page(2, "Personal", "Sketchbook", 2 * d + h, 0),
            page(3, "Personal", "Reading list", 9 * d, 1),
            page(4, "Work", "Roadmap Q1", 3 * h, 0),
            onboarding,
            page(6, "Work/Client A", "Pricing page", 26 * h, 2),
            page(7, "Work/Client A/Sprint 12", "Checkout polish", 50 * m, 0),
            page(8, "Work/Client A/Sprint 12", "Release notes draft", 5 * d, 1),
            page(9, "Research", "Agent handoffs", 4 * h, 0),
            page(10, "Research", "Canvas navigation patterns", 20 * d, 1),
            page(11, "Research", "Ink smoothing", 3 * d, 2),
            page(12, "Archive", "Old marketing site", 120 * d, 0),
        ];
        l.trash = vec![
            Trashed { id: 20, when: now - 2 * h, pages: vec![page(13, "Personal", "Moodboard v1", 6 * d, 2)], ..Default::default() },
            Trashed {
                id: 21,
                when: now - d - h,
                folder: "Experiments".into(),
                folders: vec!["Experiments".into()],
                pages: ["Voice notes", "Gesture study", "Shader toys"]
                    .iter()
                    .enumerate()
                    .map(|(i, n)| page(14 + i as u64, "Experiments", n, 30 * d, i as i64))
                    .collect(),
            },
        ];
        l.serial = 30;
        // The active board: a note linked to two references, a sketch and a live shell.
        self.data.folder = build.clone();
        self.data.items.clear();
        let mut note = Item::new(1, NOTE, -610., -72., build.clone());
        note.body = "Keep the same navigation bar across both layouts. Match the spacing in the first reference.".into();
        self.data.items.push(note);
        let shots = Path::new(&build).join("capture-images");
        let _ = fs::create_dir_all(&shots);
        for (id, source, y) in [(2, "picker", -340.), (3, "paper", 24.)] {
            let mut item = Item::new(id, IMAGE, -275., y, build.clone());
            item.body = format!("Reference {id}.png");
            item.w = 430.;
            item.h = 315.;
            let img = image::open(Path::new(&build).join(format!("{source}.png"))).unwrap_or_else(|_| {
                image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(860, 554, |x, y| {
                    image::Rgba([240 - (y / 6) as u8, 232 - (x / 9) as u8, 200, 255])
                }))
            });
            let _ = img.save(shots.join(format!("{id}.png")));
            self.lib.images.insert(id, context::texture(ctx, img));
            self.data.items.push(item);
        }
        let mut shell = Item::new(4, 3, 270., -147., build.clone());
        shell.label = "Build shell".into();
        shell.w = 430.;
        shell.h = 300.;
        self.data.items.push(shell);
        let mut sketch = Item::new(5, SKETCH, 270., 215., build.clone());
        sketch.w = 430.;
        sketch.h = 300.;
        let rect = |x: f32, y: f32, w: f32, h: f32| vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]];
        sketch.lines = vec![
            rect(24., 20., 382., 44.),
            rect(36., 32., 60., 20.),
            rect(250., 34., 40., 16.),
            rect(298., 34., 40., 16.),
            rect(346., 34., 48., 16.),
            rect(24., 84., 230., 150.),
            rect(270., 84., 136., 68.),
            rect(270., 166., 136., 68.),
            vec![[48., 110.], [200., 110.]],
            vec![[48., 130.], [170., 130.]],
            vec![[48., 150.], [190., 150.]],
        ];
        self.data.items.push(sketch);
        self.data.links = vec![(1, 2), (1, 3), (2, 4), (3, 4), (5, 4)];
        self.data.next = 50;
        for (id, startup) in [(4, "Write-Output 'Build passed in 12.4 s'"), (40, "")] {
            if let Ok(t) = Terminal::open(3, Path::new(&build), ctx.clone(), false, startup) {
                self.terms.insert(id, t);
            }
        }
        // Captures render faster than PowerShell starts: wait for the shell's output.
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 10
            && self.terms.get(&4).is_some_and(|t| !t.visible_text().contains("Build passed in"))
        {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        match self.shot_mode() {
            "library" => {
                self.lib.trash_open = true;
                self.lib.menus += 1;
                self.lib.menu = Some(Menu { target: Target::Project(5), at: None, confirm: false, serial: self.lib.menus, born: false });
            }
            "search" => {
                self.lib.query = "in".into();
                self.lib.find = true;
            }
            "trash" => {
                self.data.library.closed = vec!["Archive".into(), "Research".into(), "Work".into()];
                self.lib.trash_open = true;
                self.lib.menus += 1;
                self.lib.menu = Some(Menu { target: Target::Trash(21), at: None, confirm: true, serial: self.lib.menus, born: false });
            }
            "rename" => {
                self.start_rename(Target::Folder("Work/Client A/Sprint 12".into()));
                self.lib.trash_open = true;
            }
            // Fonts exist only once frames run, so the export happens from the sidebar.
            "export" => self.lib.capture_export = true,
            _ => {}
        }
        self.fit(ctx.screen_rect());
    }
    /// Writes build/export-board.png for the `export` capture once the shell has output.
    fn capture_export(&mut self, ctx: &Context) {
        let build = format!("{}/build", crate::terminal::root());
        let shots = Path::new(&build).join("capture-images");
        let screens = self.screens(&self.data.items);
        let out = Path::new(&build).join("export-board.png");
        self.notice = match export::png(ctx, &self.data.items, &self.data.links, &shots, &screens)
            .and_then(|b| fs::write(&out, b).map_err(|e| e.to_string()))
        {
            Ok(()) => "Exported export-board.png".into(),
            Err(e) => format!("Export failed: {e}"),
        };
    }
}

/// The row being dragged, following the pointer.
fn ghost(ctx: &Context, d: &Drag, at: Pos2, data: &Book) {
    let (glyph, name) = match d {
        Drag::Project(id) => ("panels-top-left", data.entry(*id).map(|e| e.name).unwrap_or_default()),
        Drag::Folder(f) => ("folder", leaf(f).to_string()),
    };
    let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("library-ghost")));
    let th = t();
    let g = p.layout_no_wrap(name, FontId::proportional(13.), th.ink);
    let r = Rect::from_min_size(at + vec2(14., 8.), vec2(g.size().x.min(180.) + 40., 28.));
    elevated(&p, r, 8, th.raised, fade(th.accent, 0.6), 2);
    icon(&p, pos2(r.left() + 15., r.center().y), glyph, 14., th.accent);
    p.with_clip_rect(r.shrink(2.)).galley(pos2(r.left() + 29., r.center().y - g.size().y / 2.), g, th.ink);
}

pub fn short(name: &str, n: usize) -> String {
    if name.chars().count() > n {
        format!(
            "{}…",
            name.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    } else {
        name.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        let mut b = Book::default();
        b.init();
        for f in ["Work", "Work/Client A", "Work/Client A/Sprint 12", "Archive"] {
            b.library.folders.push(f.into());
        }
        for (g, name) in [("Work/Client A", "Landing"), ("Work/Client A/Sprint 12", "Checkout"), ("Work", "Roadmap"), ("Archive", "Old site")] {
            b.library.others.push(Page {
                group: g.into(),
                project: name.into(),
                items: vec![Item::new(b.next, NOTE, 0., 0., String::new()), Item::new(b.next + 1, 0, 0., 0., String::new())],
                links: vec![(b.next, b.next + 1)],
                ..Default::default()
            });
            b.next += 2;
        }
        b.normalize();
        b
    }
    fn id(b: &Book, name: &str) -> u64 {
        b.entries().into_iter().find(|e| e.name == name).unwrap().id
    }

    #[test]
    fn nested_folder_moves() {
        let mut b = book();
        b.library.closed = vec!["Work/Client A/Sprint 12".into()];
        assert_eq!(b.move_folder("Work/Client A", "Archive").unwrap(), "Archive/Client A");
        assert!(b.library.folders.contains(&"Archive/Client A/Sprint 12".to_string()));
        assert!(!b.library.folders.iter().any(|f| f.starts_with("Work/Client A")));
        assert_eq!(b.entry(id(&b, "Landing")).unwrap().group, "Archive/Client A");
        assert_eq!(b.entry(id(&b, "Checkout")).unwrap().group, "Archive/Client A/Sprint 12");
        assert_eq!(b.library.closed, vec!["Archive/Client A/Sprint 12".to_string()]);
        assert!(b.move_folder("Archive", "Archive/Client A/Sprint 12").is_err());
        assert!(b.move_folder("Archive", "Archive").is_err());
        // Name clash at the destination.
        b.add_folder("Work", "Client A").unwrap();
        assert!(b.move_folder("Archive/Client A", "Work").is_err());
        // To the top level and back.
        assert_eq!(b.move_folder("Archive/Client A/Sprint 12", "").unwrap(), "Sprint 12");
        assert_eq!(b.entry(id(&b, "Checkout")).unwrap().group, "Sprint 12");
        // Renames rewrite descendants and the active project's group.
        b.library.group = "Archive/Client A".into();
        assert_eq!(b.rename_folder("Archive", "Old").unwrap(), "Old");
        assert_eq!(b.library.group, "Old/Client A");
        assert!(b.rename_folder("Old", "Work").is_err());
        assert!(b.rename_folder("Old", "a/b").is_err());
        assert!(b.rename_folder("Old", "  ").is_err());
    }

    #[test]
    fn project_moves_and_order() {
        let mut b = book();
        let (road, land, old) = (id(&b, "Roadmap"), id(&b, "Landing"), id(&b, "Old site"));
        b.move_project(land, "Work", Some((road, false))).unwrap();
        b.move_project(old, "Work", Some((road, true))).unwrap();
        let mut list: Vec<Entry> = b.entries().into_iter().filter(|e| e.group == "Work").collect();
        sort_entries(&mut list);
        let names: Vec<_> = list.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Landing", "Roadmap", "Old site"]);
        assert!(b.move_project(land, "Nowhere", None).is_err());
        b.library.others.push(Page { group: "Archive".into(), project: "roadmap".into(), ..Default::default() });
        b.normalize();
        assert!(b.move_project(road, "Archive", None).is_err(), "case-insensitive clash");
        assert!(b.rename_project(land, "ROADMAP").is_err());
        b.rename_project(land, "  Launch  ").unwrap();
        assert_eq!(b.entry(land).unwrap().name, "Launch");
        assert!(b.rename_project(land, &"x".repeat(49)).is_err());
    }

    #[test]
    fn trash_and_restore() {
        let mut b = book();
        let road = id(&b, "Roadmap");
        let active = b.library.id;
        assert!(b.trash_project(active).is_err());
        let terms = b.trash_project(road).unwrap();
        assert_eq!(terms.len(), 1);
        assert!(b.entry(road).is_none());
        // Folder with a subfolder and two projects.
        b.library.closed.push("Work/Client A/Sprint 12".into());
        assert_eq!(b.trash_folder("Work/Client A").unwrap().len(), 2);
        assert!(!b.library.folders.iter().any(|f| f.starts_with("Work/Client A")));
        assert!(b.library.closed.is_empty());
        assert_eq!(b.library.trash.len(), 2);
        // Restoring after the parent was deleted recreates it.
        let work = b.library.trash[1].id;
        b.trash_folder("Work").unwrap();
        b.restore(work).unwrap();
        assert!(b.library.folders.contains(&"Work".to_string()));
        assert!(b.library.folders.contains(&"Work/Client A/Sprint 12".to_string()));
        assert_eq!(b.entry(id(&b, "Checkout")).unwrap().group, "Work/Client A/Sprint 12");
        // A name taken meanwhile gets a suffix.
        b.library.others.push(Page { group: "Work".into(), project: "Roadmap".into(), ..Default::default() });
        b.normalize();
        let first = b.library.trash.iter().find(|t| t.folder.is_empty()).unwrap().id;
        assert_eq!(b.restore(first).unwrap(), "Restored Roadmap (restored)");
        assert!(b.restore(first).is_err());
        // The active project's folder can't go while it is open.
        assert!(b.trash_folder("Personal").is_err());
        let rest = b.library.trash[0].id;
        assert!(b.purge(rest).is_some());
        assert!(b.library.trash.is_empty());
    }

    #[test]
    fn duplicate_copies_images() {
        let dir = Path::new(crate::terminal::root()).join(format!("build/qa-local/dup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut b = book();
        let land = id(&b, "Landing");
        let page = b.library.others.iter_mut().find(|p| p.id == land).unwrap();
        let img = Item::new(500, IMAGE, 0., 0., String::new());
        page.items.push(img);
        page.links.push((500, page.items[0].id));
        fs::write(dir.join("500.png"), b"png").unwrap();
        b.next = 600;
        let copy = b.duplicate(land, &dir).unwrap();
        let e = b.entry(copy).unwrap();
        assert_eq!(e.name, "Landing copy");
        assert_eq!(e.group, "Work/Client A");
        let page = b.library.others.iter().find(|p| p.id == copy).unwrap();
        assert_eq!(page.items.len(), 3);
        assert!(page.items.iter().all(|o| o.id >= 600));
        let new_img = page.items.iter().find(|o| o.kind == IMAGE).unwrap().id;
        assert_eq!(fs::read(dir.join(format!("{new_img}.png"))).unwrap(), b"png");
        assert_eq!(page.links.len(), 2);
        assert!(page.links.iter().all(|(a, c)| page.items.iter().any(|o| o.id == *a) && page.items.iter().any(|o| o.id == *c)));
        assert_eq!(b.duplicate(land, &dir).map(|i| b.entry(i).unwrap().name).unwrap(), "Landing copy 2");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn search_scores() {
        assert!(score("Navigation study", "nav").unwrap().0 > score("Canvas navigation", "nav").unwrap().0);
        assert_eq!(score("Navigation study", "nst").unwrap().1, vec![0, 11, 12]);
        assert!(score("Roadmap", "xyz").is_none());
        assert_eq!(score("Landing", "AND").unwrap().1, vec![1, 2, 3]);
    }

    /// Drives the real sidebar with synthesized input, like `canvas_workflow`.
    struct Rig {
        ctx: Context,
        app: App,
        r: Rect,
    }
    impl Rig {
        fn new() -> Self {
            let ctx = Context::default();
            let mut f = FontDefinitions::default();
            for name in ["bold", "lucide"] {
                f.families.insert(FontFamily::Name(name.into()), f.families[&FontFamily::Proportional].clone());
            }
            ctx.set_fonts(f);
            let dir = Path::new(crate::terminal::root()).join(format!("build/qa-local/sidebar-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let mut app = App::headless(&ctx, dir.join("library.json"));
            app.data = book();
            app.data.library.hidden = false;
            // A tall tree pane so the trash is visible without scrolling.
            app.data.library.split = 0.8;
            let mut rig = Rig { ctx, app, r: rr(0., 0., 1220., 770.) };
            rig.frame(vec![]);
            rig.frame(vec![]);
            rig
        }
        fn frame(&mut self, events: Vec<Event>) {
            let (app, r) = (&mut self.app, self.r);
            let _ = self.ctx.run(
                RawInput { screen_rect: Some(r), events, ..Default::default() },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| app.sidebar(ui, r, ctx));
                },
            );
        }
        fn idle(&mut self, n: usize) {
            for _ in 0..n {
                self.frame(vec![]);
            }
        }
        fn at(&self, t: &Target) -> Pos2 {
            self.app.lib.rects.get(t).unwrap_or_else(|| panic!("{t:?} not drawn")).center()
        }
        fn press(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button, pressed, modifiers: Modifiers::default() },
            ]);
        }
        fn click_with(&mut self, pos: Pos2, button: PointerButton) {
            self.frame(vec![Event::PointerMoved(pos)]);
            self.press(pos, button, true);
            self.press(pos, button, false);
        }
        fn click(&mut self, t: &Target) {
            let pos = self.at(t);
            self.click_with(pos, PointerButton::Primary);
        }
        fn key(&mut self, key: Key) {
            self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::default() }]);
            self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::default() }]);
        }
        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.frame(vec![Event::PointerMoved(from)]);
            self.press(from, PointerButton::Primary, true);
            for i in 1..=8 {
                self.frame(vec![Event::PointerMoved(from + (to - from) * (i as f32 / 8.))]);
            }
            self.press(to, PointerButton::Primary, false);
            self.idle(2);
        }
    }

    #[test]
    fn sidebar_rename_by_double_click() {
        let mut rig = Rig::new();
        let road = id(&rig.app.data, "Roadmap");
        let pos = rig.at(&Target::Project(road));
        rig.frame(vec![Event::PointerMoved(pos)]);
        for _ in 0..2 {
            rig.press(pos, PointerButton::Primary, true);
            rig.press(pos, PointerButton::Primary, false);
        }
        assert_eq!(rig.app.data.library.id, road, "first click opens the project");
        assert!(rig.app.lib.rename.is_some(), "double-click starts rename");
        rig.frame(vec![]);
        // The name is selected, so typing replaces it.
        rig.frame(vec![Event::Text("Q3 plan".into())]);
        rig.key(Key::Enter);
        assert!(rig.app.lib.rename.is_none());
        assert_eq!(rig.app.data.library.project, "Q3 plan");
        assert!(rig.app.lib.touched);
        // F2 renames the selection; Escape keeps the old name.
        rig.key(Key::F2);
        assert!(rig.app.lib.rename.is_some());
        rig.frame(vec![Event::Text("Nope".into())]);
        rig.key(Key::Escape);
        assert!(rig.app.lib.rename.is_none());
        assert_eq!(rig.app.data.library.project, "Q3 plan");
    }

    #[test]
    fn sidebar_search_and_collapse() {
        let mut rig = Rig::new();
        let check = id(&rig.app.data, "Checkout");
        assert!(rig.app.lib.rects.contains_key(&Target::Project(check)));
        // Collapse "Work": its projects disappear once the animation ends.
        rig.click(&Target::Folder("Work".into()));
        assert!(rig.app.data.library.closed.contains(&"Work".to_string()));
        rig.idle(20);
        assert!(!rig.app.lib.rects.contains_key(&Target::Project(check)));
        rig.click(&Target::Folder("Work".into()));
        rig.idle(20);
        assert!(rig.app.lib.rects.contains_key(&Target::Project(check)));
        // Search filters instantly and Enter opens the best match.
        rig.click(&Target::Ui("search"));
        rig.frame(vec![Event::Text("check".into())]);
        rig.frame(vec![]);
        assert_eq!(rig.app.lib.hits, vec![check]);
        rig.frame(vec![Event::Text("x".into())]);
        rig.frame(vec![]);
        assert!(rig.app.lib.hits.is_empty());
        rig.key(Key::Backspace);
        rig.frame(vec![]);
        assert_eq!(rig.app.lib.hits, vec![check]);
        rig.key(Key::Enter);
        assert_eq!(rig.app.data.library.id, check);
        assert!(rig.app.lib.query.is_empty());
    }

    #[test]
    fn sidebar_drag_menu_and_trash() {
        let mut rig = Rig::new();
        let (road, old) = (id(&rig.app.data, "Roadmap"), id(&rig.app.data, "Old site"));
        // Drag "Old site" onto the "Work" folder.
        let (from, to) = (rig.at(&Target::Project(old)), rig.at(&Target::Folder("Work".into())));
        rig.drag(from, to);
        assert_eq!(rig.app.data.entry(old).unwrap().group, "Work");
        // Drag a folder to the top level.
        let (from, to) = (rig.at(&Target::Folder("Work/Client A".into())), rig.at(&Target::Ui("root-head")));
        rig.drag(from, to);
        assert!(rig.app.data.library.folders.contains(&"Client A/Sprint 12".to_string()));
        // Right-click menu → Move to trash → confirm.
        let pos = rig.at(&Target::Project(road));
        rig.click_with(pos, PointerButton::Secondary);
        rig.idle(3);
        assert!(rig.app.lib.menu.is_some());
        rig.click(&Target::Ui("menu:trash"));
        rig.idle(2);
        rig.click(&Target::Ui("confirm"));
        assert!(rig.app.data.entry(road).is_none());
        assert_eq!(rig.app.data.library.trash.len(), 1);
        // Restore from the trash list.
        rig.idle(2);
        rig.click(&Target::Ui("trash"));
        rig.idle(20);
        let tid = rig.app.data.library.trash[0].id;
        let pos = rig.at(&Target::Trash(tid));
        rig.click_with(pos, PointerButton::Secondary);
        rig.idle(3);
        rig.click(&Target::Ui("menu:restore"));
        assert_eq!(rig.app.data.entry(road).unwrap().group, "Work");
        assert!(rig.app.data.library.trash.is_empty());
        // Header menu moves the library to the other side.
        rig.click(&Target::Ui("more"));
        rig.idle(3);
        rig.click(&Target::Ui("menu:side"));
        assert!(rig.app.data.library.right);
    }
}
