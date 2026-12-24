//! The few controls egui doesn't have in this shape.

use crate::theme::{self, Icon, Palette, medium, mono};
use eframe::egui::*;
use laxy_core::config::PURPLE;
use laxy_core::options::Choice;

/// All of a texture.
pub const WHOLE: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

/// Width of the label column in the settings panel.
const LABEL: f32 = 94.0;

/// A lowercase heading behind two slashes, as on laxy.nl.
pub fn heading(ui: &mut Ui, text: &str) {
    let p = Palette::of(ui.ctx());
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        ui.label(RichText::new("//").font(mono(12.5)).color(p.accent_ink));
        // There can be the name of a file in it, and those get long.
        ui.add(Label::new(RichText::new(text).font(mono(12.5)).color(p.ink_2)).truncate());
    });
}

/// Paint one line from `at` to the right, centered on it, with an ellipsis when
/// it doesn't fit.
pub fn short_text(painter: &Painter, at: Pos2, text: String, font: FontId, color: Color32, width: f32) {
    let mut job = text::LayoutJob::simple_singleline(text, font, color);
    job.wrap = text::TextWrapping::truncate_at_width(width);
    let galley = painter.layout_job(job);
    painter.galley(at - vec2(0.0, galley.size().y / 2.0), galley, color);
}

/// A label on the left, a control filling the rest.
pub fn row(ui: &mut Ui, label: &str, control: impl FnOnce(&mut Ui, Id) -> Response) -> Response {
    let ink = Palette::of(ui.ctx()).ink_2;
    ui.horizontal(|ui| {
        let size = vec2(LABEL, ui.spacing().interact_size.y);
        let layout = Layout::left_to_right(Align::Center);
        let id = ui
            .allocate_ui_with_layout(size, layout, |ui| {
                ui.set_min_width(LABEL);
                ui.label(RichText::new(label).color(ink)).id
            })
            .inner;
        control(ui, id)
    })
    .inner
}

/// Where you are, written as a path: the folder faint, the name not.
pub fn path_title(ui: &mut Ui, folder: &str, name: &str) {
    let p = Palette::of(ui.ctx());
    ui.spacing_mut().item_spacing.x = 0.0;
    ui.label(RichText::new(folder).font(mono(17.0)).color(p.ink_3));
    ui.add(Label::new(RichText::new(name).font(mono(17.0)).color(p.ink)).truncate());
}

/// The arrow of a menu.
pub fn menu_icon(ui: &Ui, rect: Rect, visuals: &style::WidgetVisuals, open: bool) {
    let turn = ui.ctx().animate_bool(ui.scope_id().with("turn"), open);
    let center = rect.center() - vec2(2.0, turn * 1.5);
    Icon::Chevron.paint(ui.painter(), center, 13.0, visuals.fg_stroke.color);
}

/// A labelled menu over every choice in `options`. True when it changed.
pub fn menu_of<T: Choice>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[T],
    enabled: bool,
    tip: &str,
) -> bool {
    menu_named(ui, label, value, options, enabled, tip, |choice| choice.label().into())
}

/// The same, with other names for the choices than their labels.
pub fn menu_named<T: Choice>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[T],
    enabled: bool,
    tip: &str,
    name: impl Fn(T) -> String,
) -> bool {
    let before = *value;
    let response = row(ui, label, |ui, label_id| {
        ui.add_enabled_ui(enabled, |ui| {
            ComboBox::from_id_salt(label)
                .width(ui.available_width())
                .truncate()
                .icon(menu_icon)
                .selected_text(name(*value))
                .show_ui(ui, |ui| {
                    for &option in options {
                        ui.selectable_value(value, option, name(option));
                    }
                })
                .response
                .labelled_by(label_id)
        })
        .inner
    });
    if !tip.is_empty() {
        response.on_hover_text(tip);
    }
    *value != before
}

pub fn menu<T: Choice>(ui: &mut Ui, label: &str, value: &mut T, enabled: bool, tip: &str) -> bool {
    menu_of(ui, label, value, T::ALL, enabled, tip)
}

/// A checkbox that starts in the control column.
pub fn check(ui: &mut Ui, value: &mut bool, label: &str, enabled: bool, tip: &str) -> Response {
    let response = ui.add_enabled(enabled, Checkbox::new(value, label));
    if tip.is_empty() { response } else { response.on_hover_text(tip) }
}

/// A short text field with its unit or format behind it.
pub fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32, label: Id) -> Response {
    ui.add(
        TextEdit::singleline(text)
            .hint_text(hint)
            .font(mono(13.0))
            .margin(Margin::symmetric(9, 7))
            .desired_width(width),
    )
    .labelled_by(label)
}

/// Pick one of a few, with the mark sliding to the new pick.
pub fn segmented<T: Choice>(ui: &mut Ui, id: &str, value: &mut T, enabled: bool) {
    let p = Palette::of(ui.ctx());
    let id = ui.make_persistent_id(id);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let each = rect.width() / T::ALL.len() as f32;
    let cell = |i: f32| {
        Rect::from_min_size(rect.min + vec2(i * each, 0.0), vec2(each, rect.height())).shrink(3.0)
    };
    ui.painter().rect(rect, 8.0, p.ground, Stroke::new(1.0, p.line), StrokeKind::Inside);
    let current = T::ALL.iter().position(|c| c == value).unwrap_or(0);
    let slide = ui.ctx().animate_value_with_time(id, current as f32, 0.18);
    let fill = if enabled { p.accent } else { p.raised };
    ui.painter().rect_filled(cell(slide), 6.0, fill);
    for (i, &choice) in T::ALL.iter().enumerate() {
        let area = cell(i as f32);
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let response = ui.interact(area, id.with(i), sense).on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, enabled, i == current, choice.label())
        });
        if response.clicked() {
            *value = choice;
        }
        focus_ring(ui, &response, 6.0);
        let ink = match (enabled, i == current) {
            (false, _) => p.ink_3,
            (true, true) => Color32::WHITE,
            (true, false) if response.hovered() => p.ink,
            (true, false) => p.ink_2,
        };
        ui.painter().text(area.center(), Align2::CENTER_CENTER, choice.label(), medium(13.0), ink);
    }
}

/// A slider with a handle the size of the text next to it.
pub fn slider_style(ui: &mut Ui, width: f32, slider: impl Widget) -> Response {
    let p = Palette::of(ui.ctx());
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = width;
        ui.spacing_mut().interact_size.y = 20.0;
        let widgets = &mut ui.visuals_mut().widgets;
        // The handle is a ring, because its fill is also the color of the rail.
        for (state, ring) in [
            (&mut widgets.inactive, p.accent_ink),
            (&mut widgets.hovered, p.ink),
            (&mut widgets.active, p.ink),
        ] {
            state.bg_fill = p.line;
            state.fg_stroke = Stroke::new(3.0, ring);
        }
        ui.add(slider)
    })
    .inner
}

/// A labelled slider with its value behind it. A double click brings back
/// `usual`.
#[allow(clippy::too_many_arguments)]
pub fn amount(
    ui: &mut Ui,
    label: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    usual: f64,
    show: impl Fn(f64) -> String,
    enabled: bool,
    tip: &str,
) -> Response {
    let p = Palette::of(ui.ctx());
    let response = row(ui, label, |ui, label_id| {
        // Room for "-20 dB": a line that is too long makes the whole panel wider.
        let width = ui.available_width() - 60.0;
        let slider = Slider::new(value, range).show_value(false);
        let response = ui.add_enabled_ui(enabled, |ui| slider_style(ui, width, slider)).inner;
        ui.label(RichText::new(show(*value)).font(mono(12.5)).color(if enabled { p.ink } else { p.ink_3 }));
        response.labelled_by(label_id)
    });
    if response.double_clicked() {
        *value = usual;
    }
    let back = "Double click to put it back.";
    response.on_hover_text(if tip.is_empty() { back.to_owned() } else { format!("{tip}\n{back}") })
}

/// Every hue in a row, as the buttons will look in it. A double click brings
/// back the usual one.
pub fn hue(ui: &mut Ui, value: &mut f32, label: Id) -> Response {
    let p = Palette::of(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::slider(true, f64::from(*value), "Color"));
    let rail = Rect::from_center_size(rect.center(), vec2(rect.width() - 20.0, 14.0));
    if let Some(at) = response.interact_pointer_pos() {
        *value = ((at.x - rail.left()) / rail.width() * 360.0).clamp(0.0, 359.9);
    }
    if response.has_focus() {
        let step = |key: Key| ui.input(|i| i.num_presses(key) as f32 * 3.0);
        *value = (*value + step(Key::ArrowRight) - step(Key::ArrowLeft)).rem_euclid(360.0);
    }
    if response.double_clicked() {
        *value = PURPLE;
    }
    let mut mesh = Mesh::default();
    const STEPS: u32 = 72;
    for i in 0..=STEPS {
        let part = i as f32 / STEPS as f32;
        let x = rail.left() + rail.width() * part;
        for y in [rail.top(), rail.bottom()] {
            mesh.colored_vertex(pos2(x, y), theme::fill(part * 360.0));
        }
        if i > 0 {
            let at = i * 2;
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at, at + 1);
        }
    }
    ui.painter().add(mesh);
    ui.painter().rect_stroke(rail, 0.0, Stroke::new(1.0, p.line), StrokeKind::Outside);
    let at = pos2(rail.left() + rail.width() * *value / 360.0, rail.center().y);
    ui.painter().circle(at, 9.0, theme::fill(*value), Stroke::new(2.5, p.ink));
    focus_ring(ui, &response, 6.0);
    response.labelled_by(label).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Double click for the usual purple.")
}

/// A labelled button that opens a color picker.
pub fn color(ui: &mut Ui, label: &str, value: &mut [u8; 3]) {
    row(ui, label, |ui, label| ui.color_edit_button_srgb(value).labelled_by(label));
}

/// A heading that opens and closes what comes after it.
pub fn fold(ui: &mut Ui, text: &str, open: &mut bool) {
    let p = Palette::of(ui.ctx());
    ui.add_space(6.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, *open, text));
    if response.clicked() {
        *open = !*open;
    }
    let ink = if response.hovered() { p.ink } else { p.ink_2 };
    let slashes =
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, "//", mono(12.5), p.accent_ink);
    let at = pos2(slashes.right() + 7.0, rect.center().y);
    let title = ui.painter().text(at, Align2::LEFT_CENTER, text, mono(12.5), ink);
    let icon = if *open { Icon::Minus } else { Icon::Plus };
    icon.paint(ui.painter(), pos2(title.right() + 15.0, rect.center().y), 11.0, ink);
    focus_ring(ui, &response, 6.0);
    response.on_hover_cursor(CursorIcon::PointingHand);
}

/// The same, and it remembers whether it is open until the app closes.
pub fn folded(ui: &mut Ui, text: &str) -> bool {
    let id = Id::NULL.with(("fold", text));
    let mut open = ui.data(|d| d.get_temp(id).unwrap_or(false));
    fold(ui, text, &mut open);
    ui.data_mut(|d| d.insert_temp(id, open));
    open
}

pub fn focus_ring(ui: &Ui, response: &Response, radius: f32) {
    if response.has_focus() {
        let ring = Stroke::new(2.0, Palette::of(ui.ctx()).accent_ink);
        ui.painter().rect_stroke(response.rect, radius, ring, StrokeKind::Outside);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    /// One per screen: what the screen is for.
    Primary,
    Normal,
}

/// A button with an optional icon in front of its text.
pub fn button(ui: &mut Ui, icon: Option<Icon>, text: &str, weight: Weight) -> Response {
    let p = Palette::of(ui.ctx());
    let font = if weight == Weight::Primary { medium(14.5) } else { medium(13.0) };
    let (pad, height) = if weight == Weight::Primary { (20.0, 40.0) } else { (12.0, 32.0) };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let lead = if icon.is_some() { 21.0 } else { 0.0 };
    let size = vec2(galley.size().x + lead + pad * 2.0, height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text));
    let hover = ui.ctx().animate_bool(response.id, response.hovered() || response.has_focus());
    let down = response.is_pointer_button_down_on();
    let (fill, edge, ink) = match weight {
        Weight::Primary => (p.accent.lerp_to_gamma(p.accent_hover, hover), p.accent_hover, Color32::WHITE),
        Weight::Normal => {
            (p.raised.lerp_to_gamma(p.accent, hover * 0.3), p.line.lerp_to_gamma(p.accent, hover), p.ink)
        }
    };
    let fill = if down { fill.lerp_to_gamma(p.ground, 0.25) } else { fill };
    ui.painter().rect(rect, 8.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    let left = rect.left() + pad;
    if let Some(icon) = icon {
        icon.paint(ui.painter(), pos2(left + 7.0, rect.center().y), 14.0, ink);
    }
    let text_at = pos2(left + lead, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_at, galley, ink);
    focus_ring(ui, &response, 8.0);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A button over the full width that opens a list.
pub fn button_wide(ui: &mut Ui, text: &str) -> Response {
    let p = Palette::of(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text));
    let hover = ui.ctx().animate_bool(response.id, response.hovered() || response.has_focus());
    let fill = p.raised.lerp_to_gamma(p.accent, hover * 0.3);
    let edge = Stroke::new(1.0, p.line.lerp_to_gamma(p.accent, hover));
    ui.painter().rect(rect, 8.0, fill, edge, StrokeKind::Inside);
    ui.painter().text(rect.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, text, medium(13.0), p.ink);
    Icon::Chevron.paint(ui.painter(), rect.right_center() - vec2(17.0, 0.0), 13.0, p.ink);
    focus_ring(ui, &response, 8.0);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A square button that is only an icon. `name` is its tooltip and what a
/// screen reader says.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    paint_icon_button(ui, icon, name, rect, response)
}

pub fn icon_button_at(ui: &mut Ui, rect: Rect, id: Id, icon: Icon, name: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    paint_icon_button(ui, icon, name, rect, response)
}

fn paint_icon_button(ui: &Ui, icon: Icon, name: &str, rect: Rect, response: Response) -> Response {
    let p = Palette::of(ui.ctx());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    let hover = ui.ctx().animate_bool(response.id, response.hovered() || response.has_focus());
    ui.painter().rect_filled(rect, 7.0, p.line.gamma_multiply(hover));
    icon.paint(ui.painter(), rect.center(), 14.0, p.ink_3.lerp_to_gamma(p.ink, hover));
    focus_ring(ui, &response, 7.0);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(name)
}

/// A few words on top of a picture.
pub fn tag(painter: &Painter, at: Pos2, align: Align2, text: String) {
    let ink = Palette::of(painter.ctx()).ink;
    let galley = painter.layout_no_wrap(text, mono(11.0), ink);
    let area = align.anchor_size(at, galley.size() + vec2(10.0, 4.0));
    painter.rect_filled(area, 4.0, Color32::from_black_alpha(170));
    painter.galley(area.min + vec2(5.0, 2.0), galley, ink);
}

/// A dashed frame, for "something goes here".
pub fn dashed_frame(painter: &Painter, rect: Rect, color: Color32) {
    let r = rect.shrink(0.5);
    for (a, b) in [
        (r.left_top(), r.right_top()),
        (r.right_top(), r.right_bottom()),
        (r.right_bottom(), r.left_bottom()),
        (r.left_bottom(), r.left_top()),
    ] {
        painter.extend(Shape::dashed_line(&[a, b], Stroke::new(1.0, color), 6.0, 5.0));
    }
}

/// The hairline grid behind an empty queue.
pub fn grid(painter: &Painter, rect: Rect, color: Color32) {
    const STEP: f32 = 32.0;
    let stroke = Stroke::new(1.0, color);
    let columns = (rect.width() / STEP) as i32;
    let rows = (rect.height() / STEP) as i32;
    for i in 1..=columns {
        painter.vline(rect.left() + i as f32 * STEP, rect.y_range(), stroke);
    }
    for i in 1..=rows {
        painter.hline(rect.x_range(), rect.top() + i as f32 * STEP, stroke);
    }
}
