use super::{Cx, Page};
use crate::app::Action;
use crate::theme::{Icon, Palette, mono};
use crate::widgets::{check, heading, menu};
use eframe::egui::*;

pub const PAGE: Page = Page {
    name: "download",
    icon: Icon::Download,
    action: "Download",
    accepts: |_| false,
    settings,
};

fn settings(ui: &mut Ui, cx: &mut Cx) {
    heading(ui, "link");
    let label = ui.label("YouTube, Twitter and most other sites").id;
    let field = ui.add(
        TextEdit::singleline(cx.url)
            .hint_text("https://")
            .font(mono(13.0))
            .margin(Margin::symmetric(10, 9))
            .desired_width(f32::INFINITY),
    );
    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        *cx.action = Some(Action::Start);
    }
    field.labelled_by(label);

    heading(ui, "quality");
    menu(ui, "Resolution", &mut cx.s.dl_resolution, !cx.s.dl_audio, "");
    menu(
        ui,
        "Cookies",
        &mut cx.s.dl_cookies,
        true,
        "If a site only gives low quality or needs a login, pick a browser you're signed into and \
         it downloads as that browser.",
    );
    check(ui, &mut cx.s.dl_audio, "Audio only (MP3)", true, "");
    check(
        ui,
        &mut cx.s.dl_playlist,
        "Whole playlist",
        true,
        "Download every video the link points to. Each one joins the queue as it finishes.",
    );
    ui.add_space(6.0);
    let ink = Palette::of(ui.ctx()).ink_3;
    ui.label(
        RichText::new(
            "Sites already compress their videos, so downloads are left as they are. Links \
             protected by DRM won't work.",
        )
        .size(12.5)
        .color(ink),
    );
}
