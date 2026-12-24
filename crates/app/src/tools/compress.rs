use super::{Cx, Page, crop, gif, join, percent, track, trim};
use crate::app::Action;
use crate::theme::{Icon, Palette, mono, sans};
use crate::widgets::{
    self, Weight, amount, check, field, fold, heading, menu, menu_of, row, segmented, slider_style,
};
use eframe::egui::*;
use laxy_core::media::Kind;
use laxy_core::options::*;
use laxy_core::settings::Subtitles;

pub const PAGE: Page = Page {
    name: "compress",
    icon: Icon::Compress,
    action: "Start compression",
    accepts: |job| matches!(job.kind, Kind::Video | Kind::Gif),
    settings,
};

fn settings(ui: &mut Ui, cx: &mut Cx) {
    // A lossless cut ignores every encode setting.
    let encodes = !cx.s.cut_only;
    segmented(ui, "goal", &mut cx.s.goal, encodes);
    if cx.s.goal != Goal::Quality {
        size_limit(ui, cx, encodes);
    }

    heading(ui, "video");
    menu(
        ui,
        "Codec",
        &mut cx.s.codec,
        encodes,
        "H.265 is the best all-round choice. AV1 makes the smallest files but needs a fairly \
         modern device to play. H.264 plays on everything but is the largest.",
    );
    let hardware = cx.hardware();
    if !hardware.contains(&cx.s.hardware) {
        // This card can't do the codec that was just picked.
        cx.s.hardware = Hardware::Cpu;
    }
    if hardware.len() > 1 {
        menu_of(
            ui,
            "Hardware",
            &mut cx.s.hardware,
            &hardware,
            encodes,
            "GPU is much faster. CPU gives slightly better quality per megabyte. Only graphics \
             cards that pass a real test encode are listed.",
        );
    }
    if let Some(problem) = cx.gpus.iter().find_map(|g| g.problem) {
        let ink = Palette::of(ui.ctx()).ink_3;
        ui.label(RichText::new(problem).size(12.5).color(ink));
    }
    if cx.s.goal == Goal::Quality {
        quality(ui, cx, encodes);
    }
    menu(
        ui,
        "Resolution",
        &mut cx.s.resolution,
        encodes,
        "Downscale the video. Keep original unless you want a smaller frame size.",
    );
    if cx.s.goal != Goal::Quality {
        check(
            ui,
            &mut cx.s.shrink_to_fit,
            "Lower the resolution if needed",
            encodes && cx.s.resolution == Resolution::Keep,
            "When the size is too tight for the original, a sharp 720p looks better than a 1080p \
             full of blocks. Only while Resolution is on Keep original.",
        );
    }
    menu(
        ui,
        "Audio",
        &mut cx.s.audio,
        encodes,
        "Copy keeps the original audio untouched. Boost quiet audio brings a too quiet mic up to \
         a normal level. Remove audio strips the sound entirely.",
    );

    let heard = encodes && cx.s.audio != AudioMode::Remove;
    let tip = "For a clip that is too quiet or too loud. Twice as much is 200%. Test 5 seconds lets you hear it.";
    amount(ui, "Volume", &mut cx.s.volume, 0.0..=4.0, 1.0, percent, heard, tip);

    let sample = !cx.sampling && cx.job.is_some() && encodes;
    let button = |ui: &mut Ui| widgets::button(ui, None, "Test 5 seconds", Weight::Normal);
    let tip = "Encodes 5 seconds from the middle of the selected video at this quality and opens it.";
    if ui.add_enabled_ui(sample, button).inner.on_hover_text(tip).clicked() {
        *cx.action = Some(Action::Sample);
    }

    heading(ui, "trim");
    trim(ui, cx);
    join(ui, cx, cx.s.goal != Goal::Split || cx.s.cut_only);
    check(
        ui,
        &mut cx.s.cut_only,
        "Cut only (no re-encode)",
        true,
        "Trim without re-encoding: instant and lossless, but cut points snap to keyframes, so it \
         may start a second or two early.",
    );

    if cx.job.is_some() || *cx.same_cut {
        heading(ui, "on the picture");
        ui.add_enabled_ui(encodes, |ui| gif::layers(ui, cx));
    }

    fold(ui, "advanced", &mut cx.s.advanced);
    if cx.s.advanced {
        more(ui, cx, encodes);
    }
}

fn size_limit(ui: &mut Ui, cx: &mut Cx, enabled: bool) {
    let split = cx.s.goal == Goal::Split;
    let ink = Palette::of(ui.ctx()).ink_3;
    ui.add_enabled_ui(enabled, |ui| {
        row(ui, if split { "Max per part" } else { "Max size" }, |ui, label| {
            let response = field(ui, &mut cx.s.size, "1000", 64.0, label);
            ui.label(RichText::new("MB").color(ink));
            for (name, mb, tip) in [
                ("20", "20", "Discord's limit"),
                ("1 GB", "1000", "Discord's limit with Nitro"),
            ] {
                if widgets::button(ui, None, name, Weight::Normal).on_hover_text(tip).clicked() {
                    cx.s.size = mb.into();
                }
            }
            response
        });
        if split {
            menu(ui, "Parts", &mut cx.s.parts, enabled, "Auto picks the fewest parts that still look good.");
        }
    });
}

fn quality(ui: &mut Ui, cx: &mut Cx, enabled: bool) {
    let p = Palette::of(ui.ctx());
    let response = row(ui, "Quality", |ui, label| {
        let slider = Slider::new(&mut cx.s.crf, 16..=32).show_value(false);
        let width = ui.available_width() - 34.0;
        let response = ui.add_enabled_ui(enabled, |ui| slider_style(ui, width, slider)).inner;
        let response = response.labelled_by(label);
        ui.label(RichText::new(cx.s.crf.to_string()).font(mono(13.0)).color(p.ink));
        response
    });
    // The numbers run the other way around, so say which end is which.
    let ends = |ui: &Ui, y: f32| {
        let small = |x: f32, align, text: &str| {
            ui.painter().text(pos2(x, y), align, text, sans(11.5), p.ink_3);
        };
        small(response.rect.left(), Align2::LEFT_TOP, "better");
        small(response.rect.right(), Align2::RIGHT_TOP, "smaller");
    };
    ends(ui, response.rect.bottom() - 2.0);
    ui.add_space(9.0);
    response.on_hover_text(
        "Lower looks better and is bigger, higher is smaller and softer. Around 18 is near \
         lossless, around 28 is small.",
    );
}

fn more(ui: &mut Ui, cx: &mut Cx, enabled: bool) {
    let cpu = cx.s.hardware == Hardware::Cpu;
    menu(
        ui,
        "Encode speed",
        &mut cx.s.preset,
        enabled && cpu,
        "Slower squeezes the file a little smaller at the same quality, but takes longer.",
    );
    menu(ui, "Frame rate", &mut cx.s.fps, enabled, "");
    menu(
        ui,
        "Playback",
        &mut cx.s.speed,
        enabled,
        "Play the video faster (timelapse) or slower. The audio is re-timed to match, and 2x \
         roughly halves the file size.",
    );
    menu(
        ui,
        "Crop",
        &mut cx.s.crop,
        enabled,
        "Remove black bars measures each file and cuts the bars off. Vertical and square crop the \
         center.",
    );
    crop(ui, cx, enabled);
    menu(
        ui,
        "Rotate",
        &mut cx.s.rotate,
        enabled,
        "Fix a phone video recorded sideways, or mirror the picture.",
    );
    menu(
        ui,
        "Denoise",
        &mut cx.s.denoise,
        enabled,
        "Softens film grain and sensor noise. Grainy footage compresses far better with Light on.",
    );
    subtitles(ui, cx, enabled);
    track(ui, "Audio track", &mut cx.s.audio_track, cx.tracks, enabled);
}

fn subtitles(ui: &mut Ui, cx: &mut Cx, enabled: bool) {
    const TIP: &str = "Burn subtitles permanently into the picture. Matching uses the file with \
                       the same name as each video (clip.srt next to clip.mp4).";
    row(ui, "Subtitles", |ui, label| {
        let current = match &cx.s.subtitles {
            Subtitles::Off => "No subtitles".into(),
            Subtitles::Auto => "Matching file".into(),
            Subtitles::File(path) => {
                path.file_name().unwrap_or_default().to_string_lossy().into_owned()
            }
        };
        ui.add_enabled_ui(enabled, |ui| {
            ComboBox::from_id_salt("subtitles")
                .width(ui.available_width())
                .icon(widgets::menu_icon)
                .truncate()
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut cx.s.subtitles, Subtitles::Off, "No subtitles");
                    ui.selectable_value(&mut cx.s.subtitles, Subtitles::Auto, "Matching file");
                    let picking = matches!(cx.s.subtitles, Subtitles::File(_));
                    if ui.selectable_label(picking, "Choose a file…").clicked() {
                        *cx.action = Some(Action::PickSubtitles);
                    }
                })
                .response
                .labelled_by(label)
        })
        .inner
    })
    .on_hover_text(TIP);
}
