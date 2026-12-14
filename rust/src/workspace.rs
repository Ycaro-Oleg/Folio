use super::*;
use std::os::windows::process::CommandExt;
pub const WSL: &str = "C:/Windows/System32/wsl.exe";
pub fn distribution_list() -> Vec<String> {
    let Ok(out) = std::process::Command::new(WSL)
        .args(["--list", "--quiet"])
        .creation_flags(0x08000000)
        .output()
    else {
        return vec![];
    };
    if !out.status.success() {
        return vec![];
    }
    let bytes = out.stdout;
    let raw = if bytes.contains(&0) {
        String::from_utf16_lossy(
            &bytes
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    raw.lines()
        .map(|v| v.trim_start_matches('\u{feff}').trim())
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}
pub fn split(s: &str) -> Option<(String, String)> {
    let v = s.replace('\\', "/");
    let mut parts = v.strip_prefix("//")?.splitn(3, '/');
    let host = parts.next()?;
    if !host.eq_ignore_ascii_case("wsl.localhost") && !host.eq_ignore_ascii_case("wsl$") {
        return None;
    }
    let distro = parts.next()?;
    if distro.is_empty() {
        return None;
    }
    Some((distro.into(), format!("/{}", parts.next().unwrap_or(""))))
}
pub fn unc(distro: &str, path: &str) -> String {
    format!(r"\\wsl.localhost\{}{}", distro, path.replace('/', r"\"))
}
pub fn linux_home(distro: &str) -> Result<String, String> {
    let out = std::process::Command::new(WSL)
        .args(["-d", distro, "--cd", "~", "--exec", "/bin/pwd"])
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| e.to_string())?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() && v.starts_with('/') {
        Ok(v)
    } else {
        Err("Could not open this WSL distribution".into())
    }
}
#[derive(Default)]
pub struct Setup {
    pub label: String,
    pub windows: String,
    pub linux: String,
    pub distro: String,
    pub distros: Vec<String>,
    pub wsl: bool,
    pub remember: bool,
    pub tab: usize,
    pub tint: usize,
    pub font: usize,
    pub canvas: bool,
    pub shell: String,
    pub monitor: bool,
    pub settings: bool,
}
impl Setup {
    fn new(folder: &str, settings: bool) -> Self {
        let distros = distribution_list();
        let target = split(folder);
        let mut res = Setup {
            windows: folder.to_string(),
            linux: "~".into(),
            distro: distros.first().cloned().unwrap_or_default(),
            distros,
            settings,
            remember: true,
            monitor: true,
            ..Default::default()
        };
        if let Some((d, p)) = target {
            res.distro = d;
            res.linux = p;
            res.wsl = true;
            res.windows = String::new();
        }
        res
    }
    pub fn path(&self) -> Result<String, String> {
        if self.wsl {
            if self.distro.is_empty() {
                return Err("No WSL distribution installed".into());
            }
            let mut path = self.linux.trim().to_string();
            if let Some((d, p)) = split(&path) {
                if d != self.distro {
                    return Err("Choose the matching distribution".into());
                }
                path = p;
            }
            if path == "~" || path.starts_with("~/") {
                path = linux_home(&self.distro)? + &path[1..];
            }
            if !path.starts_with('/') || path.contains('\\') || path.split('/').any(|s| s == "..") {
                return Err("Use an absolute Linux path, such as /home/user/project".into());
            }
            Ok(unc(&self.distro, &path))
        } else {
            let win = self.windows.trim();
            if split(win).is_some() {
                return Err("Select WSL to work in this Linux folder".into());
            }
            if !Path::new(win).is_absolute() {
                return Err("Choose a Windows folder".into());
            }
            Ok(win.to_string())
        }
    }
    fn browse(&mut self) -> Result<(), String> {
        let mut start = self.path().unwrap_or_default();
        if self.wsl && !Path::new(&start).is_dir() {
            start = unc(&self.distro, &linux_home(&self.distro)?);
        }
        let mut dlg = rfd::FileDialog::new().set_title("Choose the project root");
        if Path::new(&start).is_dir() {
            dlg = dlg.set_directory(&start);
        }
        if let Some(p) = dlg.pick_folder() {
            let full = p.to_string_lossy().to_string();
            if let Some((d, path)) = split(&full) {
                self.wsl = true;
                self.distro = d;
                self.linux = path;
            } else if self.wsl {
                let normalized = full.replace('\\', "/");
                if normalized.as_bytes().get(1) == Some(&b':') {
                    self.linux = format!(
                        "/mnt/{}{}",
                        normalized[..1].to_lowercase(),
                        &normalized[2..]
                    );
                } else {
                    return Err("Select a Linux folder or a mounted drive".into());
                }
            } else {
                self.windows = full
            }
        }
        Ok(())
    }
}
pub fn apply_binding(data: &mut Book, file: &Path) -> Result<bool, String> {
    if !file.exists() {
        return Ok(false);
    }
    #[derive(Deserialize)]
    struct Binding {
        project: String,
        group: String,
        previous: String,
        target: String,
    }
    let v: Binding = serde_json::from_slice(&fs::read(file).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut changed = false;
    let mut apply = |group: &str, name: &str, folder: &mut String| {
        if group == v.group && name == v.project && folder == &v.previous {
            *folder = v.target.clone();
            changed = true;
        }
    };
    apply(&data.library.group, &data.library.project, &mut data.folder);
    for p in &mut data.library.others {
        apply(&p.group, &p.project, &mut p.folder)
    }
    Ok(changed)
}
const BG: Color32 = Color32::from_rgb(28, 29, 32);
const FIELD: Color32 = Color32::from_rgb(36, 37, 41);
const FG: Color32 = Color32::from_rgb(246, 246, 249);
const DIM: Color32 = Color32::from_rgb(176, 178, 189);
const BLUE: Color32 = Color32::from_rgb(81, 167, 255);
const HAIR: Color32 = Color32::from_rgb(59, 60, 67);
fn action(ui: &mut Ui, r: Rect, s: &str, ic: &str, on: bool) -> bool {
    let h = ui
        .interact(
            r,
            ui.id().with((s, r.left() as i32, r.top() as i32)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let t = ui
        .ctx()
        .animate_bool_with_time(h.id.with("over"), h.hovered(), 0.1);
    let p = ui.painter();
    let b = r.shrink(if h.is_pointer_button_down_on() {
        1.5
    } else {
        0.
    });
    p.rect_filled(
        b,
        8,
        if on {
            Color32::from_rgb(57, 59, 66)
        } else {
            Color32::from_white_alpha((t * 20.) as u8)
        },
    );
    if h.has_focus() {
        p.rect_stroke(b, 8, (1., BLUE), StrokeKind::Inside);
    }
    let c = if on || h.hovered() { FG } else { DIM };
    if !ic.is_empty() {
        icon(
            p,
            b.center() - vec2(0., 10.),
            ic,
            22.,
            if on { BLUE } else { c },
        )
    }
    p.text(
        b.center() + vec2(0., if ic.is_empty() { 0. } else { 14. }),
        Align2::CENTER_CENTER,
        s,
        FontId::proportional(if ic.is_empty() { 14. } else { 13. }),
        c,
    );
    h.clicked()
}
fn edit(ui: &mut Ui, r: Rect, val: &mut String, hint: &str) {
    let p = ui.painter().clone();
    p.rect(r, 8, FIELD, (1., HAIR), StrokeKind::Inside);
    let h = ui.put(
        r.shrink2(vec2(10., 6.)),
        TextEdit::singleline(val)
            .frame(false)
            .hint_text(RichText::new(hint).color(DIM))
            .text_color(FG)
            .font(FontId::proportional(14.)),
    );
    if h.has_focus() {
        p.rect_stroke(r, 8, (1.5, BLUE), StrokeKind::Inside);
    }
}
fn toggle(ui: &mut Ui, r: Rect, label: &str, value: &mut bool) {
    let h = ui
        .interact(r, Id::new(label), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if h.clicked() {
        *value = !*value;
    }
    let a = ui
        .ctx()
        .animate_bool_with_time(h.id.with("slide"), *value, 0.14);
    let p = ui.painter();
    text(p, r.left_center(), label, 14., FG, true);
    let b = Rect::from_center_size(r.right_center() - vec2(20., 0.), vec2(40., 22.));
    p.rect_filled(
        b,
        11,
        if *value {
            Color32::from_rgb(25, 127, 234)
        } else {
            HAIR
        },
    );
    p.circle_filled(b.left_center() + vec2(11. + 18. * a, 0.), 8., FG);
}
pub const TINT: [Color32; 5] = [
    GREEN,
    Color32::from_rgb(63, 108, 185),
    Color32::from_rgb(147, 85, 169),
    Color32::from_rgb(194, 94, 49),
    Color32::from_rgb(74, 80, 83),
];
impl App {
    pub fn open_setup(&mut self, settings: bool) {
        self.reset();
        self.setup = Setup::new(&self.data.folder, settings);
        self.chosen = 0;
        self.dialog = Some(Dialog::Add);
    }
    fn confirm_setup(&mut self, ctx: &Context) -> Result<(), String> {
        let folder = self.setup.path()?;
        if !Path::new(&folder).is_dir() {
            return Err("Folder unavailable. Browse to an existing project root.".into());
        }
        if self.setup.settings {
            self.data.folder = folder;
            self.dirty = true;
            self.dialog = None;
            self.notice = "Project folder saved for future terminals".into();
            return Ok(());
        }
        self.add(self.chosen, ctx)?;
        if self.setup.remember {
            self.data.folder = folder;
        }
        Ok(())
    }
    pub fn setup_modal(&mut self, ctx: &Context, r: Rect) {
        let size = vec2(500., if self.setup.settings { 332. } else { 552. });
        let at = r.center() - size / 2.;
        ctx.layer_painter(LayerId::new(Order::Middle, Id::new("shade")))
            .rect_filled(r, 0, Color32::from_black_alpha(110));
        Area::new(Id::new("new-terminal")).order(Order::Foreground).movable(false).fixed_pos(at).show(ctx,|ui|{
 ui.set_min_size(size);
 let root=ui.min_rect().min;
 let f=|x,y,w,h|Rect::from_min_size(root+vec2(x,y),vec2(w,h));
 let at=|x,y|root+vec2(x,y);
 let p=ui.painter().clone();
 surface(&p,f(0.,0.,size.x,size.y),17,BG,HAIR);
 p.line_segment([at(0.,49.),at(500.,49.)],(1.,HAIR));
 let settings=self.setup.settings;
 if action(ui,f(9.,6.,70.,36.),"Cancel","",false)||ctx.input(|i|i.key_pressed(Key::Escape)){self.dialog=None;self.reset();return}
 p.text(at(250.,24.),Align2::CENTER_CENTER,if settings{"Project folder"}else{"New terminal"},FontId::new(17.,FontFamily::Name("bold".into())),FG);
 let go=ui.interact(f(413.,6.,77.,36.),Id::new("create"),Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
 p.text(go.rect.center(),Align2::CENTER_CENTER,if settings{"Save"}else{"Create"},FontId::new(15.,FontFamily::Name("bold".into())),if go.hovered(){FG}else{BLUE});
 let m=&mut self.setup;
 let names=["Claude Code","Codex","Gemini","Shell"];
 if !settings{
 text(&p,at(19.,69.),"QUICK START",11.,DIM,true);
 for(k,i)in ["asterisk","brain","sparkle","square-terminal"].iter().enumerate(){
 if action(ui,f(16.+118.*k as f32,84.,114.,61.),names[k],i,self.chosen==k){self.chosen=k;self.notice.clear();}
 }
 p.rect_filled(f(17.,157.,466.,35.),9,Color32::from_gray(18));
 for(i,name)in ["Details","Appearance","Agent"].iter().enumerate(){
 if action(ui,f(19.+154.*i as f32,159.,154.,31.),name,"",m.tab==i){m.tab=i;self.notice.clear();}
 }
 }
 if settings||m.tab==0{
 let y=if settings{114.}else{335.};
 if settings{
 text(&p,at(20.,75.),&short(&self.data.library.project,42),16.,FG,true);
 text(&p,at(20.,95.),"New terminals inherit this folder. Active sessions stay where they are.",13.,DIM,false);
 }else{
 text(&p,at(20.,215.),"Terminal name",13.,DIM,true);
 edit(ui,f(19.,231.,462.,36.),&mut m.label,names[self.chosen]);
 text(&p,at(20.,285.),"Command",13.,DIM,true);
 if self.chosen==3{edit(ui,f(19.,299.,462.,34.),&mut m.shell,if m.wsl{"bash · optional startup command"}else{"PowerShell · optional startup command"});}
 else{p.rect(f(19.,299.,462.,34.),8,FIELD,(1.,HAIR),StrokeKind::Inside);text(&p,at(30.,316.),["claude","codex","gemini"][self.chosen],14.,FG,false);}
 }
 text(&p,at(20.,y+25.),"Run in",14.,FG,true);
 p.rect_filled(f(221.,y+9.,260.,33.),8,Color32::from_gray(18));
 if action(ui,f(223.,y+11.,128.,29.),"Windows","",!m.wsl){m.wsl=false;self.notice.clear();}
 if action(ui,f(351.,y+11.,128.,29.),"WSL","",m.wsl){m.wsl=true;self.notice.clear();}
 if m.wsl{
 text(&p,at(20.,y+61.),"Distribution",13.,DIM,false);
 ui.scope_builder(UiBuilder::new().max_rect(f(221.,y+46.,260.,32.)),|ui|{
 ui.visuals_mut().clone_from(&Visuals::dark());ui.spacing_mut().interact_size.y=29.;
 ComboBox::from_id_salt("distro").width(260.).selected_text(if m.distro.is_empty(){"No distributions found"}else{&m.distro}).show_ui(ui,|ui|{for d in &m.distros{if ui.selectable_value(&mut m.distro,d.clone(),d).changed(){m.linux="~".into();}}});
 });
 }else{text(&p,at(20.,y+61.),"Local Windows process",13.,DIM,false);}
 text(&p,at(20.,y+91.),"Working directory",13.,DIM,true);
 edit(ui,f(19.,y+105.,361.,36.),if m.wsl{&mut m.linux}else{&mut m.windows},if m.wsl{"/home/user/project"}else{"Choose a folder"});
 if action(ui,f(386.,y+105.,95.,36.),"    Browse…","",true){self.notice=m.browse().err().unwrap_or_default();}
 icon(&p,at(400.,y+123.),"folder-open",15.,FG);
 if !settings{toggle(ui,f(20.,y+149.,460.,27.),"Use as project default",&mut m.remember);}
 else{text(&p,at(20.,y+167.),"Choose the repository root containing your code and project instructions.",13.,DIM,false);}
 }else if m.tab==1{
 text(&p,at(20.,226.),"Terminal accent",15.,FG,true);
 for(i,c)in TINT.iter().enumerate(){
 let q=f(17.+54.*i as f32,250.,46.,46.);p.circle_filled(q.center(),17.,*c);
 if ui.interact(q,Id::new(("tint",i)),Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked(){m.tint=i;}
 if m.tint==i{icon(&p,q.center(),"check",18.,FG);}
 }
 text(&p,at(20.,327.),"Terminal text",15.,FG,true);
 for(i,s)in ["Regular","Large","Extra large"].iter().enumerate(){if action(ui,f(19.+155.*i as f32,346.,151.,36.),s,"",m.font==i){m.font=i;}}
 p.rect_filled(f(19.,404.,462.,89.),12,FIELD);p.rect_filled(f(19.,404.,5.,89.),2,TINT[m.tint]);
 p.text(at(43.,447.),Align2::LEFT_CENTER,format!("$ {}",names[self.chosen]),FontId::monospace(13.+2.*m.font as f32),FG);
 }else{
 toggle(ui,f(20.,215.,458.,38.),"Show terminal activity",&mut m.monitor);
 text(&p,at(20.,265.),"A dot in the title bar lights up when new output arrives.",13.,DIM,false);
 if self.chosen<3{
 toggle(ui,f(20.,308.,458.,38.),"Canvas access",&mut m.canvas);
 text(&p,at(20.,365.),"Allow this agent to read and edit the active project board.",13.,DIM,false);
 text(&p,at(20.,388.),"Images are shared on request. Terminal text stays private.",13.,DIM,false);
 text(&p,at(20.,411.),"Toggle access later using the panel icon on the terminal.",13.,DIM,false);
 }else{text(&p,at(20.,320.),"Shell sessions accept input directly in the terminal.",14.,FG,false);}
 }
 if !self.notice.is_empty(){text(&p,at(20.,size.y-20.),&short(&self.notice,66),13.,Color32::LIGHT_RED,false);}
 if go.clicked(){if let Err(e)=self.confirm_setup(ctx){self.notice=e;}ctx.request_repaint();}
 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn targets_roundtrip() {
        let unc_path = unc("Ubuntu-24.04", "/home/dev/Project Files");
        let (d, p) = split(&unc_path).unwrap();
        assert_eq!(d, "Ubuntu-24.04");
        assert_eq!(p, "/home/dev/Project Files");
        assert_eq!(split(r"\\wsl$\Ubuntu\home\dev").unwrap().1, "/home/dev");
        assert!(split("U:/source/project").is_none());
        let mut m = Setup {
            distro: d,
            linux: p,
            wsl: true,
            windows: "U:/Windows Project".into(),
            ..Default::default()
        };
        assert_eq!(m.path().unwrap(), unc_path);
        m.wsl = false;
        assert_eq!(m.path().unwrap(), "U:/Windows Project");
        m.wsl = true;
        m.linux = "../other".into();
        assert!(m.path().is_err());
    }
    #[test]
    fn project_default_survives_switch_and_restart() {
        let mut b = Book::default();
        b.init();
        let target = unc("Ubuntu", "/home/user/app");
        let temp = std::env::temp_dir().join(format!("binding-{}.json", std::process::id()));
        fs::write(&temp,serde_json::to_vec(&serde_json::json!({"project":b.library.project,"group":b.library.group,"previous":b.folder,"target":target})).unwrap()).unwrap();
        b.library.others.push(library::Page::default());
        b.switch(0);
        assert!(apply_binding(&mut b, &temp).unwrap());
        assert_ne!(b.folder, target);
        let mut restored: Book = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        restored.switch(0);
        assert_eq!(restored.folder, target);
        restored.folder = "U:/changed".into();
        assert!(!apply_binding(&mut restored, &temp).unwrap());
        fs::remove_file(temp).unwrap();
    }
}
