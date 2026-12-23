//! Color grading, the same for loops and pictures.

use crate::layers::Color;
use crate::options::Look;
use crate::plan::filter_path;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The numbers without a unit go from -1 to 1 or from 0 to 1, and 0 changes
/// nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grade {
    pub look: Look,
    pub brightness: f64,
    pub contrast: f64,
    pub shadows: f64,
    pub highlights: f64,
    /// Lifts black to a dark gray, like old film.
    pub fade: f64,
    /// Blue to orange, and green to magenta.
    pub warmth: f64,
    pub tint: f64,
    pub saturation: f64,
    /// Degrees.
    pub hue: f64,
    /// A color for the dark parts and one for the light parts, and how much.
    pub dark: (Color, f64),
    pub light: (Color, f64),
    /// A table of colors made in a video editor.
    pub lut: Option<PathBuf>,
    /// Below 0 is a blur.
    pub sharpness: f64,
    pub vignette: bool,
}

impl Default for Grade {
    fn default() -> Self {
        Self {
            look: Look::Off,
            brightness: 0.0,
            contrast: 0.0,
            shadows: 0.0,
            highlights: 0.0,
            fade: 0.0,
            warmth: 0.0,
            tint: 0.0,
            saturation: 0.0,
            hue: 0.0,
            dark: ([0, 120, 130], 0.0),
            light: ([255, 150, 60], 0.0),
            lut: None,
            sharpness: 0.0,
            vignette: false,
        }
    }
}

impl Grade {
    /// The filters for a picture this wide.
    pub fn filters(&self, width: f64) -> Result<Vec<String>, String> {
        let mut chain: Vec<String> = Vec::new();
        let px = |part: f64, least: f64| (width / part).round().max(least);
        if self.warmth != 0.0 {
            let kelvin = 6500.0 - self.warmth * if self.warmth > 0.0 { 3500.0 } else { 13500.0 };
            chain.push(format!("colortemperature=temperature={kelvin:.0}:pl=1"));
        }
        if self.brightness != 0.0 || self.contrast != 0.0 {
            let slope = if self.contrast > 0.0 { 1.0 + 2.0 * self.contrast } else { 1.0 + self.contrast };
            let curve = format!("'clip((val-128)*{slope:.3}+{:.1},0,255)'", 128.0 + 128.0 * self.brightness);
            chain.push(format!("lutrgb=r={curve}:g={curve}:b={curve}"));
        }
        if self.saturation != 0.0 || self.hue != 0.0 {
            let color = if self.saturation > 0.0 { 1.0 + 2.0 * self.saturation } else { 1.0 + self.saturation };
            chain.push(format!("hue=s={color:.3}:h={:.1}", self.hue));
        }
        chain.extend(self.curves());
        let look = match self.look {
            Look::Off => String::new(),
            Look::Teal => {
                let usual = Self::default();
                let toned = Self { dark: (usual.dark.0, 0.7), light: (usual.light.0, 1.0), ..usual };
                toned.curves().unwrap_or_default() + ",hue=s=1.25"
            }
            Look::Film => "curves=r='0/.09 .5/.52 1/.95':g='0/.08 .5/.5 1/.94':b='0/.12 .5/.48 1/.86',hue=s=.85".into(),
            Look::Gray => "hue=s=0".into(),
            Look::Sepia => "colorchannelmixer=.393:.769:.189:0:.349:.686:.168:0:.272:.534:.131".into(),
            Look::Warm => "colortemperature=4300".into(),
            Look::Cold => "colortemperature=10500".into(),
            Look::Vintage => "curves=vintage".into(),
            Look::Cross => "curves=cross_process".into(),
            Look::Drama => "curves=strong_contrast,hue=s=1.4".into(),
            Look::Negative => "negate".into(),
            Look::Lines => "edgedetect=mode=colormix:high=0".into(),
            Look::Glitch => format!("rgbashift=rh=-{0}:bh={0}", px(80.0, 1.0)),
            Look::Pixels => format!("pixelize=w={0}:h={0}", px(60.0, 2.0)),
        };
        chain.extend(Some(look).filter(|look| !look.is_empty()));
        if let Some(lut) = &self.lut {
            if !lut.exists() {
                let name = lut.file_name().unwrap_or_default().to_string_lossy();
                return Err(format!("the LUT file {name} isn't there anymore"));
            }
            chain.push(format!("lut3d=file={}", filter_path(lut)));
        }
        match self.sharpness {
            blur if blur < 0.0 => chain.push(format!("gblur=sigma={:.2}", -blur * width / 60.0)),
            sharp if sharp > 0.0 => chain.push(format!("unsharp=5:5:{:.2}", sharp * 3.0)),
            _ => {}
        }
        if self.vignette {
            chain.push("vignette=angle=PI/3.5".into());
        }
        if !chain.is_empty() {
            chain.insert(0, "format=rgba".into());
        }
        Ok(chain)
    }
}

impl Grade {
    /// Everything that treats dark and light parts apart, as one curve for each
    /// of red, green and blue.
    fn curves(&self) -> Option<String> {
        let toned = self.dark.1 != 0.0 || self.light.1 != 0.0 || self.tint != 0.0;
        if !toned && self.shadows == 0.0 && self.highlights == 0.0 && self.fade == 0.0 {
            return None;
        }
        // How far a color is from the gray that is just as light.
        let toward = |(color, much): (Color, f64), channel: usize| {
            let parts = color.map(|v| f64::from(v) / 255.0);
            (parts[channel] - parts.iter().sum::<f64>() / 3.0) * much * 0.3
        };
        let black = 0.18 * self.fade;
        let curves = ["r", "g", "b"].into_iter().enumerate().map(|(channel, name)| {
            let (dark, light) = (toward(self.dark, channel), toward(self.light, channel));
            let tint = self.tint * if channel == 1 { -0.08 } else { 0.04 };
            let points = [
                (0.0, black + dark * 0.3),
                (0.25, 0.25 + 0.14 * self.shadows + 0.4 * black + dark + tint),
                (0.5, 0.5 + (dark + light) * 0.4 + tint),
                (0.75, 0.75 + 0.14 * self.highlights + light + tint),
                (1.0, 1.0 + light.min(0.0) * 0.3),
            ];
            let points = points.map(|(x, y)| format!("{x}/{:.3}", y.clamp(0.0, 1.0)));
            format!("{name}='{}'", points.join(" "))
        });
        Some(format!("curves={}", curves.collect::<Vec<_>>().join(":")))
    }
}

/// These filters, with what was clear before them clear again: many of them
/// forget that. `more` says that they make other parts clear as well.
pub(crate) fn keep_clear(chain: &str, more: bool) -> String {
    let end = if more {
        ",split[k3][k4];[k4]alphaextract[k5];[k5][k2]blend=all_mode=multiply[k6];[k3][k6]alphamerge"
    } else {
        "[k3];[k3][k2]alphamerge"
    };
    format!("format=rgba,split[k0][k1];[k1]alphaextract[k2];[k0]{chain}{end}")
}
