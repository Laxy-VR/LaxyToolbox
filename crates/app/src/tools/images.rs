use super::{Cx, Page, colors, crop, gif, percent, pixels};
use crate::theme::{Icon, Palette};
use crate::widgets::{amount, check, folded, heading, menu};
use eframe::egui::*;
use laxy_core::estimate::image_output_dims;
use laxy_core::media::Kind;
use laxy_core::options::*;

pub const PAGE: Page = Page {
    name: "images",
    icon: Icon::Image,
    action: "Convert images",
    accepts: |job| job.kind == Kind::Image,
    settings,
};

fn settings(ui: &mut Ui, cx: &mut Cx) {
    heading(ui, "format");
    menu(
        ui,
        "Save as",
        &mut cx.s.img_format,
        true,
        "WebP keeps transparency and is small. AVIF is smallest. JPEG and AVIF flatten \
         transparency onto white. PNG is lossless. iPhone HEIC photos work as input.",
    );
    let lossy = cx.s.img_format != ImgFormat::Png;
    menu(ui, "Quality", &mut cx.s.img_quality, lossy, "");
    menu(
        ui,
        "Size limit",
        &mut cx.s.img_max,
        true,
        "Lowers the quality, then shrinks the picture, until the file fits (Discord: 256 KB \
         emoji, 512 KB stickers).",
    );

    if cx.job.is_some() || *cx.same_cut {
        heading(ui, "on the picture");
        if cx.several || *cx.same_cut {
            let tip = "Off: every picture has its own text and stickers. On: all of them get the same, like \
                       your name in a corner.";
            check(ui, cx.same_cut, "Same on every picture", true, tip);
        }
        gif::layers(ui, cx);
    }

    heading(ui, "picture");
    menu(ui, "Resize", &mut cx.s.img_resize, true, "Custom is any size in pixels.");
    let now = cx.job.and_then(|job| Some(image_output_dims(job.info.as_ref()?.shape(job.crop), cx.s)));
    let typed = cx.s.img_resize == ImgResize::Custom;
    if pixels(ui, typed, &mut cx.s.img_custom_w, &mut cx.s.img_custom_h, now) {
        cx.s.img_resize = ImgResize::Custom;
    }
    if matches!(cx.s.img_custom(), (Some(_), Some(_))) {
        let tip = "When the picture has another shape than that size. Empty edges are see-through, or \
                   white in a JPEG or AVIF.";
        menu(ui, "Other shapes", &mut cx.s.img_fit, true, tip);
    }
    crop(ui, cx, true);
    menu(ui, "Rotate", &mut cx.s.img_rotate, true, "Fix a sideways photo, or mirror it.");
    let tip = "Takes out the grain of a photo made in the dark. Too much makes skin look like plastic.";
    amount(ui, "Denoise", &mut cx.s.img_denoise, 0.0..=1.0, 0.0, percent, true, tip);
    check(
        ui,
        &mut cx.s.img_strip,
        "Strip metadata (EXIF, GPS)",
        true,
        "Removes hidden info like camera model, date and location. A good idea before sharing \
         photos publicly.",
    );
    if folded(ui, "colors") {
        colors(ui, &mut cx.s.img_grade, cx.action);
    }
    if folded(ui, "edges") {
        let s = &mut *cx.s;
        gif::frame(ui, &mut s.img_corners, &mut s.img_border, &mut s.img_border_color, true);
        if s.img_corners > 0.0 && matches!(s.img_format, ImgFormat::Jpeg | ImgFormat::Avif) {
            let ink = Palette::of(ui.ctx()).ink_3;
            ui.label(RichText::new("White outside the corners: only WebP and PNG can be see-through.").size(12.5).color(ink));
        }
    }
}
