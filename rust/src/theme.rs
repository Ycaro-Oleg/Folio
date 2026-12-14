use super::*;
pub(crate) const PAPER: Color32 = Color32::from_rgb(249, 240, 211);
pub(crate) const CARD: Color32 = Color32::from_rgb(255, 251, 236);
pub(crate) const INK: Color32 = Color32::from_rgb(51, 51, 39);
pub(crate) const SOFT: Color32 = Color32::from_rgb(108, 102, 81);
pub(crate) const LINE: Color32 = Color32::from_rgb(211, 199, 162);
pub(crate) const GREEN: Color32 = Color32::from_rgb(29, 94, 73);
pub(crate) const HOVER: Color32 = Color32::from_rgb(238, 230, 202);
pub(crate) fn rr(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub(crate) fn text(p: &Painter, at: Pos2, s: &str, size: f32, col: Color32, bold: bool) {
    p.text(
        at,
        Align2::LEFT_CENTER,
        s,
        FontId::new(
            size,
            if bold {
                FontFamily::Name("bold".into())
            } else {
                FontFamily::Proportional
            },
        ),
        col,
    );
}
pub(crate) fn icon(p: &Painter, at: Pos2, s: &str, size: f32, col: Color32) {
    static CODES: OnceLock<HashMap<String, u32>> = OnceLock::new();
    let map = CODES
        .get_or_init(|| serde_json::from_str(include_str!("../assets/codepoints.json")).unwrap());
    let ch = char::from_u32(*map.get(s).unwrap_or(&57400)).unwrap();
    p.text(
        at,
        Align2::CENTER_CENTER,
        ch,
        FontId::new(size, FontFamily::Name("lucide".into())),
        col,
    );
}
pub(crate) fn surface(p: &Painter, r: Rect, rad: u8, c: Color32, edge: Color32) {
    for i in 1..=6 {
        p.rect_filled(
            r.translate(vec2(0., 3.)).expand(i as f32 * 1.4),
            rad,
            Color32::from_black_alpha(3),
        );
    }
    p.rect(r, rad, c, Stroke::new(1_f32, edge), StrokeKind::Inside);
}
pub(crate) fn btn(ui: &mut Ui, r: Rect, ic: &str, title: &str, tip: &str, active: bool) -> bool {
    let res = ui
        .interact(
            r,
            ui.id().with((ic, tip, r.min.x as i32, r.min.y as i32)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let hover = ui
        .ctx()
        .animate_bool_with_time(res.id.with(1), res.hovered(), 0.11);
    let down =
        ui.ctx()
            .animate_bool_with_time(res.id.with(2), res.is_pointer_button_down_on(), 0.07);
    let r = r.shrink(down * 1.5);
    let p = ui.painter();
    let col = if active { CARD } else { INK };
    p.rect_filled(
        r,
        15,
        if active {
            GREEN
        } else {
            Color32::from_black_alpha((hover * 17.) as u8)
        },
    );
    if active {
        p.rect_filled(r, 15, Color32::from_white_alpha((hover * 25.) as u8));
    }
    if res.has_focus() {
        p.rect_stroke(r, 15, (1., LINE), StrokeKind::Inside);
    }
    if title.is_empty() {
        icon(p, r.center(), ic, 17., col);
    } else if ic.is_empty() {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            title,
            FontId::proportional(14.),
            col,
        );
    } else {
        icon(p, r.left_center() + vec2(18., 0.), ic, 16., col);
        text(p, r.left_center() + vec2(33., 0.), title, 14., col, true);
    }
    let clicked = res.clicked();
    if !tip.is_empty() {
        res.on_hover_text(tip);
    }
    clicked
}
pub(crate) fn grain(ctx: &Context) -> TextureHandle {
    let mut pix = Vec::new();
    let mut seed = 35u32;
    for y in 0..384 {
        for x in 0..384 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = (seed >> 29) as i16 - 4
                + if y % 29 == 4 && (x / 5) % 7 == 0 {
                    -6
                } else {
                    0
                };
            pix.push(Color32::from_rgb(
                (245 + n) as u8,
                (235 + n) as u8,
                (204 + n) as u8,
            ));
        }
    }
    ctx.load_texture(
        "cotton",
        ColorImage {
            size: [384, 384],
            pixels: pix,
        },
        TextureOptions {
            wrap_mode: TextureWrapMode::Repeat,
            ..TextureOptions::LINEAR
        },
    )
}
