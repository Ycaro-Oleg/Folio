//! Settings popover under the gear in the top bar: theme, motion, interface scale and minimap.
use super::*;
use theme::Btn;

/// Popover size in points.
pub(crate) const SIZE: Vec2 = vec2(304., 404.);

impl App {
    pub(crate) fn settings_ui(&mut self, ctx: &Context, r: Rect) {
        let open = self.ux.settings && self.dialog.is_none();
        let th = t();
        let anchor = self.ux.settings_anchor.unwrap_or(rr(r.width() - 199., 11., 36., 36.));
        let (w, h) = (SIZE.x, SIZE.y);
        let rect = Rect::from_min_size(
            pos2((anchor.right() - w).clamp(8., (r.width() - w - 8.).max(8.)), TOPBAR + 6.),
            vec2(w, h),
        );
        if open {
            // The board is disabled while the popover is open, so any press outside it
            // (the gear included) just closes it.
            if ctx.input(|i| i.pointer.any_pressed())
                && ctx.pointer_interact_pos().is_some_and(|q| !rect.contains(q))
            {
                self.ux.settings = false;
            }
            let mut picked_theme = None;
            let mut picked_motion = None;
            let mut picked_scale = None;
            let mut minimap = false;
            let mut help = false;
            let mut folder = false;
            let system = self.ux.system_reduced.unwrap_or(false);
            let (dark, motion_pref, mm) = (self.ux.prefs.dark, self.ux.prefs.motion, self.ux.prefs.minimap);
            let step = self.ux.prefs.scale_step();
            let (want, now) = (ux::SCALES[step], self.ux.scale_now);
            Area::new(Id::new("settings"))
                .order(Order::Foreground)
                .fixed_pos(rect.min)
                .constrain(false)
                .show(ctx, |ui| {
                    ui.set_min_size(rect.size());
                    let p = ui.painter().clone();
                    elevated(&p, rect, 16, th.raised, th.line_soft, 2);
                    let x = rect.left() + 16.;
                    let at = |y: f32| rect.top() + y;
                    let full = w - 32.;
                    text(&p, pos2(x, at(24.)), "Settings", 15., th.ink, true);
                    keys(&p, pos2(rect.right() - 16., at(24.)), &["Ctrl", ","], &th);
                    label(&p, pos2(x, at(56.)), Align2::LEFT_CENTER, "Theme", 12.5, th.muted, true);
                    picked_theme = theme::segmented(
                        ui,
                        Rect::from_min_size(pos2(x, at(68.)), vec2(full, 34.)),
                        &[("sun", "Paper"), ("moon", "Night paper")],
                        dark as usize,
                        "settings-theme",
                    );
                    label(&p, pos2(x, at(122.)), Align2::LEFT_CENTER, "Motion", 12.5, th.muted, true);
                    picked_motion = theme::segmented(
                        ui,
                        Rect::from_min_size(pos2(x, at(134.)), vec2(full, 34.)),
                        &[("monitor", "Auto"), ("accessibility", "Reduce"), ("sparkles", "Full")],
                        motion_pref.min(2) as usize,
                        "settings-motion",
                    );
                    let caption = match motion_pref {
                        0 => format!(
                            "Follows Windows animation effects (now {}).",
                            if system { "off" } else { "on" }
                        ),
                        1 => "Transitions jump straight to their end state.".into(),
                        _ => "Animations play even if Windows turns them off.".into(),
                    };
                    label(&p, pos2(x, at(184.)), Align2::LEFT_CENTER, &caption, 12., th.muted, false);
                    label(&p, pos2(x, at(218.)), Align2::LEFT_CENTER, "Interface scale", 12.5, th.muted, true);
                    picked_scale = theme::segmented(
                        ui,
                        Rect::from_min_size(pos2(x, at(230.)), vec2(full, 34.)),
                        &[("", "90%"), ("", "100%"), ("", "110%"), ("", "125%")],
                        step,
                        "settings-scale",
                    );
                    let pct = |s: f32| (s * 100.).round() as i32;
                    let (scale_caption, warn) = if (now - want).abs() > 0.005 {
                        (format!("Showing {}% until the window is larger.", pct(now)), true)
                    } else {
                        ("Ctrl+= and Ctrl+- change it, Ctrl+0 resets.".to_string(), false)
                    };
                    if warn {
                        icon(&p, pos2(x + 6., at(280.)), "info", 13., th.muted);
                    }
                    let cx = if warn { x + 18. } else { x };
                    label(&p, pos2(cx, at(280.)), Align2::LEFT_CENTER, &scale_caption, 12., th.muted, false);
                    p.line_segment([pos2(rect.left() + 12., at(302.)), pos2(rect.right() - 12., at(302.))], (1., th.line_soft));
                    let row = Rect::from_min_size(pos2(x, at(308.)), vec2(full, 36.));
                    icon(&p, pos2(x + 8., row.center().y), "map", 15., th.muted);
                    text(&p, pos2(x + 26., row.center().y), "Minimap", 14., th.ink, false);
                    minimap = theme::switch(ui, row, mm, "settings-minimap");
                    p.line_segment([pos2(rect.left() + 12., at(350.)), pos2(rect.right() - 12., at(350.))], (1., th.line_soft));
                    let half = (full - 8.) / 2.;
                    help = Btn::new("keyboard", "Shortcuts")
                        .tip("Keyboard shortcuts")
                        .key("?")
                        .radius(10)
                        .sizes(15., 13.)
                        .show(ui, Rect::from_min_size(pos2(x, at(358.)), vec2(half, 32.)))
                        .clicked();
                    folder = Btn::new("folder-open", "Project folder")
                        .tip("Project folder")
                        .hint("Where new terminals start")
                        .radius(10)
                        .sizes(15., 13.)
                        .show(ui, Rect::from_min_size(pos2(x + half + 8., at(358.)), vec2(half, 32.)))
                        .clicked();
                });
            if let Some(i) = picked_theme {
                self.ux.prefs.dark = i == 1;
                self.ux.save();
                self.sync_theme(ctx);
            }
            if let Some(i) = picked_motion {
                self.ux.prefs.motion = i as u8;
                self.ux.save();
            }
            if let Some(i) = picked_scale {
                self.set_scale(ctx, i, false);
            }
            if minimap {
                self.ux.prefs.minimap = !self.ux.prefs.minimap;
                self.ux.save();
            }
            if help {
                self.ux.settings = false;
                self.ux.help = true;
            }
            if folder {
                self.ux.settings = false;
                self.open_setup(true);
            }
        }
        let mut fx = std::mem::take(&mut self.ux.settings_fx);
        fx.run(
            ctx,
            "settings-fx",
            open,
            rect.right_top(),
            &[LayerId::new(Order::Foreground, Id::new("settings"))],
            0.95,
            0.14,
            0.1,
        );
        self.ux.settings_fx = fx;
    }
}
