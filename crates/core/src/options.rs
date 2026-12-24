//! Every menu in the app. The labels are what people see and also what the
//! config file stores, so changing one drops that saved choice for everybody.

/// One menu: a fixed list of choices, each with a label.
pub trait Choice: Copy + PartialEq + 'static {
    const ALL: &'static [Self];
    fn label(self) -> &'static str;
    fn from_label(label: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.label() == label)
    }
}

macro_rules! choices {
    ($($(#[$meta:meta])* $name:ident { $($var:ident = $label:literal),+ $(,)? })+) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($var),+ }

        impl Choice for $name {
            const ALL: &'static [Self] = &[$(Self::$var),+];
            fn label(self) -> &'static str {
                match self { $(Self::$var => $label),+ }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.label())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let label = <std::borrow::Cow<'de, str>>::deserialize(d)?;
                Self::from_label(&label)
                    .ok_or_else(|| serde::de::Error::custom(format!("unknown choice {label:?}")))
            }
        }
    )+};
}

choices! {
    Tool {
        Compress = "Compress",
        Gif = "GIF",
        Images = "Images",
        Audio = "Audio",
        Download = "Download",
    }
    /// What to do when the name of a new file is taken.
    Taken { Ask = "Ask me", Keep = "Keep both", Replace = "Replace it" }
    TextSize { Small = "Small", Normal = "Normal", Large = "Large", Larger = "Extra large" }
    /// How the Compress tool decides on a size.
    Goal {
        Quality = "Best quality",
        Target = "Target size",
        Split = "Split to fit",
    }
    Codec {
        H265 = "H.265 (recommended)",
        Av1 = "AV1 (smallest, modern devices)",
        H264 = "H.264 (max compatibility)",
    }
    /// Only vendors that pass a real test encode are offered (probe::gpu_works).
    Hardware {
        Cpu = "CPU (best quality)",
        Nvenc = "NVIDIA GPU (fastest)",
        Amf = "AMD GPU (fastest)",
        Qsv = "Intel GPU (fast)",
    }
    /// Grain and sensor noise eat bitrate; a light denoise makes grainy footage
    /// compress much better at the same quality.
    Denoise { Off = "No denoise", Light = "Light", Medium = "Medium" }
    /// OBS recordings often carry the mic and the game as separate tracks.
    AudioTrack {
        Auto = "Auto (default track)",
        T1 = "Track 1",
        T2 = "Track 2",
        T3 = "Track 3",
        T4 = "Track 4",
        T5 = "Track 5",
        T6 = "Track 6",
        Mix = "Mix all tracks",
    }
    Parts { Auto = "Auto", P2 = "2", P3 = "3", P4 = "4", P6 = "6", P8 = "8" }
    Speed {
        X1 = "1x (normal)",
        X025 = "0.25x",
        X05 = "0.5x",
        X15 = "1.5x",
        X2 = "2x",
        X4 = "4x",
    }
    Rotate {
        Off = "No rotation",
        Right = "Rotate 90° right",
        Left = "Rotate 90° left",
        Half = "Rotate 180°",
        FlipH = "Flip horizontal",
        FlipV = "Flip vertical",
    }
    Crop {
        Off = "No crop",
        BlackBars = "Remove black bars",
        Vertical = "Vertical 9:16 (Shorts)",
        Square = "Square 1:1",
    }
    Preset {
        Ultrafast = "ultrafast",
        Superfast = "superfast",
        Veryfast = "veryfast",
        Faster = "faster",
        Fast = "fast",
        Medium = "medium",
        Slow = "slow",
        Slower = "slower",
        Veryslow = "veryslow",
    }
    Resolution {
        Keep = "Keep original",
        P2160 = "2160p (4K)",
        P1440 = "1440p",
        P1080 = "1080p",
        P720 = "720p",
        P480 = "480p",
    }
    Fps { Keep = "Keep original", F60 = "60", F30 = "30", F24 = "24", F15 = "15", F10 = "10" }
    AudioMode {
        Copy = "Copy (no re-encode)",
        Aac192 = "AAC 192k",
        Aac128 = "AAC 128k",
        Aac96 = "AAC 96k",
        Boost = "Boost quiet audio",
        Remove = "Remove audio",
    }

    GifDither { On = "On", Off = "None (flat colors)" }
    GifFormat {
        Gif = "GIF (classic)",
        Webp = "WebP (much smaller)",
        Mp4 = "MP4 loop (smallest)",
        Apng = "APNG (sharpest)",
        Frames = "Every frame (PNG files)",
    }
    /// What happens to a picture that has another shape than the loop.
    GifFit { Fill = "Cut off the edges", Bars = "Add empty edges", Stretch = "Stretch it" }
    GifPlays {
        Forever = "Forever",
        Once = "Once",
        Twice = "Twice",
        X3 = "3 times",
        X5 = "5 times",
    }
    Look {
        Off = "As it is",
        Teal = "Teal and orange",
        Film = "Faded film",
        Gray = "Grayscale",
        Sepia = "Sepia",
        Warm = "Warm",
        Cold = "Cold",
        Vintage = "Vintage",
        Cross = "Cross processed",
        Drama = "Dramatic",
        Negative = "Negative",
        Lines = "Outlines",
        Glitch = "Glitch",
        Pixels = "Pixels",
    }
    /// How a layer hides what is under it.
    Cover { Blur = "Blur", Pixels = "Pixels", Solid = "Color" }
    /// What makes a text readable on any picture.
    Edge { Outline = "Outline", Box = "Box", Off = "Nothing" }
    GifSpeed {
        X025 = "0.25x",
        X05 = "0.5x",
        X1 = "1x",
        X15 = "1.5x",
        X2 = "2x",
        X4 = "4x",
    }
    /// Seamless fades the end into the beginning, so nobody sees it start over.
    GifDirection {
        Forward = "Forward",
        Seamless = "Seamless loop",
        Reverse = "Reverse",
        Boomerang = "Boomerang",
    }
    GifColors { C256 = "256 colors", C128 = "128 colors", C64 = "64 colors" }
    /// The Max choices cap the height and never upscale. Custom takes typed
    /// pixels, which may upscale on purpose (a 128x128 emote).
    GifSize {
        Max480 = "Max 480p",
        Max360 = "Max 360p",
        Max240 = "Max 240p",
        Max720 = "Max 720p",
        Emote = "128×128 (emote)",
        Sticker = "320×320 (sticker)",
        Keep = "Keep original",
        Custom = "Custom…",
    }

    ImgFormat {
        Webp = "WebP (recommended)",
        Avif = "AVIF (smallest)",
        Jpeg = "JPEG (max compatibility)",
        Png = "PNG (lossless)",
    }
    ImgQuality { High = "High (near lossless)", Balanced = "Balanced", Small = "Small" }
    ImgMax {
        Off = "No size limit",
        Mb20 = "Under 20 MB (Discord)",
        Mb10 = "Under 10 MB",
        Mb1 = "Under 1 MB",
        Kb512 = "Under 512 KB (sticker)",
        Kb256 = "Under 256 KB (emote)",
    }
    ImgResize {
        Keep = "Keep original",
        X2 = "2x larger",
        X15 = "1.5x larger",
        X05 = "0.5x smaller",
        Max2160 = "Max 2160p",
        Max1080 = "Max 1080p",
        Max720 = "Max 720p",
        Custom = "Custom…",
    }

    AudFormat {
        Mp3 = "MP3 (plays everywhere)",
        M4a = "M4A (smaller, modern)",
        Opus = "Opus (smallest, modern)",
        Copy = "Copy original (no re-encode)",
        Flac = "FLAC (lossless)",
        Wav = "WAV (uncompressed)",
    }
    AudQuality { High = "High (256k)", Balanced = "Balanced (192k)", Small = "Small (128k)" }

    DlResolution {
        Best = "Best available",
        P2160 = "Max 2160p",
        P1080 = "Max 1080p",
        P720 = "Max 720p",
    }
    /// Borrowing a signed-in browser is the reliable fix when a site serves
    /// only low quality or asks for a login.
    DlCookies { Off = "No cookies", Firefox = "Firefox", Edge = "Edge", Chrome = "Chrome" }
}

impl Denoise {
    pub fn filter(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Light => Some("hqdn3d=2:1.5:3:3"),
            Self::Medium => Some("hqdn3d=4:3:6:4.5"),
        }
    }
}

impl AudioTrack {
    /// The stream index for a single numbered track.
    pub fn index(self) -> Option<u32> {
        match self {
            Self::T1 => Some(0),
            Self::T2 => Some(1),
            Self::T3 => Some(2),
            Self::T4 => Some(3),
            Self::T5 => Some(4),
            Self::T6 => Some(5),
            Self::Auto | Self::Mix => None,
        }
    }
}

impl Parts {
    pub fn count(self) -> Option<u32> {
        match self {
            Self::Auto => None,
            Self::P2 => Some(2),
            Self::P3 => Some(3),
            Self::P4 => Some(4),
            Self::P6 => Some(6),
            Self::P8 => Some(8),
        }
    }
}

impl Speed {
    pub fn factor(self) -> f64 {
        match self {
            Self::X1 => 1.0,
            Self::X025 => 0.25,
            Self::X05 => 0.5,
            Self::X15 => 1.5,
            Self::X2 => 2.0,
            Self::X4 => 4.0,
        }
    }
}

impl GifSpeed {
    pub fn factor(self) -> f64 {
        match self {
            Self::X025 => 0.25,
            Self::X05 => 0.5,
            Self::X1 => 1.0,
            Self::X15 => 1.5,
            Self::X2 => 2.0,
            Self::X4 => 4.0,
        }
    }
}

impl Rotate {
    pub fn filter(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Right => Some("transpose=1"),
            Self::Left => Some("transpose=2"),
            Self::Half => Some("hflip,vflip"),
            Self::FlipH => Some("hflip"),
            Self::FlipV => Some("vflip"),
        }
    }
}

impl TextSize {
    pub fn factor(self) -> f32 {
        match self {
            Self::Small => 0.9,
            Self::Normal => 1.0,
            Self::Large => 1.15,
            Self::Larger => 1.3,
        }
    }
}

impl Preset {
    /// SVT-AV1 takes numbers (0 is slowest and best) instead of names.
    pub fn svt(self) -> u8 {
        match self {
            Self::Ultrafast => 12,
            Self::Superfast => 11,
            Self::Veryfast => 10,
            Self::Faster => 9,
            Self::Fast => 8,
            Self::Medium => 6,
            Self::Slow => 5,
            Self::Slower => 4,
            Self::Veryslow => 3,
        }
    }
}

impl Resolution {
    pub fn height(self) -> Option<u32> {
        match self {
            Self::Keep => None,
            Self::P2160 => Some(2160),
            Self::P1440 => Some(1440),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
        }
    }
}

impl Fps {
    pub fn rate(self) -> Option<u32> {
        match self {
            Self::Keep => None,
            Self::F60 => Some(60),
            Self::F30 => Some(30),
            Self::F24 => Some(24),
            Self::F15 => Some(15),
            Self::F10 => Some(10),
        }
    }
}

impl GifColors {
    pub fn count(self) -> u32 {
        match self {
            Self::C256 => 256,
            Self::C128 => 128,
            Self::C64 => 64,
        }
    }
}

impl ImgResize {
    pub fn max_height(self) -> Option<u32> {
        match self {
            Self::Max2160 => Some(2160),
            Self::Max1080 => Some(1080),
            Self::Max720 => Some(720),
            Self::Keep | Self::X2 | Self::X15 | Self::X05 | Self::Custom => None,
        }
    }

    pub fn factor(self) -> Option<f64> {
        match self {
            Self::X2 => Some(2.0),
            Self::X15 => Some(1.5),
            Self::X05 => Some(0.5),
            _ => None,
        }
    }
}

impl GifSize {
    pub fn max_height(self) -> Option<u32> {
        match self {
            Self::Max480 => Some(480),
            Self::Max360 => Some(360),
            Self::Max240 => Some(240),
            Self::Max720 => Some(720),
            Self::Emote | Self::Sticker | Self::Keep | Self::Custom => None,
        }
    }
}

impl GifPlays {
    pub fn times(self) -> Option<u32> {
        match self {
            Self::Forever => None,
            Self::Once => Some(1),
            Self::Twice => Some(2),
            Self::X3 => Some(3),
            Self::X5 => Some(5),
        }
    }
}

impl ImgMax {
    pub fn kilobytes(self) -> Option<u64> {
        match self {
            Self::Off => None,
            Self::Mb20 => Some(20480),
            Self::Mb10 => Some(10240),
            Self::Mb1 => Some(1024),
            Self::Kb512 => Some(512),
            Self::Kb256 => Some(256),
        }
    }
}

impl AudQuality {
    pub fn kbps(self) -> u32 {
        match self {
            Self::High => 256,
            Self::Balanced => 192,
            Self::Small => 128,
        }
    }
}

impl AudFormat {
    /// Only these have a bitrate to choose; the rest are lossless or a copy.
    pub fn is_lossy(self) -> bool {
        matches!(self, Self::Mp3 | Self::M4a | Self::Opus)
    }
}

impl DlResolution {
    pub fn height(self) -> Option<u32> {
        match self {
            Self::Best => None,
            Self::P2160 => Some(2160),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
        }
    }
}

impl DlCookies {
    pub fn browser(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Firefox => Some("firefox"),
            Self::Edge => Some("edge"),
            Self::Chrome => Some("chrome"),
        }
    }
}
