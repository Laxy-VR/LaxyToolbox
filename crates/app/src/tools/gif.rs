use super::{Cx, Page, colors, crop, degrees, percent, frame_pair, has_range, join, parts, pixels, range, seconds_text};
use crate::app::Action;
use crate::theme::{Icon, Palette, mono};
use crate::widgets::{self, Weight, amount, check, color, field, folded, heading, menu, row, segmented};
use eframe::egui::*;
use laxy_core::estimate::gif_output_dims;
use laxy_core::layers::{Canvas, FONT, Layer, What, Words};
use laxy_core::media::Kind;
use laxy_core::options::*;
use laxy_core::settings::Cut;
use laxy_core::text::parse_time;

pub const PAGE: Page = Page {
    name: "gif",
    icon: Icon::Loop,
    action: "Make GIFs",
    accepts: |job| matches!(job.kind, Kind::Video | Kind::Gif | Kind::Image),
    settings,
};

fn seconds(value: f64) -> String {
    if value > 0.0 { format!("{value:.1} s") } else { "off".into() }
}

fn settings(ui: &mut Ui, cx: &mut Cx) {
    let ready = cx.job.is_some() || cx.joined;
    heading(ui, "clip");
    let still = cx.job.is_some_and(|job| job.info.as_ref().is_some_and(|info| info.still));
    if still || cx.photos {
        row(ui, "Each picture", |ui, label| {
            let response = field(ui, &mut cx.s.gif_still, "1", 56.0, label);
            ui.label("seconds");
            response
        });
    } else if has_range(ui, cx) {
        clip(ui, cx);
    }
    if cx.photos && cx.usable > 1 {
        let ink = Palette::of(ui.ctx()).ink_3;
        let text = format!("All {} pictures become one GIF, in the order of the queue.", cx.usable);
        ui.label(RichText::new(text).size(12.5).color(ink));
    } else {
        join(ui, cx, true);
    }
    if cx.joined || !cx.cut.gif_keep.is_empty() {
        let tip = "How long one piece takes to fade into the next. Off is a hard cut.";
        amount(ui, "Crossfade", &mut cx.s.gif_blend, 0.0..=2.0, 0.0, seconds, true, tip);
    }

    if ready {
        heading(ui, "on the picture");
        layers(ui, cx);
    }

    heading(ui, "size");
    size(ui, cx);

    heading(ui, "loop");
    let gif = cx.s.gif_format == GifFormat::Gif;
    let files = cx.s.gif_format == GifFormat::Frames;
    let mp4 = cx.s.gif_format == GifFormat::Mp4;
    menu(
        ui,
        "Save as",
        &mut cx.s.gif_format,
        true,
        "WebP is far smaller than GIF at better quality and works on Discord and every modern \
         app. An MP4 loop is the smallest of all. APNG keeps every color and soft edges, and is \
         what Discord stickers like.",
    );
    let mut quality = f64::from(cx.s.gif_quality);
    let lossless = files || cx.s.gif_format == GifFormat::Apng;
    let tip = "Lower is smaller. It leaves out what nobody notices first: noise, tiny color changes, \
               pixels that hardly moved. Around 60 is half the size.";
    amount(ui, "Quality", &mut quality, 1.0..=100.0, 85.0, |q| format!("{q:.0}"), !lossless, tip);
    cx.s.gif_quality = quality.round() as u32;
    menu(
        ui,
        "Limit",
        &mut cx.s.gif_max,
        !files,
        "Makes it again with a little less quality, then smaller, until it fits. Discord emotes go \
         up to 256 KB and stickers up to 512 KB.",
    );
    menu(
        ui,
        "Frame rate",
        &mut cx.s.fps,
        true,
        "Keep original means 15 for a video, because loops want few frames. A GIF keeps its own.",
    );
    menu(ui, "Playback", &mut cx.s.gif_speed, true, "2x halves the length, and with it the file size.");
    menu(
        ui,
        "Direction",
        &mut cx.s.gif_direction,
        true,
        "Seamless fades the end into the start, so it never seems to begin again. Boomerang plays \
         forward, then backward. Keep clips short: Reverse and Boomerang hold the whole clip in memory.",
    );
    if folded(ui, "start and end") {
        let style = &mut cx.s.gif_style;
        menu(ui, "Plays", &mut style.plays, !mp4 && !files, "How often it plays before it stops.");
        let tip = "Shows the last frame for longer, before it starts over.";
        amount(ui, "End pause", &mut style.pause, 0.0..=5.0, 0.0, seconds, true, tip);
        amount(ui, "Fade in", &mut style.fade_in, 0.0..=3.0, 0.0, seconds, true, "From black.");
        amount(ui, "Fade out", &mut style.fade_out, 0.0..=3.0, 0.0, seconds, true, "To black.");
    }
    if folded(ui, "colors") {
        colors(ui, &mut cx.s.gif_style.grade, cx.action);
    }
    if folded(ui, "edges and background") {
        edges(ui, cx, !mp4);
    }
    if folded(ui, "file details") {
        menu(
            ui,
            "Colors",
            &mut cx.s.gif_colors,
            gif,
            "How many colors every frame may have. Fewer is a look, not a way to make it smaller: the \
             Quality slider does that better.",
        );
        let mut mix = cx.s.gif_dither != GifDither::Off;
        let tip = "Fakes the colors in between with a fine pattern, so a sky has no stripes.";
        if check(ui, &mut mix, "Smooth skies and shadows", gif, tip).changed() {
            cx.s.gif_dither = if mix { GifDither::On } else { GifDither::Off };
        }
        let tip = "Drops frames where nothing moved. The timing stays the same. A GIF does this by itself.";
        check(ui, &mut cx.s.gif_dedupe, "Skip still frames", !gif, tip);
    }
}

fn clip(ui: &mut Ui, cx: &mut Cx) {
    row(ui, "Start", |ui, label| {
        let start = field(ui, &mut cx.cut.gif_start, "0", 56.0, label);
        let length = ui.label("length").id;
        start | field(ui, &mut cx.cut.gif_len, "5", 56.0, length)
    })
    .on_hover_text("Seconds or mm:ss.");
    let duration = cx.job.and_then(|j| j.info.as_ref()).map_or(0.0, |i| i.duration);
    if duration > 0.0 {
        let mut start = parse_time(&cx.cut.gif_start).unwrap_or(0.0).min(duration);
        let length = parse_time(&cx.cut.gif_len).unwrap_or(0.0);
        let mut end = (start + length).min(duration);
        if range(ui, &mut start, &mut end, duration) {
            cx.cut.gif_start = seconds_text(start);
            cx.cut.gif_len = seconds_text(end - start);
        }
        // The editor already shows every frame.
        if !cx.staged {
            frame_pair(ui, cx, start, end);
        }
        let Cut { gif_start, gif_len, gif_keep, .. } = &mut *cx.cut;
        parts(ui, (gif_start, gif_len), gif_keep, duration, true);
    }
}

/// Any size, typed or picked. The fields always say what it will be.
fn size(ui: &mut Ui, cx: &mut Cx) {
    menu(
        ui,
        "Size",
        &mut cx.s.gif_size,
        true,
        "The Max choices cap the height and never upscale; 480p is plenty for chat. An emote or \
         sticker is exactly what Discord wants.",
    );
    let now = cx.job.and_then(|job| Some(gif_output_dims(job.info.as_ref()?.shape(job.crop), cx.s)));
    let typed = cx.s.gif_size == GifSize::Custom;
    if pixels(ui, typed, &mut cx.s.gif_custom_w, &mut cx.s.gif_custom_h, now) {
        cx.s.gif_size = GifSize::Custom;
    }
    if matches!(cx.s.gif_custom(), (Some(_), Some(_))) || cx.joined {
        let tip = "When the picture has another shape than the GIF. Empty edges are see-through, or \
                   black in an MP4.";
        menu(ui, "Other shapes", &mut cx.s.gif_fit, true, tip);
    }
    crop(ui, cx, true);
    let tip = "Turn or mirror the whole picture.";
    menu(ui, "Rotate", &mut cx.s.gif_style.rotate, true, tip);
}

/// Round corners and a border, for loops and pictures.
pub fn frame(ui: &mut Ui, corners: &mut f64, border: &mut f64, ink: &mut [u8; 3], clears: bool) {
    let tip = if clears { "All the way is a circle, or an oval." } else { "An MP4 can't have them." };
    amount(ui, "Round corners", corners, 0.0..=1.0, 0.0, percent, clears, tip);
    amount(ui, "Border", border, 0.0..=1.0, 0.0, percent, true, "");
    if *border > 0.0 {
        color(ui, "Border color", ink);
    }
}

fn edges(ui: &mut Ui, cx: &mut Cx, clears: bool) {
    let style = &mut cx.s.gif_style;
    frame(ui, &mut style.corners, &mut style.border, &mut style.border_color, clears);
    let tip = "Makes one color see-through, like a green screen or a plain background. An MP4 can't do that.";
    check(ui, &mut style.clear, "See-through background", clears, tip);
    if style.clear && clears {
        ui.horizontal(|ui| {
            color(ui, "Which color", &mut style.clear_color);
            if widgets::button(ui, None, "Pick from the picture", Weight::Normal).clicked() {
                *cx.action = Some(Action::PickColor);
            }
        });
        let tip = "How much a color may differ and still disappear.";
        amount(ui, "How close", &mut style.clear_reach, 0.0..=1.0, 0.3, percent, true, tip);
    }
}

/// What is on the picture: buttons to add something, and a row for each, with
/// its controls under the selected one.
pub fn layers(ui: &mut Ui, cx: &mut Cx) {
    ui.horizontal(|ui| {
        for (icon, text, tip, action) in [
            (Icon::Text, "Text", "Then drag it anywhere on the picture.", Action::AddText),
            (
                Icon::Image,
                "Picture",
                "A photo, sticker, GIF or video on top. You can also drop one on the editor, or paste \
                 one that you copied.",
                Action::AddPicture,
            ),
            (Icon::Hide, "Hide", "A box that blurs or covers something, like a face or a name.", Action::AddCover),
        ] {
            if widgets::button(ui, Some(icon), text, Weight::Normal).on_hover_text(tip).clicked() {
                *cx.action = Some(action);
            }
        }
    });
    // A video has no white bars around it.
    let film = cx.s.tool == Tool::Compress;
    let Canvas { caption, below, .. } = &mut *cx.canvas;
    for (name, text, hint) in [("Caption", caption, "in a white bar above it"), ("Caption below", below, "in a white bar below it")].into_iter().filter(|_| !film) {
        row(ui, name, |ui, label| {
            let width = ui.available_width();
            field(ui, text, hint, width, label)
        });
    }
    let (mut remove, mut front) = (None, None);
    // The one in front is on top of the list, as in every drawing program.
    for at in (0..cx.canvas.layers.len()).rev() {
        let id = cx.canvas.layers[at].id;
        let here = *cx.layer == Some(id);
        let (icon, name) = describe(&cx.canvas.layers[at]);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, Icon::Close, &format!("Remove {name}")).clicked() {
                    remove = Some(at);
                }
                if at + 1 < cx.canvas.layers.len() && widgets::icon_button(ui, Icon::Front, "Bring to the front").clicked() {
                    front = Some(at);
                }
                if layer_row(ui, icon, &name, here).clicked() {
                    *cx.layer = if here { None } else { Some(id) };
                }
            });
        });
        if here {
            // A picture has no time to choose from.
            let seconds = cx.editor.as_ref().filter(|_| cx.s.tool != Tool::Images).and_then(|editor| editor.seconds());
            let moment = cx.editor.as_ref().and_then(|editor| editor.moment());
            let write = cx.editor.as_mut().is_some_and(|editor| std::mem::take(&mut editor.write));
            Frame::new().inner_margin(Margin { left: 10, right: 0, top: 2, bottom: 8 }).show(ui, |ui| {
                controls(ui, &mut cx.canvas.layers[at], cx.fonts, seconds, moment, write);
            });
        }
    }
    if let Some(at) = front {
        let layer = cx.canvas.layers.remove(at);
        cx.canvas.layers.push(layer);
    }
    if let Some(at) = remove {
        cx.canvas.layers.remove(at);
    }
}

fn describe(layer: &Layer) -> (Icon, String) {
    match &layer.what {
        What::Text(words) if words.text.trim().is_empty() => (Icon::Text, "empty text".into()),
        What::Text(words) => (Icon::Text, words.text.split_whitespace().collect::<Vec<_>>().join(" ")),
        What::Picture { path, .. } => (Icon::Image, crate::app::file_name(path)),
        What::Cover { how, .. } => (Icon::Hide, how.label().to_lowercase()),
    }
}

fn layer_row(ui: &mut Ui, icon: Icon, name: &str, here: bool) -> Response {
    let p = Palette::of(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, here, name));
    let hover = ui.ctx().animate_bool(response.id, response.hovered() || here);
    ui.painter().rect_filled(rect, 7.0, p.raised.gamma_multiply(hover));
    if here {
        ui.painter().rect_stroke(rect, 7.0, Stroke::new(1.0, p.accent), StrokeKind::Inside);
    }
    let ink = if here { p.ink } else { p.ink_2 };
    icon.paint(ui.painter(), rect.left_center() + vec2(17.0, 0.0), 14.0, ink);
    let mut job = text::LayoutJob::simple_singleline(name.into(), mono(12.5), ink);
    job.wrap = text::TextWrapping::truncate_at_width(rect.width() - 44.0);
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(rect.left_center() + vec2(34.0, -galley.size().y / 2.0), galley, ink);
    widgets::focus_ring(ui, &response, 7.0);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// `length` is how long it can show, and `moment` what the window shows of a video.
fn controls(ui: &mut Ui, layer: &mut Layer, fonts: &[String], length: Option<f64>, moment: Option<f64>, write: bool) {
    let mut turns = true;
    let mut fades = true;
    match &mut layer.what {
        What::Text(words) => text(ui, words, fonts, write),
        What::Picture { width, .. } => {
            amount(ui, "Size", width, 0.02..=1.5, 0.3, percent, true, "Or drag a corner in the editor.");
        }
        What::Cover { how, strength, color: ink, .. } => {
            segmented(ui, "cover", how, true);
            if *how == Cover::Solid {
                color(ui, "Color", ink);
            } else {
                (turns, fades) = (false, false);
                let tip = "For a password or a name, Color is the safe choice: blurred text can sometimes be \
                           read back.";
                amount(ui, "Strength", strength, 0.0..=1.0, 0.4, percent, true, tip);
            }
        }
    }
    if fades {
        amount(ui, "Opacity", &mut layer.opacity, 0.05..=1.0, 1.0, percent, true, "");
    }
    if turns {
        amount(ui, "Rotate", &mut layer.turn, -180.0..=180.0, 0.0, degrees, true, "Or drag the round handle in the editor.");
    }
    let Some(length) = length.filter(|length| *length > 0.2) else { return };
    let mut from = layer.from.min(length - 0.1);
    let mut to = layer.to.unwrap_or(length).clamp(from, length);
    row(ui, "Shows", |ui, _| {
        let all = from <= 0.0 && to >= length - 0.05;
        let text = if all { "all the time".into() } else { format!("{from:.1} to {to:.1} s") };
        let width = ui.available_width() - 116.0;
        let slider = RangeSlider::new(&mut from, &mut to, 0.0..=length).min_separation(0.1).show_value(false);
        let response = widgets::slider_style(ui, width, slider);
        ui.label(RichText::new(text).font(mono(12.0)).color(Palette::of(ui.ctx()).ink_2));
        if response.changed() {
            layer.from = if from < 0.05 { 0.0 } else { from };
            layer.to = Some(to).filter(|to| *to < length - 0.05);
        }
        response
    });
    // A slider is too coarse for a long video.
    let Some(moment) = moment else { return };
    row(ui, "", |ui, _| {
        let tip = "Shows from the moment that you see now. Look around with the bar under the video.";
        let first = widgets::button(ui, None, "From here", Weight::Normal).on_hover_text(tip);
        if first.clicked() {
            layer.from = moment;
            layer.to = layer.to.filter(|to| *to > moment);
        }
        if widgets::button(ui, None, "Until here", Weight::Normal).on_hover_text("Gone from this moment on.").clicked() && moment > 0.0 {
            layer.to = Some(moment);
            layer.from = if layer.from < moment { layer.from } else { 0.0 };
        }
        first
    });
}

fn text(ui: &mut Ui, words: &mut Words, fonts: &[String], write: bool) {
    let output = TextEdit::multiline(&mut words.text)
        .hint_text("your text")
        .margin(Margin::symmetric(9, 7))
        .desired_rows(2)
        .desired_width(ui.available_width())
        .show(ui);
    if write {
        // Ready to type over what is there.
        let all = text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(words.text.chars().count()));
        let mut state = output.state;
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), output.response.id);
        output.response.request_focus();
    }
    font(ui, &mut words.font, fonts);
    amount(ui, "Size", &mut words.size, 0.03..=0.6, 0.145, percent, true, "Or drag a corner in the editor.");
    row(ui, "Color", |ui, label| {
        let button = ui.color_edit_button_srgb(&mut words.color).labelled_by(label);
        check(ui, &mut words.bold, "Bold", true, "");
        button
    });
    menu(ui, "Behind it", &mut words.edge, true, "What keeps it readable on any picture.");
    if words.edge != Edge::Off {
        row(ui, "", |ui, _| {
            let response = ui.color_edit_button_srgb(&mut words.edge_color);
            let width = ui.available_width();
            widgets::slider_style(ui, width, Slider::new(&mut words.edge_size, 0.0..=0.3).show_value(false))
                .accessible_name("Thickness")
                .on_hover_text("How thick it is.");
            response
        });
    }
}

/// Every font on this computer, with a field to find one.
fn font(ui: &mut Ui, value: &mut String, fonts: &[String]) {
    row(ui, "Font", |ui, label| {
        let find = ui.scope_id().with("find a font");
        ComboBox::from_id_salt("font")
            .width(ui.available_width())
            .height(320.0)
            .truncate()
            .icon(widgets::menu_icon)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .selected_text(value.as_str())
            .show_ui(ui, |ui| {
                let mut wanted: String = ui.data(|d| d.get_temp(find)).unwrap_or_default();
                field(ui, &mut wanted, "find", ui.available_width(), label);
                let search = wanted.to_lowercase();
                ui.data_mut(|d| d.insert_temp(find, wanted));
                let all = std::iter::once(FONT).chain(fonts.iter().map(String::as_str));
                for name in all.filter(|name| name.to_lowercase().contains(&search)) {
                    if ui.selectable_label(value == name, name).clicked() {
                        *value = name.into();
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label)
    });
}
