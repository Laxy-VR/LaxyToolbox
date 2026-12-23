use super::{Cx, Page, join, track, trim};
use crate::theme::Icon;
use crate::widgets::{check, heading, menu};
use eframe::egui::*;
use laxy_core::media::Kind;
use laxy_core::options::*;

pub const PAGE: Page = Page {
    name: "audio",
    icon: Icon::Wave,
    action: "Extract audio",
    accepts: |job| {
        job.kind != Kind::Image && job.info.as_ref().is_none_or(|i| i.audio_codec.is_some())
    },
    settings,
};

fn settings(ui: &mut Ui, cx: &mut Cx) {
    // A stream copy can't be re-timed or normalized.
    let encodes = cx.s.aud_format != AudFormat::Copy;
    heading(ui, "format");
    menu(
        ui,
        "Save as",
        &mut cx.s.aud_format,
        true,
        "Copy original takes the audio out untouched: instant and no quality loss. Opus is the \
         smallest. FLAC and WAV are lossless, for editing.",
    );
    let lossy = cx.s.aud_format.is_lossy();
    menu(ui, "Quality", &mut cx.s.aud_quality, lossy, "");

    heading(ui, "sound");
    menu(
        ui,
        "Playback",
        &mut cx.s.aud_speed,
        encodes,
        "Faster or slower (1.5x for voice recordings). Not available with Copy original.",
    );
    track(ui, "Track", &mut cx.s.aud_track, cx.tracks, true);
    check(
        ui,
        &mut cx.s.aud_normalize,
        "Normalize volume",
        encodes,
        "Quiet recordings get louder, harsh peaks get tamed.",
    );

    heading(ui, "trim");
    trim(ui, cx);
    join(ui, cx, encodes);
}
