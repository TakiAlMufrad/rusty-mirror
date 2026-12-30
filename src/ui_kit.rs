//! Rusty Mirror design system: graphite neutrals, one sky-blue accent, Inter 400/500,
//! hairline borders, no glows. Follows the "unslop" guidelines by Damir Sokolovsky (CC BY 4.0).

use eframe::egui::{
    self, epaint, pos2, vec2, Color32, CursorIcon, FontFamily, FontId, Rect, Response, RichText, Sense, Shape, Stroke, Ui,
};

// ---------- palette (graphite ramp) ----------
pub const SIDEBAR: Color32 = Color32::from_rgb(15, 15, 16);
pub const BG: Color32 = Color32::from_rgb(20, 20, 21);
pub const SURFACE: Color32 = Color32::from_rgb(25, 25, 27);
pub const SURFACE_HI: Color32 = Color32::from_rgb(35, 35, 37);
pub const INPUT_BG: Color32 = Color32::from_rgb(15, 15, 16);
pub const BORDER: Color32 = Color32::from_rgb(41, 41, 44); // primary text at ~8%
pub const BORDER_HI: Color32 = Color32::from_rgb(54, 54, 57); // ~12%
pub const TEXT: Color32 = Color32::from_rgb(237, 237, 237);
pub const MUTED: Color32 = Color32::from_rgb(161, 161, 166); // secondary text
pub const FAINT: Color32 = Color32::from_rgb(133, 133, 139); // muted text and icons
pub const ACCENT: Color32 = Color32::from_rgb(92, 170, 255); // sky blue, used rarely
pub const SUCCESS: Color32 = Color32::from_rgb(76, 195, 138);
pub const WARN: Color32 = Color32::from_rgb(214, 162, 67);
pub const DANGER: Color32 = Color32::from_rgb(229, 72, 77);
pub const INFO: Color32 = ACCENT;
const ON_LIGHT: Color32 = Color32::from_rgb(20, 20, 21);

fn fam(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}
/// Medium (500) weight.
pub fn semi(t: &str, size: f32, c: Color32) -> RichText {
    RichText::new(t).font(FontId::new(size, fam("medium"))).color(c)
}
pub fn txt(t: &str, size: f32, c: Color32) -> RichText {
    RichText::new(t).font(FontId::proportional(size)).color(c)
}
pub fn mono(t: &str, size: f32, c: Color32) -> RichText {
    RichText::new(t).font(FontId::monospace(size)).color(c)
}
pub fn heading(t: &str, size: f32) -> RichText {
    RichText::new(t).font(FontId::new(size, fam("display"))).color(TEXT)
}
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}
fn lerp_c(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub fn install_theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), egui::FontData::from_static(include_bytes!("../fonts/Inter-Regular.ttf")));
    fonts.font_data.insert("inter-medium".into(), egui::FontData::from_static(include_bytes!("../fonts/Inter-Medium.ttf")));
    fonts.font_data.insert("inter-display".into(), egui::FontData::from_static(include_bytes!("../fonts/InterDisplay-Medium.ttf")));
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let fallback: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (family, first) in [(FontFamily::Proportional, "inter"), (fam("medium"), "inter-medium"), (fam("display"), "inter-display")] {
        let mut v = vec![first.to_string()];
        v.extend(fallback.iter().cloned());
        fonts.families.insert(family, v);
    }
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = SURFACE_HI;
    v.window_stroke = Stroke::new(1.0, BORDER_HI);
    v.window_rounding = egui::Rounding::same(10.0);
    v.menu_rounding = egui::Rounding::same(10.0);
    v.popup_shadow = epaint::Shadow { offset: vec2(0.0, 8.0), blur: 24.0, spread: 0.0, color: Color32::from_black_alpha(110) };
    v.window_shadow = v.popup_shadow;
    v.extreme_bg_color = SURFACE_HI;
    v.faint_bg_color = SURFACE;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    v.slider_trailing_fill = true;
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT);
    let r = egui::Rounding::same(8.0);
    for (w, fill, stroke, fg) in [
        (&mut v.widgets.noninteractive, SURFACE, BORDER, MUTED),
        (&mut v.widgets.inactive, SURFACE_HI, BORDER, TEXT),
        (&mut v.widgets.hovered, Color32::from_rgb(44, 44, 47), BORDER_HI, TEXT),
        (&mut v.widgets.active, Color32::from_rgb(50, 50, 53), BORDER_HI, TEXT),
        (&mut v.widgets.open, SURFACE_HI, BORDER_HI, TEXT),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, stroke);
        w.fg_stroke = Stroke::new(1.5, fg);
        w.rounding = r;
        w.expansion = 0.0;
    }
    ctx.set_visuals(v);

    let mut st = (*ctx.style()).clone();
    st.spacing.item_spacing = vec2(8.0, 8.0);
    st.spacing.button_padding = vec2(12.0, 8.0);
    st.spacing.interact_size.y = 32.0;
    st.spacing.scroll = egui::style::ScrollStyle::floating();
    st.interaction.selectable_labels = false;
    st.animation_time = 0.16;
    st.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
    st.text_styles.insert(egui::TextStyle::Button, FontId::new(13.0, fam("medium")));
    st.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
    st.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(12.0));
    ctx.set_style(st);
}

/// Rounded rect with a gradient (tessellate, then recolor vertices). Only used for small
/// tone shifts inside one neutral, never hue to hue.
pub fn gradient_rect(ui: &Ui, rect: Rect, rounding: f32, a: Color32, b: Color32, vertical: bool) {
    let shape = Shape::rect_filled(rect, rounding, Color32::WHITE);
    let ppp = ui.ctx().pixels_per_point();
    let tex = ui.fonts(|f| f.font_image_size());
    let mut tess = epaint::Tessellator::new(ppp, epaint::TessellationOptions::default(), tex, vec![]);
    let mut mesh = epaint::Mesh::default();
    tess.tessellate_shape(shape, &mut mesh);
    for vtx in &mut mesh.vertices {
        let t = if vertical {
            ((vtx.pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0)
        } else {
            ((vtx.pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0)
        };
        let alpha = vtx.color.a() as f32 / 255.0;
        vtx.color = lerp_c(a, b, t).gamma_multiply(alpha);
    }
    ui.painter().add(Shape::mesh(mesh));
}

/// Captions and labels carry no trailing period (but keep "...").
pub fn cap(t: &str) -> &str {
    if t.ends_with('.') && !t.ends_with("..") { &t[..t.len() - 1] } else { t }
}

// ---------- layout pieces ----------
pub fn page_header(ui: &mut Ui, title: &str, sub: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(heading(title, 28.0));
        ui.label(txt(cap(sub), 14.0, MUTED));
    });
}

pub fn section_label(ui: &mut Ui, t: &str) {
    ui.label(semi(t, 13.0, MUTED));
    ui.add_space(4.0);
}

fn card_frame(margin: f32, rounding: f32) -> egui::Frame {
    egui::Frame::none().fill(SURFACE).stroke(Stroke::new(1.0, BORDER)).rounding(rounding).inner_margin(egui::Margin::same(margin))
}

pub fn surface(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    card_frame(20.0, 12.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
}

pub fn surface_flush(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    card_frame(0.0, 12.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui)
    });
}

/// The one rich card on a page. Same neutral surface, a little more room.
pub fn hero(ui: &mut Ui, _live: bool, add: impl FnOnce(&mut Ui)) {
    card_frame(24.0, 16.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
}

pub fn row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::none().inner_margin(egui::Margin::symmetric(20.0, 16.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        ui.horizontal(add);
    });
}
pub fn row_compact(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::none().inner_margin(egui::Margin::symmetric(20.0, 10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.horizontal(add);
    });
}

pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, BORDER));
}

pub fn setting_row(ui: &mut Ui, title: &str, desc: &str, add: impl FnOnce(&mut Ui)) {
    row(ui, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(txt(title, 14.0, TEXT));
            ui.label(txt(cap(desc), 13.0, FAINT));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
}
pub fn toggle_row(ui: &mut Ui, title: &str, desc: &str, on: &mut bool) {
    setting_row(ui, title, desc, |ui| {
        toggle(ui, on);
    });
}

// ---------- widgets ----------
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

fn button_impl(ui: &mut Ui, enabled: bool, kind: Kind, icon: Option<&str>, label: &str, big: bool) -> Response {
    let size = if big { 14.0 } else { 13.0 };
    let font = FontId::new(size, fam("medium"));
    let lg = ui.painter().layout_no_wrap(label.to_string(), font, TEXT);
    let ig = icon.map(|i| ui.painter().layout_no_wrap(i.to_string(), FontId::proportional(16.0), TEXT));
    let padx = if big { 16.0 } else { 12.0 };
    let h = if big { 40.0 } else { 32.0 };
    let gap = 8.0;
    let iw = ig.as_ref().map(|g| g.size().x + gap).unwrap_or(0.0);
    let w = (padx * 2.0 + iw + lg.size().x).round();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), if enabled { Sense::click() } else { Sense::hover() });
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    if ui.is_rect_visible(rect) {
        let hov = ui.ctx().animate_bool_with_time(resp.id, enabled && resp.hovered(), 0.14);
        let down = enabled && resp.is_pointer_button_down_on();
        let rect_d = if down { rect.shrink(0.5) } else { rect };
        let rounding = 8.0;
        let (fill, stroke, fg) = match kind {
            Kind::Primary => (lerp_c(Color32::from_rgb(225, 225, 226), Color32::WHITE, hov), Stroke::NONE, ON_LIGHT),
            Kind::Secondary => (lerp_c(SURFACE_HI, Color32::from_rgb(44, 44, 47), hov), Stroke::new(1.0, BORDER_HI), TEXT),
            Kind::Ghost => (SURFACE_HI.gamma_multiply(hov), Stroke::NONE, lerp_c(MUTED, TEXT, hov)),
            Kind::Danger => (lerp_c(SURFACE_HI, Color32::from_rgb(44, 44, 47), hov), Stroke::new(1.0, BORDER_HI), Color32::from_rgb(240, 110, 114)),
        };
        if fill.a() > 0 {
            ui.painter().rect_filled(rect_d, rounding, fill);
        }
        if stroke != Stroke::NONE {
            ui.painter().rect_stroke(rect_d, rounding, stroke);
        }
        if matches!(kind, Kind::Secondary | Kind::Danger) {
            // soft top highlight instead of a glow
            let r = rect_d.shrink2(vec2(rounding, 0.0));
            ui.painter().hline(r.x_range(), rect_d.top() + 1.0, Stroke::new(1.0, Color32::from_white_alpha(10)));
        }
        let fg = if enabled { fg } else { fg.gamma_multiply(0.45) };
        let mut x = rect.left() + padx;
        if let Some(g) = ig {
            let gs = g.size();
            ui.painter().galley_with_override_text_color(pos2(x, rect.center().y - gs.y / 2.0), g, fg);
            x += gs.x + gap;
        }
        let ls = lg.size();
        ui.painter().galley_with_override_text_color(pos2(x, rect.center().y - ls.y / 2.0), lg, fg);
        if !enabled && kind == Kind::Primary {
            ui.painter().rect_filled(rect, rounding, BG.gamma_multiply(0.6));
        }
    }
    resp
}

pub fn btn(ui: &mut Ui, kind: Kind, icon: Option<&str>, label: &str) -> Response {
    button_impl(ui, true, kind, icon, label, false)
}
pub fn btn_enabled(ui: &mut Ui, enabled: bool, kind: Kind, icon: Option<&str>, label: &str) -> Response {
    button_impl(ui, enabled, kind, icon, label, false)
}
pub fn btn_big(ui: &mut Ui, kind: Kind, icon: Option<&str>, label: &str) -> Response {
    button_impl(ui, true, kind, icon, label, true)
}
pub fn btn_big_enabled(ui: &mut Ui, enabled: bool, kind: Kind, icon: Option<&str>, label: &str) -> Response {
    button_impl(ui, enabled, kind, icon, label, true)
}
pub fn btn_loading(ui: &mut Ui, label: &str) {
    let lg = ui.painter().layout_no_wrap(label.to_string(), FontId::new(14.0, fam("medium")), ON_LIGHT);
    let w = (16.0 * 2.0 + 16.0 + 8.0 + lg.size().x).round();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    ui.painter().rect_filled(rect, 8.0, Color32::from_rgb(200, 200, 202));
    let sp = Rect::from_center_size(pos2(rect.left() + 16.0 + 8.0, rect.center().y), vec2(16.0, 16.0));
    ui.put(sp, egui::Spinner::new().size(14.0).color(ON_LIGHT));
    let ls = lg.size();
    ui.painter().galley(pos2(rect.left() + 16.0 + 24.0, rect.center().y - ls.y / 2.0), lg, ON_LIGHT);
}

pub fn link(ui: &mut Ui, t: &str) -> Response {
    let resp = ui.add(egui::Label::new(txt(t, 13.0, FAINT)).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().hline(resp.rect.x_range(), resp.rect.bottom(), Stroke::new(1.0, MUTED));
    }
    resp
}

/// Status as quiet text with a small LED dot (the app's signature), not a glowing pill.
pub fn pill(ui: &mut Ui, t: &str, c: Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        dot(ui, c);
        ui.label(txt(t, 13.0, MUTED));
    });
}

/// The signature: a small device LED.
pub fn dot(ui: &mut Ui, c: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, c);
    ui.painter().circle_stroke(rect.center(), 3.5, Stroke::new(1.0, Color32::from_black_alpha(60)));
}
pub fn pulse_dot(ui: &mut Ui, c: Color32) {
    dot(ui, c)
}

pub fn icon_tile(ui: &mut Ui, icon: &str, size: f32, _c: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let r = (size * 0.25).round();
    ui.painter().rect_filled(rect, r, SURFACE_HI);
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, BORDER));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional((size * 0.45).round()), MUTED);
}

/// A drawn phone: dark glass, aluminium edge, side buttons and a quiet home screen.
fn device(ui: &mut Ui, size: egui::Vec2, iphone: bool, led: Option<Color32>) {
    let (rect, _) = ui.allocate_exact_size(size + vec2(6.0, 0.0), Sense::hover());
    let body = Rect::from_min_size(rect.min, size);
    let r = if iphone { 16.0 } else { 14.0 };
    {
        let p = ui.painter();
        let bx = body.right() - 0.5;
        p.rect_filled(Rect::from_min_size(pos2(bx, body.top() + size.y * 0.22), vec2(2.5, size.y * 0.13)), 1.0, Color32::from_rgb(58, 58, 62));
        p.rect_filled(Rect::from_min_size(pos2(bx, body.top() + size.y * 0.40), vec2(2.5, size.y * 0.08)), 1.0, Color32::from_rgb(58, 58, 62));
    }
    gradient_rect(ui, body, r, Color32::from_rgb(64, 64, 68), Color32::from_rgb(38, 38, 41), false);
    let glass = body.shrink(2.0);
    ui.painter().rect_filled(glass, r - 2.0, Color32::from_rgb(8, 8, 9));
    let screen = glass.shrink(3.0);
    gradient_rect(ui, screen, r - 5.0, Color32::from_rgb(34, 34, 38), Color32::from_rgb(18, 18, 20), true);
    let p = ui.painter();
    if iphone {
        p.rect_filled(Rect::from_center_size(pos2(screen.center().x, screen.top() + 7.0), vec2(16.0, 5.0)), 2.5, Color32::from_rgb(6, 6, 7));
    } else {
        p.circle_filled(pos2(screen.center().x, screen.top() + 6.0), 2.0, Color32::from_rgb(6, 6, 7));
    }
    let cols = 4;
    let tile = (screen.width() - 10.0) / cols as f32 - 3.0;
    for i in 0..(cols * 4) {
        let cx = screen.left() + 5.0 + (i % cols) as f32 * (tile + 3.0) + 1.5;
        let cy = screen.top() + 18.0 + (i / cols) as f32 * (tile + 5.0);
        let shade = 46 + ((i * 7) % 5) as u8 * 6;
        p.rect_filled(Rect::from_min_size(pos2(cx, cy), vec2(tile, tile)), 2.5, Color32::from_rgb(shade, shade, shade + 3));
    }
    let dock = Rect::from_min_max(pos2(screen.left() + 4.0, screen.bottom() - 16.0), pos2(screen.right() - 4.0, screen.bottom() - 6.0));
    p.rect_filled(dock, 4.0, Color32::from_white_alpha(10));
    p.hline((screen.center().x - 8.0)..=(screen.center().x + 8.0), screen.bottom() - 3.0, Stroke::new(1.5, Color32::from_white_alpha(90)));
    p.add(Shape::convex_polygon(
        vec![
            pos2(screen.left(), screen.top() + 10.0),
            pos2(screen.left() + screen.width() * 0.55, screen.top()),
            pos2(screen.left() + screen.width() * 0.85, screen.top()),
            pos2(screen.left(), screen.top() + screen.height() * 0.42),
        ],
        Color32::from_white_alpha(5),
        Stroke::NONE,
    ));
    if let Some(c) = led {
        p.circle_filled(pos2(body.right() - 8.0, body.top() + 8.0), 2.5, c);
    }
}

pub fn phone_art(ui: &mut Ui, live: bool) {
    device(ui, vec2(56.0, 108.0), false, if live { Some(SUCCESS) } else { None });
}
pub fn iphone_art(ui: &mut Ui, live: bool, on: bool) {
    let led = if live { Some(SUCCESS) } else if on { Some(ACCENT) } else { None };
    device(ui, vec2(56.0, 112.0), true, led);
}

pub fn logo(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    ui.painter().rect_filled(rect, 8.0, TEXT);
    let p = Rect::from_center_size(rect.center(), vec2((size * 0.38).round(), (size * 0.62).round()));
    ui.painter().rect_stroke(p, 3.0, Stroke::new(1.6, ON_LIGHT));
    ui.painter().hline((p.center().x - 2.5)..=(p.center().x + 2.5), p.bottom() - 3.5, Stroke::new(1.4, ON_LIGHT));
}

pub fn nav_item(ui: &mut Ui, icon: &str, label: &str, selected: bool, badge: Option<&str>) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.14);
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 8.0, SURFACE_HI);
        p.rect_stroke(rect, 8.0, Stroke::new(1.0, BORDER));
        p.hline((rect.left() + 8.0)..=(rect.right() - 8.0), rect.top() + 1.0, Stroke::new(1.0, Color32::from_white_alpha(10)));
    } else if hov > 0.0 {
        p.rect_filled(rect, 8.0, SURFACE_HI.gamma_multiply(0.6 * hov));
    }
    let ic = if selected { TEXT } else { lerp_c(FAINT, MUTED, hov) };
    let tc = if selected { TEXT } else { lerp_c(MUTED, TEXT, hov) };
    p.text(pos2(rect.left() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, icon, FontId::proportional(16.0), ic);
    let f = if selected { FontId::new(14.0, fam("medium")) } else { FontId::proportional(14.0) };
    p.text(pos2(rect.left() + 38.0, rect.center().y), egui::Align2::LEFT_CENTER, label, f, tc);
    if let Some(b) = badge {
        p.text(pos2(rect.right() - 12.0, rect.center().y), egui::Align2::RIGHT_CENTER, b, FontId::monospace(12.0), FAINT);
    }
    resp
}

pub fn status_box(ui: &mut Ui, c: Color32, t: &str, spinning: bool) {
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        if spinning {
            ui.add(egui::Spinner::new().size(12.0).color(MUTED));
        } else {
            dot(ui, c);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(txt(t, 13.0, TEXT));
            ui.label(mono("scrcpy 5.2 · uxplay 1.74", 11.0, FAINT));
        });
    });
}

pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    let resp2 = resp.clone().on_hover_cursor(CursorIcon::PointingHand);
    if resp2.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ease_out(ui.ctx().animate_bool_with_time(resp.id, *on, 0.16));
    let r = rect.height() / 2.0;
    ui.painter().rect_filled(rect, r, lerp_c(Color32::from_rgb(58, 58, 61), ACCENT, t));
    let x = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
    ui.painter().circle_filled(pos2(x, rect.center().y), r - 3.0, TEXT);
    resp
}

pub fn segmented(ui: &mut Ui, value: &mut u32, opts: &[(u32, &str)]) {
    let font = FontId::new(13.0, fam("medium"));
    let galleys: Vec<_> = opts.iter().map(|(_, t)| ui.painter().layout_no_wrap(t.to_string(), font.clone(), TEXT)).collect();
    let pad = 12.0;
    let widths: Vec<f32> = galleys.iter().map(|g| (g.size().x + pad * 2.0).round()).collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, 32.0), Sense::hover());
    ui.painter().rect_filled(rect, 8.0, INPUT_BG);
    ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, BORDER));
    let mut x = rect.left() + 2.0;
    for (i, ((v, _), g)) in opts.iter().zip(galleys).enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(widths[i], rect.height() - 4.0));
        let resp = ui.interact(r, ui.id().with(("seg", i, *v)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            *value = *v;
        }
        let sel = *value == *v;
        if sel {
            ui.painter().rect_filled(r, 6.0, SURFACE_HI);
            ui.painter().rect_stroke(r, 6.0, Stroke::new(1.0, BORDER_HI));
        }
        let c = if sel || resp.hovered() { TEXT } else { FAINT };
        let gs = g.size();
        ui.painter().galley_with_override_text_color(r.center() - gs / 2.0, g, c);
        x += widths[i];
    }
}

pub fn text_input(ui: &mut Ui, s: &mut String, hint: &str, w: f32) -> Response {
    ui.add(
        egui::TextEdit::singleline(s)
            .hint_text(txt(hint, 14.0, FAINT))
            .font(FontId::proportional(14.0))
            .text_color(TEXT)
            .desired_width(w)
            .margin(vec2(12.0, 8.0)),
    )
}

pub fn chip(ui: &mut Ui, t: &str) -> Response {
    let g = ui.painter().layout_no_wrap(t.to_string(), FontId::monospace(12.0), TEXT);
    let (rect, resp) = ui.allocate_exact_size(vec2((g.size().x + 20.0).round(), 28.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.14);
    ui.painter().rect_filled(rect, 6.0, lerp_c(SURFACE_HI, Color32::from_rgb(44, 44, 47), hov));
    ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0, BORDER));
    let gs = g.size();
    ui.painter().galley_with_override_text_color(rect.center() - gs / 2.0, g, lerp_c(MUTED, TEXT, hov));
    resp
}

pub fn tip(ui: &mut Ui, icon: &str, t: &str) {
    egui::Frame::none()
        .fill(BG)
        .stroke(Stroke::new(1.0, BORDER))
        .rounding(10.0)
        .inner_margin(egui::Margin::symmetric(16.0, 12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.label(txt(icon, 16.0, FAINT));
                ui.add_space(2.0);
                ui.add(egui::Label::new(txt(t, 13.0, MUTED)).wrap());
            });
        });
}

pub fn step_num(ui: &mut Ui, n: usize) {
    keycap(ui, &n.to_string());
}

pub fn keycap(ui: &mut Ui, k: &str) {
    let g = ui.painter().layout_no_wrap(k.to_string(), FontId::new(12.0, fam("medium")), TEXT);
    let size = vec2((g.size().x + 14.0).max(24.0).round(), 24.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect.translate(vec2(0.0, 2.0)), 6.0, Color32::from_rgb(8, 8, 9));
    ui.painter().rect_filled(rect, 6.0, SURFACE_HI);
    ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0, BORDER_HI));
    let gs = g.size();
    ui.painter().galley(rect.center() - gs / 2.0, g, MUTED);
}

pub fn brighten_pub(c: Color32, _f: f32) -> Color32 {
    c
}

pub fn pin_box(ui: &mut Ui, pin: &str) {
    egui::Frame::none()
        .fill(BG)
        .stroke(Stroke::new(1.0, BORDER))
        .rounding(12.0)
        .inner_margin(egui::Margin::symmetric(16.0, 12.0))
        .show(ui, |ui| {
            ui.set_width(88.0);
            ui.vertical_centered(|ui| {
                ui.label(txt("Code", 12.0, FAINT));
                ui.label(RichText::new(pin).font(FontId::new(28.0, fam("display"))).color(TEXT));
            });
        });
}

pub fn progress_bar(ui: &mut Ui, f: f32, w: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, SURFACE_HI);
    let mut r = rect;
    r.set_width((w * f).max(6.0));
    ui.painter().rect_filled(r, 3.0, ACCENT);
}
