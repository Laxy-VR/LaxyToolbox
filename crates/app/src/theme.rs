//! The look: laxy.nl's palette and type, plus the icons.

use eframe::egui::*;
use laxy_core::config::PURPLE;
use laxy_core::gifenc::color;
use std::sync::Arc;

/// Every color in the app. Neutrals carry a whisper of the accent's hue and
/// follow it, so a green app gets green tinted darks, not purple ones.
#[derive(Clone, Copy)]
pub struct Palette {
    /// The queue, the darkest plane.
    pub ground: Color32,
    /// Sidebar, footer and settings.
    pub surface: Color32,
    /// Controls sitting on a surface.
    pub raised: Color32,
    pub line: Color32,
    /// Text, strongest first. All three are legal at small sizes on `surface`.
    pub ink: Color32,
    pub ink_2: Color32,
    pub ink_3: Color32,
    /// Fills only: too dark to read as text. `accent_ink` is for that.
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_ink: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub crit: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Button fill for a hue in degrees, laxy.nl's purple at 291. As dark in every
/// hue as white text needs; away from purple a bit lighter and softer.
pub fn fill(hue: f32) -> Color32 {
    shade(hue, 0.0)
}

/// The fill, lighter by `more`.
fn shade(hue: f32, more: f32) -> Color32 {
    let around = (hue - PURPLE).rem_euclid(360.0);
    let away = (around.min(360.0 - around) / 60.0).min(1.0);
    let [r, g, b] = color(0.485 + 0.07 * away + more, 0.116 - 0.032 * away, hue);
    Color32::from_rgb(r, g, b)
}

fn palette(hue: f32) -> Palette {
    let turn = wheel(fill(hue)) - wheel(fill(PURPLE));
    let tint = |hex| rotate(rgb(hex), turn);
    Palette {
        ground: tint(0x13141c),
        surface: tint(0x1a1b26),
        raised: tint(0x232438),
        line: tint(0x2d2e42),
        ink: tint(0xe8e9f2),
        ink_2: tint(0xb9bacd),
        ink_3: tint(0x8b8da6),
        accent: fill(hue),
        accent_hover: shade(hue, 0.048),
        accent_ink: shade(hue, 0.216),
        ok: rgb(0x34d399),
        warn: rgb(0xfbbf24),
        crit: rgb(0xf97a7a),
    }
}

/// (hue in sixths of a turn, smallest channel, largest channel)
fn split(c: Color32) -> (f32, f32, f32) {
    let [r, g, b, _] = c.to_array().map(f32::from);
    let (min, max) = (r.min(g).min(b), r.max(g).max(b));
    let d = (max - min).max(1.0);
    let h = if max == r {
        (g - b) / d
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h, min, max)
}

fn wheel(c: Color32) -> f32 {
    split(c).0
}

fn rotate(c: Color32, sixths: f32) -> Color32 {
    let (h, min, max) = split(c);
    let channel = |offset: f32| {
        let x = (h + sixths + offset).rem_euclid(6.0);
        let level = (2.0 - (x - 3.0).abs()).clamp(0.0, 1.0);
        (max - level * (max - min)).round() as u8
    };
    // Each channel dips to `min` on the far side of the wheel from its own hue.
    Color32::from_rgb(channel(0.0), channel(4.0), channel(2.0))
}

impl Palette {
    pub fn of(ctx: &Context) -> Self {
        ctx.data(|d| d.get_temp(Id::NULL)).unwrap_or_else(|| palette(PURPLE))
    }
}

pub fn sans(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Emphasis: headings, the primary button, file names.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

/// Paths, file facts and measurements. Never for ordinary labels.
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    let dm_sans = |weight: f32| {
        FontData::from_static(include_bytes!("../../../assets/DMSans.ttf")).tweak(FontTweak {
            coords: epaint::text::VariationCoords::new([(b"wght", weight)]),
            ..Default::default()
        })
    };
    let plex = FontData::from_static(include_bytes!("../../../assets/IBMPlexMono-Regular.ttf"));
    let brand = FontData::from_static(include_bytes!("../../../assets/JetBrainsMono-Bold.ttf"));
    for (name, family, data) in [
        ("sans", FontFamily::Proportional, dm_sans(420.0)),
        ("medium", FontFamily::Name("medium".into()), dm_sans(600.0)),
        ("mono", FontFamily::Monospace, plex),
        ("brand", FontFamily::Name("brand".into()), brand),
    ] {
        fonts.font_data.insert(name.into(), Arc::new(data));
        fonts.families.insert(family, vec![name.into()]);
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &Context, hue: f32) {
    let p = palette(hue);
    ctx.data_mut(|d| d.insert_temp(Id::NULL, p));
    ctx.set_theme(Theme::Dark);
    ctx.style_mut_of(Theme::Dark, |style| {
        style.text_styles = [
            (TextStyle::Small, sans(12.0)),
            (TextStyle::Body, sans(14.0)),
            (TextStyle::Button, sans(14.0)),
            (TextStyle::Heading, medium(17.0)),
            (TextStyle::Monospace, mono(12.5)),
        ]
        .into();
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.45;
        style.animation_time = 0.16;

        let s = &mut style.spacing;
        s.item_spacing = vec2(8.0, 8.0);
        s.button_padding = vec2(12.0, 6.0);
        s.interact_size = vec2(32.0, 32.0);
        s.icon_width = 18.0;
        s.icon_width_inner = 10.0;
        s.icon_spacing = 8.0;
        s.combo_height = 340.0;
        s.menu_margin = Margin::same(6);
        s.slider_rail_height = 4.0;
        // Always there, so a panel shows that it goes on below.
        s.scroll = style::ScrollStyle { bar_width: 6.0, ..style::ScrollStyle::thin() };
        s.scroll.foreground_color = true;
        s.scroll.dormant_handle_opacity = 0.3;
        s.tooltip_width = 320.0;

        let v = &mut style.visuals;
        v.panel_fill = p.ground;
        v.window_fill = p.raised;
        v.window_stroke = Stroke::new(1.0, p.line);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.popup_shadow =
            Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
        v.extreme_bg_color = p.ground;
        v.text_edit_bg_color = Some(p.ground);
        v.faint_bg_color = p.raised;
        v.selection.bg_fill = p.accent;
        v.selection.stroke = Stroke::new(1.0, p.ink);
        v.hyperlink_color = p.accent_ink;
        v.weak_text_color = Some(p.ink_3);
        v.warn_fg_color = p.warn;
        v.error_fg_color = p.crit;
        v.slider_trailing_fill = true;
        v.handle_shape = style::HandleShape::Circle;
        v.disabled_alpha = 0.42;
        v.interact_cursor = Some(CursorIcon::PointingHand);

        let state = |fill: Color32, edge: Color32, ink: Color32| style::WidgetVisuals {
            bg_fill: fill,
            weak_bg_fill: fill,
            bg_stroke: Stroke::new(1.0, edge),
            corner_radius: CornerRadius::same(7),
            fg_stroke: Stroke::new(1.0, ink),
            expansion: 0.0,
        };
        v.widgets.noninteractive = state(p.surface, p.line, p.ink_2);
        v.widgets.inactive = state(p.raised, p.line.lerp_to_gamma(p.ink_3, 0.25), p.ink);
        v.widgets.hovered = state(p.raised.lerp_to_gamma(p.accent, 0.22), p.accent, p.ink);
        v.widgets.active = state(p.raised.lerp_to_gamma(p.accent, 0.4), p.accent_ink, p.ink);
        v.widgets.open = state(p.raised, p.accent, p.ink);
    });
}

/// Icons on a 16 by 16 grid, all drawn with the same round 1.4 line.
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Compress,
    Loop,
    Image,
    Wave,
    Download,
    Gear,
    Plus,
    Minus,
    Folder,
    Close,
    Chevron,
    Film,
    Copy,
    More,
    Play,
    Pause,
    Text,
    /// A picture above a list.
    Stage,
    /// Something hidden: a square of blocks.
    Hide,
    Front,
    /// Two halves with a line between them.
    Split,
    Undo,
    Redo,
    /// Back to where it begins.
    Start,
}

impl Icon {
    pub fn paint(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        let k = size / 16.0;
        let at = |x: f32, y: f32| center + vec2(x - 8.0, y - 8.0) * k;
        let stroke = Stroke::new(1.4 * k.max(0.9), color);
        let path = |points: &[(f32, f32)]| {
            painter.line(points.iter().map(|&(x, y)| at(x, y)).collect(), stroke);
        };
        let frame = |x0: f32, y0: f32, x1: f32, y1: f32| {
            let rect = Rect::from_min_max(at(x0, y0), at(x1, y1));
            painter.rect_stroke(rect, 2.0 * k, stroke, StrokeKind::Middle);
        };
        match self {
            // Two arrows pushing toward a center line.
            Self::Compress => {
                path(&[(2.0, 8.0), (14.0, 8.0)]);
                path(&[(8.0, 1.5), (8.0, 5.5)]);
                path(&[(5.8, 3.6), (8.0, 5.6), (10.2, 3.6)]);
                path(&[(8.0, 14.5), (8.0, 10.5)]);
                path(&[(5.8, 12.4), (8.0, 10.4), (10.2, 12.4)]);
            }
            Self::Loop => {
                path(&[(2.5, 7.5), (2.5, 6.0), (4.0, 4.5), (13.0, 4.5)]);
                path(&[(10.8, 2.3), (13.2, 4.5), (10.8, 6.7)]);
                path(&[(13.5, 8.5), (13.5, 10.0), (12.0, 11.5), (3.0, 11.5)]);
                path(&[(5.2, 9.3), (2.8, 11.5), (5.2, 13.7)]);
            }
            Self::Image => {
                frame(2.0, 3.0, 14.0, 13.0);
                painter.circle_stroke(at(5.6, 6.4), 1.2 * k, stroke);
                path(&[(3.0, 12.0), (7.0, 8.8), (9.0, 10.4), (11.4, 7.6), (13.6, 10.0)]);
            }
            Self::Wave => {
                for (x, h) in [(2.5, 2.0), (5.25, 4.5), (8.0, 6.0), (10.75, 3.5), (13.5, 1.5)] {
                    path(&[(x, 8.0 - h), (x, 8.0 + h)]);
                }
            }
            Self::Download => {
                path(&[(8.0, 2.0), (8.0, 10.0)]);
                path(&[(4.8, 7.0), (8.0, 10.2), (11.2, 7.0)]);
                path(&[(2.5, 11.0), (2.5, 13.5), (13.5, 13.5), (13.5, 11.0)]);
            }
            // Three sliders: these are preferences, and it reads better small
            // than a cog does.
            Self::Gear => {
                for (y, x) in [(4.0, 10.5), (8.0, 5.0), (12.0, 9.0)] {
                    path(&[(2.0, y), (x - 1.6, y)]);
                    path(&[(x + 1.6, y), (14.0, y)]);
                    painter.circle_stroke(at(x, y), 1.6 * k, stroke);
                }
            }
            Self::Plus => {
                path(&[(8.0, 3.0), (8.0, 13.0)]);
                path(&[(3.0, 8.0), (13.0, 8.0)]);
            }
            Self::Minus => path(&[(3.0, 8.0), (13.0, 8.0)]),
            Self::Folder => path(&[
                (2.0, 12.8),
                (2.0, 3.5),
                (6.2, 3.5),
                (7.8, 5.3),
                (14.0, 5.3),
                (14.0, 12.8),
                (2.0, 12.8),
            ]),
            Self::Close => {
                path(&[(4.0, 4.0), (12.0, 12.0)]);
                path(&[(12.0, 4.0), (4.0, 12.0)]);
            }
            Self::Chevron => path(&[(4.5, 6.5), (8.0, 10.0), (11.5, 6.5)]),
            Self::Film => {
                frame(2.0, 3.0, 14.0, 13.0);
                path(&[(5.2, 3.0), (5.2, 13.0)]);
                path(&[(10.8, 3.0), (10.8, 13.0)]);
                for y in [6.3, 9.7] {
                    path(&[(2.0, y), (5.2, y)]);
                    path(&[(10.8, y), (14.0, y)]);
                }
            }
            Self::Copy => {
                frame(5.0, 5.0, 13.5, 13.5);
                path(&[(2.5, 10.5), (2.5, 2.5), (10.5, 2.5)]);
            }
            Self::Play => path(&[(4.5, 2.5), (12.8, 8.0), (4.5, 13.5), (4.5, 2.5)]),
            Self::Pause => {
                path(&[(5.2, 3.0), (5.2, 13.0)]);
                path(&[(10.8, 3.0), (10.8, 13.0)]);
            }
            Self::Text => {
                path(&[(3.0, 5.2), (3.0, 3.0), (13.0, 3.0), (13.0, 5.2)]);
                path(&[(8.0, 3.0), (8.0, 13.0)]);
                path(&[(5.8, 13.0), (10.2, 13.0)]);
            }
            Self::Hide => {
                for (x, y) in [(2.5, 2.5), (9.5, 2.5), (6.0, 6.0), (2.5, 9.5), (9.5, 9.5)] {
                    painter.rect_filled(Rect::from_min_max(at(x, y), at(x + 4.0, y + 4.0)), 0.0, color);
                }
            }
            Self::Stage => {
                frame(2.0, 2.0, 14.0, 9.0);
                path(&[(2.0, 11.6), (14.0, 11.6)]);
                path(&[(2.0, 14.2), (14.0, 14.2)]);
            }
            // An arrow to a line above it.
            Self::Front => {
                path(&[(3.0, 2.5), (13.0, 2.5)]);
                path(&[(8.0, 13.5), (8.0, 5.8)]);
                path(&[(4.8, 8.8), (8.0, 5.6), (11.2, 8.8)]);
            }
            Self::Split => {
                path(&[(5.5, 3.5), (2.0, 3.5), (2.0, 12.5), (5.5, 12.5)]);
                path(&[(10.5, 3.5), (14.0, 3.5), (14.0, 12.5), (10.5, 12.5)]);
                path(&[(8.0, 1.5), (8.0, 14.5)]);
            }
            Self::Undo | Self::Redo => {
                let side = |x: f32| if self == Self::Undo { x } else { 16.0 - x };
                path(&[(3.0, 6.0), (10.0, 6.0), (12.6, 7.4), (13.4, 10.0), (12.6, 12.4)].map(|(x, y)| (side(x), y)));
                path(&[(6.0, 3.0), (3.0, 6.0), (6.0, 9.0)].map(|(x, y)| (side(x), y)));
            }
            Self::Start => {
                path(&[(3.5, 3.0), (3.5, 13.0)]);
                path(&[(12.8, 3.0), (6.0, 8.0), (12.8, 13.0), (12.8, 3.0)]);
            }
            Self::More => {
                for x in [3.5, 8.0, 12.5] {
                    painter.circle_filled(at(x, 8.0), 1.2 * k, color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance contrast.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |c: Color32| {
            let l = Rgba::from(c);
            0.2126 * l.r() + 0.7152 * l.g() + 0.0722 * l.b()
        };
        let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
        (a / b).max(b / a)
    }

    #[test]
    fn text_is_readable_in_every_hue() {
        for hue in 0..360 {
            let p = palette(hue as f32);
            for back in [p.ground, p.surface, p.raised] {
                for ink in [p.ink, p.ink_2, p.ink_3, p.accent_ink, p.ok, p.warn, p.crit] {
                    let ratio = contrast(ink, back);
                    assert!(ratio >= 4.5, "{hue}: {ink:?} on {back:?} is {ratio:.2}");
                }
            }
            let ratio = contrast(Color32::WHITE, p.accent);
            assert!(ratio >= 4.5, "{hue}: button text is {ratio:.2}");
        }
    }

    #[test]
    fn hue_rotation() {
        assert_eq!(fill(PURPLE), rgb(0x60519b), "laxy.nl's own");
        assert_eq!(rotate(rgb(0x60519b), 0.0), rgb(0x60519b));
        assert_eq!(rotate(rgb(0xff0000), 2.0), rgb(0x00ff00));
        assert_eq!(rotate(rgb(0x808080), 1.5), rgb(0x808080));
    }
}
