use super::{Cx, Page, colors, crop};
use crate::theme::Icon;
use crate::widgets::{check, folded, heading, menu};
use eframe::egui::*;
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

    heading(ui, "picture");
    menu(ui, "Resize", &mut cx.s.img_resize, true, "");
    crop(ui, cx, true);
    menu(ui, "Rotate", &mut cx.s.img_rotate, true, "Fix a sideways photo, or mirror it.");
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
}
