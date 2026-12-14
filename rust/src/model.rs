use super::*;
#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct Item {
    #[serde(default)]
    pub(crate) label: String,
    #[serde(default)]
    pub(crate) tint: usize,
    #[serde(default)]
    pub(crate) font: usize,
    #[serde(default)]
    pub(crate) monitor: bool,
    pub(crate) id: u64,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) kind: usize,
    pub(crate) folder: String,
    pub(crate) body: String,
    pub(crate) lines: Vec<Vec<[f32; 2]>>,
}
pub(crate) const SKETCH: usize = 4;
pub(crate) const NOTE: usize = 5;
impl Item {
    pub(crate) fn name(&self) -> &str {
        if !self.label.is_empty() {
            return &self.label;
        }
        if self.kind == 3 && workspace::split(&self.folder).is_some() {
            return "Bash";
        }
        match self.kind {
            SKETCH => "Sketch",
            NOTE => "Note",
            IMAGE => "Image",
            k => NAMES[k],
        }
    }
    pub(crate) fn new(id: u64, k: usize, x: f32, y: f32, folder: String) -> Self {
        let (w, h) = match k {
            NOTE => (238., 190.),
            SKETCH => (465., 338.),
            _ => (600., 412.),
        };
        Self {
            id,
            x,
            y,
            w,
            h,
            kind: k,
            folder,
            ..Default::default()
        }
    }
    pub(crate) fn image(&self) -> Result<Vec<u8>, String> {
        if self.lines.iter().all(|s| s.is_empty()) {
            return Err("Draw on the sketch before linking it.".into());
        }
        let mut pix = tiny_skia::Pixmap::new((self.w * 2.) as u32, ((self.h - 38.) * 2.) as u32)
            .ok_or("Invalid sketch size")?;
        pix.fill(tiny_skia::Color::from_rgba8(255, 251, 236, 255));
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(51, 51, 39, 255);
        let pen = tiny_skia::Stroke {
            width: 4.5,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        for line in &self.lines {
            if line.is_empty() {
                continue;
            }
            let mut path = tiny_skia::PathBuilder::new();
            path.move_to(line[0][0] * 2., line[0][1] * 2.);
            path.line_to(line[0][0] * 2. + 0.1, line[0][1] * 2.);
            for pt in line.iter().skip(1) {
                path.line_to(pt[0] * 2., pt[1] * 2.);
            }
            if let Some(path) = path.finish() {
                pix.stroke_path(&path, &paint, &pen, tiny_skia::Transform::identity(), None);
            }
        }
        pix.encode_png().map_err(|e| e.to_string())
    }
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Book {
    #[serde(default)]
    pub(crate) library: Library,
    pub(crate) items: Vec<Item>,
    pub(crate) links: Vec<(u64, u64)>,
    pub(crate) next: u64,
    pub(crate) folder: String,
}
impl Default for Book {
    fn default() -> Self {
        let folder = format!("{}/data/Projects/Sketchbook", crate::terminal::root());
        Self {
            library: Library::default(),
            items: vec![
                Item::new(1, SKETCH, -390., -152., folder.clone()),
                Item {
                    body: "Draw on the sheet, then open an agent. Use Link to connect the two."
                        .into(),
                    ..Item::new(2, NOTE, 114., -114., folder.clone())
                },
            ],
            links: vec![],
            next: 3,
            folder,
        }
    }
}
