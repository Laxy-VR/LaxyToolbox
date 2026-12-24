//! The effects on a track: a stack of them, each with its own controls. What they
//! are and do is in `laxy_core::effects`.

use crate::theme::{Icon, Palette, medium, mono};
use crate::widgets::{Weight, amount, button, button_wide, focus_ring, icon_button_at, slider_style};
use eframe::egui::*;
use laxy_core::effects::{CEILING, Dial, Effect, FLOOR, Face, KINDS, PRESETS, REACH, band_gain};

/// A labelled slider. Hz and the like go by how much they are multiplied.
fn turn(ui: &mut Ui, dial: &Dial, value: &mut f64, enabled: bool) {
    let show = |value: f64| dial.unit.show(value);
    if dial.low > 0.0 && dial.high / dial.low >= 20.0 {
        let mut log = value.ln();
        let before = log;
        let range = dial.low.ln()..=dial.high.ln();
        amount(ui, dial.name, &mut log, range, dial.usual.ln(), |log| show(log.exp()), enabled, "");
        // Only then, or rounding would change it all the time.
        if log != before {
            *value = log.exp();
        }
    } else {
        amount(ui, dial.name, value, dial.low..=dial.high, dial.usual, show, enabled, "");
    }
}

/// The curve of the parametric EQ, with a point to drag for each band.
fn curve(ui: &mut Ui, effect: &mut Effect) {
    let p = Palette::of(ui.ctx());
    let dials = KINDS[effect.kind].dials;
    let bands = dials.len() / 3;
    let picked_id = ui.scope_id().with("band");
    let mut picked = ui.data(|d| d.get_temp::<usize>(picked_id)).unwrap_or(1);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 170.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect(rect, 7.0, p.surface, Stroke::new(1.0, p.line), StrokeKind::Inside);
    let plot = rect.shrink2(vec2(10.0, 12.0));
    let span = (CEILING / FLOOR).ln();
    let x = |hz: f64| plot.left() + plot.width() * ((hz / FLOOR).ln() / span) as f32;
    let y = |db: f64| plot.center().y - plot.height() / 2.0 * (db / REACH) as f32;
    for hz in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0] {
        painter.vline(x(hz), rect.y_range(), Stroke::new(1.0, p.line.gamma_multiply(0.6)));
    }
    for (hz, name) in [(100.0, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
        painter.text(pos2(x(hz) + 4.0, rect.bottom() - 3.0), Align2::LEFT_BOTTOM, name, mono(10.5), p.ink_3);
    }
    for db in [-12.0, 0.0, 12.0] {
        let strength = if db == 0.0 { 1.6 } else { 0.6 };
        painter.hline(rect.x_range(), y(db), Stroke::new(1.0, p.line.gamma_multiply(strength)));
        painter.text(pos2(rect.left() + 4.0, y(db) - 1.0), Align2::LEFT_BOTTOM, if db == 0.0 { "0".into() } else { format!("{db:+.0}") }, mono(10.5), p.ink_3);
    }

    for band in 0..bands {
        let point = |values: &[f64]| pos2(x(values[band * 3]), y(values[band * 3 + 1]));
        let area = Rect::from_center_size(point(&effect.values), Vec2::splat(24.0));
        let response = ui.interact(area, picked_id.with(band), Sense::click_and_drag());
        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, true, picked == band, format!("Point {}", band + 1))
        });
        if response.is_pointer_button_down_on() || response.has_focus() {
            picked = band;
        }
        if response.dragged() && let Some(to) = response.interact_pointer_pos() {
            let hz = FLOOR * (f64::from((to.x - plot.left()) / plot.width()) * span).exp();
            effect.values[band * 3] = hz.clamp(FLOOR, CEILING);
            let db = f64::from((plot.center().y - to.y) / (plot.height() / 2.0)) * REACH;
            effect.values[band * 3 + 1] = db.clamp(-REACH, REACH);
        }
        if response.double_clicked() {
            effect.values[band * 3 + 1] = 0.0;
        }
        response.on_hover_cursor(CursorIcon::Grab);
    }

    let line: Vec<_> = (0..=(plot.width() / 2.0) as u32)
        .map(|n| {
            let across = plot.left() + n as f32 * 2.0;
            let hz = FLOOR * (f64::from(n) * 2.0 / f64::from(plot.width()) * span).exp();
            pos2(across, y((0..bands).map(|band| band_gain(band, &effect.values, hz)).sum()))
        })
        .collect();
    painter.line(line, Stroke::new(2.0, if effect.on { p.accent_ink } else { p.ink_3 }));
    for band in 0..bands {
        let center = pos2(x(effect.values[band * 3]), y(effect.values[band * 3 + 1]));
        let here = band == picked;
        let (fill, ink) = if here { (p.accent_ink, p.ground) } else { (p.raised, p.ink) };
        painter.circle(center, 9.0, fill, Stroke::new(1.5, if here { p.ink } else { p.accent_ink }));
        painter.text(center, Align2::CENTER_CENTER, band + 1, mono(10.5), ink);
    }
    ui.data_mut(|d| d.insert_temp(picked_id, picked));

    ui.add_space(2.0);
    for n in picked * 3..picked * 3 + 3 {
        turn(ui, &dials[n], &mut effect.values[n], effect.on);
    }
}

/// The bands of the graphic EQ.
fn bars(ui: &mut Ui, effect: &mut Effect) {
    let p = Palette::of(ui.ctx());
    let dials = KINDS[effect.kind].dials;
    let each = ui.available_width() / dials.len() as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 158.0), Sense::hover());
    for (n, (dial, value)) in dials.iter().zip(&mut effect.values).enumerate() {
        let column = Rect::from_min_size(rect.min + vec2(n as f32 * each, 0.0), vec2(each, rect.height()));
        let middle = column.center().x;
        ui.painter().text(pos2(middle, column.top() + 8.0), Align2::CENTER_CENTER, format!("{value:.0}"), mono(11.0), p.ink);
        ui.painter().text(pos2(middle, column.bottom() - 7.0), Align2::CENTER_CENTER, dial.name, mono(10.5), p.ink_3);
        let area = Rect::from_center_size(column.center(), vec2(20.0, 120.0));
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt(n), |ui| {
            let slider = Slider::new(value, dial.low..=dial.high).vertical().show_value(false);
            let response = ui.add_enabled_ui(effect.on, |ui| slider_style(ui, 120.0, slider)).inner;
            if response.double_clicked() {
                *value = dial.usual;
            }
            response.accessible_name(format!("{} Hz", dial.name));
        });
    }
}

/// The whole stack, with what adds to it.
pub fn rack(ui: &mut Ui, effects: &mut Vec<Effect>, closed: &mut Vec<u32>, next_id: &mut u32) {
    let p = Palette::of(ui.ctx());
    let mut fresh = || {
        *next_id += 1;
        *next_id
    };
    let mut added = None;
    ui.horizontal(|ui| {
        let add = button(ui, Some(Icon::Plus), "Add effect", Weight::Normal);
        // Everything at a glance, so nobody has to search a long list.
        Popup::menu(&add).show(|ui| {
            ui.horizontal_top(|ui| {
                for column in [["eq", "dynamics"], ["repair", "space"], ["modulation", "other"]] {
                    ui.vertical(|ui| {
                        ui.set_width(158.0);
                        for group in column {
                            ui.label(RichText::new(format!("// {group}")).font(mono(12.0)).color(p.ink_3));
                            for kind in KINDS.iter().filter(|kind| kind.group == group) {
                                if ui.add(Button::new(kind.name)).on_hover_text(kind.tip).clicked() {
                                    effects.push(Effect::new(fresh(), kind.name, &[]));
                                    added = effects.last().map(|effect| effect.id);
                                }
                            }
                            ui.add_space(4.0);
                        }
                    });
                }
            });
        });
        let presets = button_wide(ui, "Presets");
        Popup::menu(&presets).show(|ui| {
            ui.set_min_width(180.0);
            for (name, recipe) in PRESETS {
                if ui.add(Button::new(*name)).clicked() {
                    *effects = recipe.iter().map(|(name, changes)| Effect::new(fresh(), name, changes)).collect();
                }
            }
        });
    });
    if effects.is_empty() {
        let text = "Nothing yet. The sound goes through effects from top to bottom.";
        ui.label(RichText::new(text).size(12.5).color(p.ink_3));
    }

    let (mut remove, mut held, mut cards) = (None, None, Vec::new());
    for (n, effect) in effects.iter_mut().enumerate() {
        let kind = &KINDS[effect.kind];
        let id = Id::NULL.with(("effect", effect.id));
        let open = !closed.contains(&effect.id);
        let card = Frame::new().fill(p.ground).stroke(Stroke::new(1.0, p.line)).corner_radius(9)
            .inner_margin(Margin { left: 10, right: 10, top: 3, bottom: if open { 10 } else { 3 } });
        let card = card.show(ui, |ui| {
            ui.push_id(effect.id, |ui| {
                let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                let bar = ui.interact(head, id, Sense::click_and_drag());
                bar.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, open, kind.name));
                let ink = if effect.on { p.ink } else { p.ink_3 };
                let title = pos2(head.left() + 34.0, head.center().y);
                ui.painter().text(title, Align2::LEFT_CENTER, kind.name, medium(13.5), ink);
                focus_ring(ui, &bar, 7.0);
                // From the left: something that sticks out there makes the panel grow.
                let tick = UiBuilder::new().max_rect(Rect::from_min_size(head.min, vec2(20.0, head.height())));
                ui.scope_builder(tick.layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.add(Checkbox::without_text(&mut effect.on)).accessible_name(format!("{} on", kind.name));
                });
                let place = |n: f32| Rect::from_center_size(head.right_center() - vec2(12.0 + 28.0 * n, 0.0), Vec2::splat(26.0));
                if icon_button_at(ui, place(0.0), id.with("close"), Icon::Close, "Remove the effect").clicked() {
                    remove = Some(n);
                }
                let (icon, name) = if open { (Icon::Minus, "Fold in") } else { (Icon::Plus, "Fold out") };
                let fold = icon_button_at(ui, place(1.0), id.with("fold"), icon, name);
                if fold.clicked() || bar.clicked() {
                    if open { closed.push(effect.id) } else { closed.retain(|other| *other != effect.id) }
                }
                if bar.dragged() {
                    held = bar.interact_pointer_pos().map(|at| (n, at.y));
                }
                bar.on_hover_cursor(CursorIcon::Grab).on_hover_text(format!("{}\nDrag to change the order.", kind.tip));
                if !open {
                    return;
                }
                match kind.face {
                    Face::Curve => curve(ui, effect),
                    Face::Bars => bars(ui, effect),
                    Face::Sliders => {
                        for (dial, value) in kind.dials.iter().zip(&mut effect.values) {
                            turn(ui, dial, value, effect.on);
                        }
                    }
                }
            });
        });
        if added == Some(effect.id) {
            card.response.scroll_to_me(None);
        }
        cards.push(card.response.rect);
    }
    if let Some((n, y)) = held {
        if n > 0 && y < cards[n - 1].center().y {
            effects.swap(n, n - 1);
        } else if n + 1 < cards.len() && y > cards[n + 1].center().y {
            effects.swap(n, n + 1);
        }
    }
    if let Some(n) = remove {
        effects.remove(n);
    }
}
