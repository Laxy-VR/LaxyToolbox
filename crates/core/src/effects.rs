//! The effects of the audio editor. To add one, add it to `KINDS`.

use std::f64::consts::TAU;

#[derive(Clone, Copy, PartialEq)]
pub enum Unit {
    Db,
    Hz,
    Ms,
    Seconds,
    Percent,
    Ratio,
    Semitones,
    Count,
    Plain,
}

impl Unit {
    pub fn show(self, value: f64) -> String {
        match self {
            Self::Db => format!("{value:.0} dB"),
            Self::Hz if value >= 1000.0 => format!("{:.1}k", value / 1000.0),
            Self::Hz if value < 10.0 => format!("{value:.1} Hz"),
            Self::Hz => format!("{value:.0} Hz"),
            Self::Ms if value >= 1000.0 => format!("{:.1} s", value / 1000.0),
            Self::Ms if value < 10.0 => format!("{value:.1} ms"),
            Self::Ms => format!("{value:.0} ms"),
            Self::Seconds => format!("{value:.1} s"),
            Self::Percent => format!("{value:.0}%"),
            Self::Ratio => format!("{value:.1}:1"),
            Self::Semitones => format!("{value:+.1}"),
            Self::Count => format!("{value:.0}"),
            Self::Plain => format!("{value:.1}"),
        }
    }
}

pub struct Dial {
    pub name: &'static str,
    pub unit: Unit,
    pub low: f64,
    pub high: f64,
    pub usual: f64,
}

const fn dial(name: &'static str, unit: Unit, low: f64, high: f64, usual: f64) -> Dial {
    Dial { name, unit, low, high, usual }
}

#[derive(PartialEq)]
pub enum Face {
    Sliders,
    /// Points on a curve: three dials for each band.
    Curve,
    /// Upright sliders next to each other.
    Bars,
}

pub struct Kind {
    pub group: &'static str,
    pub name: &'static str,
    pub tip: &'static str,
    pub face: Face,
    pub dials: &'static [Dial],
    /// What ffmpeg makes of it, from the values of the dials. More than a plain
    /// chain takes labels: `@` becomes something that no other effect has.
    filter: fn(&[f64]) -> String,
}

const fn kind(
    group: &'static str,
    name: &'static str,
    tip: &'static str,
    filter: fn(&[f64]) -> String,
    dials: &'static [Dial],
) -> Kind {
    Kind { group, name, tip, face: Face::Sliders, dials, filter }
}

const MIX: Dial = dial("Mix", Unit::Percent, 0.0, 100.0, 25.0);
pub const FLOOR: f64 = 20.0;
pub const CEILING: f64 = 20_000.0;
/// How far up and down the curve goes, in dB.
pub const REACH: f64 = 18.0;

const fn at(usual: f64) -> Dial {
    dial("Frequency", Unit::Hz, FLOOR, CEILING, usual)
}
const BOOST: Dial = dial("Gain", Unit::Db, -REACH, REACH, 0.0);
/// The Q of a filter: higher is narrower.
const FOCUS: Dial = dial("Focus", Unit::Plain, 0.3, 10.0, 1.0);
const SHELF: Dial = dial("Focus", Unit::Plain, 0.3, 2.0, 0.7);

const fn bar(name: &'static str) -> Dial {
    dial(name, Unit::Db, -12.0, 12.0, 0.0)
}

pub const KINDS: &[Kind] = &[
    Kind {
        group: "eq",
        name: "Parametric EQ",
        tip: "Makes any part of the sound louder or softer. Drag the points.",
        face: Face::Curve,
        dials: &[
            at(100.0), BOOST, SHELF, at(300.0), BOOST, FOCUS, at(1000.0), BOOST, FOCUS,
            at(3500.0), BOOST, FOCUS, at(9000.0), BOOST, SHELF,
        ],
        filter: |v| {
            let bands = v.as_chunks::<3>().0.iter().enumerate().filter(|(_, band)| band[1] != 0.0);
            let name = |n| match n {
                0 => "lowshelf",
                4 => "highshelf",
                _ => "equalizer",
            };
            let bands = bands.map(|(n, band)| format!("{}=f={}:t=q:w={}:g={}", name(n), band[0], band[2], band[1]));
            bands.collect::<Vec<_>>().join(",")
        },
    },
    Kind {
        group: "eq",
        name: "Graphic EQ",
        tip: "Ten fixed bands, from low to high.",
        face: Face::Bars,
        dials: &[
            bar("31"), bar("62"), bar("125"), bar("250"), bar("500"), bar("1k"), bar("2k"), bar("4k"),
            bar("8k"), bar("16k"),
        ],
        filter: |v| {
            let bands = v.iter().enumerate().filter(|(_, gain)| **gain != 0.0);
            let bands = bands.map(|(n, gain)| format!("equalizer=f={}:t=o:w=1:g={gain}", 31.25 * f64::from(1 << n)));
            bands.collect::<Vec<_>>().join(",")
        },
    },
    kind("eq", "High pass", "Takes away everything below this, like rumble.", |v| steep("highpass", v[0]), &[
        dial("Cutoff", Unit::Hz, 20.0, 2000.0, 80.0),
    ]),
    kind("eq", "Low pass", "Takes away everything above this.", |v| steep("lowpass", v[0]), &[
        dial("Cutoff", Unit::Hz, 200.0, 20_000.0, 8000.0),
    ]),
    kind("eq", "Notch", "Takes out one narrow tone.", |v| format!("bandreject=f={}:t=q:w={}", v[0], v[1]), &[
        dial("Frequency", Unit::Hz, 20.0, 16_000.0, 1000.0),
        dial("Focus", Unit::Plain, 1.0, 50.0, 15.0),
    ]),
    kind("dynamics", "Compressor", "Brings loud and soft closer together.", |v| {
        let [threshold, gain] = [v[0], v[4]].map(loudness);
        format!("acompressor=threshold={threshold}:ratio={}:attack={}:release={}:makeup={gain}", v[1], v[2], v[3])
    }, &[
        dial("Threshold", Unit::Db, -60.0, 0.0, -20.0),
        dial("Ratio", Unit::Ratio, 1.0, 20.0, 4.0),
        dial("Attack", Unit::Ms, 0.1, 200.0, 10.0),
        dial("Release", Unit::Ms, 10.0, 2000.0, 150.0),
        dial("Gain", Unit::Db, 0.0, 24.0, 2.0),
    ]),
    kind("dynamics", "Multiband compressor", "A compressor each for the lows, the middle and the highs.", multiband, &[
        dial("Lows", Unit::Percent, 0.0, 100.0, 40.0),
        dial("Middle", Unit::Percent, 0.0, 100.0, 40.0),
        dial("Highs", Unit::Percent, 0.0, 100.0, 40.0),
        dial("Lows end at", Unit::Hz, 40.0, 800.0, 160.0),
        dial("Highs start", Unit::Hz, 1000.0, 12_000.0, 4000.0),
        dial("Gain", Unit::Db, 0.0, 24.0, 2.0),
    ]),
    kind("dynamics", "Gate", "Silence when it is softer than this, like between words.", |v| {
        format!("agate=threshold={}:ratio=20:range=0:attack={}:release={}", loudness(v[0]), v[1], v[2])
    }, &[
        dial("Threshold", Unit::Db, -80.0, 0.0, -45.0),
        dial("Attack", Unit::Ms, 0.1, 200.0, 5.0),
        dial("Release", Unit::Ms, 10.0, 2000.0, 120.0),
    ]),
    kind("dynamics", "Limiter", "Never louder than this, so nothing distorts.", |v| {
        let [limit, gain] = [v[0], v[1]].map(loudness);
        format!("alimiter=level_in={gain}:limit={limit}:release={}:level=0:latency=1", v[2])
    }, &[
        dial("Ceiling", Unit::Db, -12.0, 0.0, -1.0),
        dial("Gain", Unit::Db, 0.0, 24.0, 0.0),
        dial("Release", Unit::Ms, 1.0, 1000.0, 50.0),
    ]),
    kind("dynamics", "De-esser", "Softens a sharp S in a voice.", |v| {
        // Only what is above the frequency gets softer when it is loud.
        let (much, split) = (v[0] / 100.0, v[1]);
        let hold = squeeze(-20.0 - 24.0 * much, 1.0 + 7.0 * much, 1.0, 60.0);
        format!("acrossover=split={split}[@low][@high];[@high]{hold}[@soft];[@low][@soft]amix=inputs=2:normalize=0")
    }, &[
        dial("Amount", Unit::Percent, 0.0, 100.0, 50.0),
        dial("Frequency", Unit::Hz, 2000.0, 12_000.0, 6500.0),
    ]),
    kind("repair", "Denoise", "Less of a steady noise, like a fan or hiss.", |v| {
        // It looks 25 ms ahead, and then is as much too late.
        format!("afftdn=nr={}:nf={},atrim=start_sample=1200,asetpts=PTS-STARTPTS", v[0].max(0.01), v[1])
    }, &[
        dial("Amount", Unit::Db, 0.0, 40.0, 14.0),
        dial("Noise floor", Unit::Db, -80.0, -20.0, -40.0),
    ]),
    kind("repair", "De-hum", "Takes out the hum of the power: 50 Hz in Europe, 60 Hz in America.", |v| {
        let tones = (1..=v[1].round() as u32 + 1).map(|n| format!("bandreject=f={}:t=h:w=4", v[0] * f64::from(n)));
        tones.collect::<Vec<_>>().join(",")
    }, &[
        dial("Hum", Unit::Hz, 45.0, 65.0, 50.0),
        dial("Overtones", Unit::Count, 0.0, 10.0, 4.0),
    ]),
    kind("repair", "Declick", "Removes clicks and crackle.", |v| {
        // From 20 down to 2. Below that it takes forever.
        format!("adeclick=threshold={}", 20.0 * 0.1f64.powf(v[0] / 100.0))
    }, &[dial("Strength", Unit::Percent, 0.0, 100.0, 50.0)]),
    kind("repair", "Declip", "Rounds off a recording that was too loud.", |v| format!("adeclip=threshold={}", 100f64.powf(1.0 - v[0] / 100.0)), &[
        dial("Strength", Unit::Percent, 0.0, 100.0, 50.0),
    ]),
    kind("space", "Delay", "An echo.", delay, &[
        dial("Time", Unit::Ms, 10.0, 2000.0, 350.0),
        dial("Feedback", Unit::Percent, 0.0, 95.0, 35.0),
        MIX,
    ]),
    kind("space", "Reverb", "Puts the sound in a room.", reverb, &[
        dial("Room size", Unit::Percent, 0.0, 100.0, 45.0),
        dial("Length", Unit::Seconds, 0.2, 10.0, 1.8),
        dial("Damping", Unit::Percent, 0.0, 100.0, 40.0),
        MIX,
    ]),
    kind("modulation", "Chorus", "As if several play at once.", |v| {
        let ((dry, wet), depth, speed) = (blend(v[2]), 0.5 + v[0] * 0.06, v[1]);
        let voices = format!("{}|{}:{speed}|{}:{depth}|{depth}", wet * 0.8, wet * 0.6, speed * 1.3);
        format!("chorus={dry}:1:25|38:{voices}")
    }, &[
        dial("Depth", Unit::Percent, 0.0, 100.0, 40.0),
        dial("Speed", Unit::Hz, 0.1, 5.0, 0.5),
        MIX,
    ]),
    kind("modulation", "Flanger", "A sweep like a jet passing by.", |v| format!("flanger=delay=1:depth={}:speed={}:regen={}", v[0], v[1], v[2]), &[
        dial("Depth", Unit::Ms, 0.1, 10.0, 3.0),
        dial("Speed", Unit::Hz, 0.1, 5.0, 0.5),
        dial("Feedback", Unit::Percent, 0.0, 95.0, 20.0),
    ]),
    kind("modulation", "Phaser", "A softer, swirling sweep.", |v| format!("aphaser=in_gain=0.7:out_gain=1:decay={}:speed={}", v[0] * 0.009, v[1]), &[
        dial("Depth", Unit::Percent, 0.0, 100.0, 40.0),
        dial("Speed", Unit::Hz, 0.1, 2.0, 0.5),
    ]),
    kind("modulation", "Tremolo", "The volume goes up and down.", |v| format!("tremolo=f={}:d={}", v[0], v[1] / 100.0), &[
        dial("Speed", Unit::Hz, 0.1, 20.0, 5.0),
        dial("Depth", Unit::Percent, 0.0, 100.0, 60.0),
    ]),
    kind("other", "Pitch", "Higher or lower, at the same speed.", |v| match v[0] {
        0.0 => String::new(),
        steps => format!("rubberband=pitch={}:pitchq=quality", 2f64.powf(steps / 12.0)),
    }, &[
        dial("Semitones", Unit::Semitones, -12.0, 12.0, 0.0),
    ]),
    kind("other", "Stereo width", "0% is mono, 200% is extra wide.", |v| format!("extrastereo=m={}:c=0", v[0] / 100.0), &[
        dial("Width", Unit::Percent, 0.0, 200.0, 130.0),
    ]),
    kind("other", "Distortion", "Rough and loud.", |v| {
        let rough = format!("volume={}dB,asoftclip=oversample=4,volume={}dB", v[0], -v[0] / 2.0);
        beside(&rough, 1.0 - v[1] / 100.0, v[1] / 100.0)
    }, &[
        dial("Drive", Unit::Db, 0.0, 40.0, 12.0),
        dial("Mix", Unit::Percent, 0.0, 100.0, 100.0),
    ]),
    kind("other", "Bitcrusher", "The sound of an old game console.", |v| {
        // Such a sound chip was also slower: 8 bits go with 13 kHz.
        let bits = v[0].round();
        format!("acrusher=bits={bits}:mix={}:mode=lin:samples={}", v[1] / 100.0, 1.0 + (16.0 - bits) / 3.0)
    }, &[
        dial("Bits", Unit::Count, 1.0, 16.0, 8.0),
        dial("Mix", Unit::Percent, 0.0, 100.0, 100.0),
    ]),
];

/// What to multiply with for this many dB.
pub fn loudness(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Dry and wet for a "Mix". Halfway both are at full strength, so what was there
/// doesn't get softer right away.
fn blend(percent: f64) -> (f64, f64) {
    ((2.0 - percent / 50.0).min(1.0), (percent / 50.0).min(1.0))
}

/// Something with a filter over it, next to itself without.
fn beside(filter: &str, dry: f64, wet: f64) -> String {
    format!("asplit[@dry][@in];[@in]{filter}[@wet];[@dry][@wet]amix=inputs=2:normalize=0:weights={dry} {wet}")
}

/// 24 dB for every octave.
fn steep(filter: &str, hz: f64) -> String {
    format!("{filter}=f={hz}:t=q:w=0.541,{filter}=f={hz}:t=q:w=1.307")
}

fn squeeze(threshold: f64, ratio: f64, attack: f64, release: f64) -> String {
    format!("acompressor=threshold={}:ratio={ratio}:attack={attack}:release={release}", loudness(threshold))
}

fn multiband(v: &[f64]) -> String {
    let mut graph = format!("acrossover=split={} {}[@a][@b][@c]", v[3], v[4]);
    for ((band, much), (attack, release)) in "abc".chars().zip(v).zip([(30.0, 250.0), (12.0, 150.0), (4.0, 80.0)]) {
        let hold = squeeze(-12.0 - much * 0.2, 1.0 + much * 0.05, attack, release);
        graph += &format!(";[@{band}]{hold}[@{band}2]");
    }
    graph + &format!(";[@a2][@b2][@c2]amix=inputs=3:normalize=0,volume={}dB", v[5])
}

/// How often an echo comes back before nobody hears it.
fn echoes(time: f64, feedback: f64) -> usize {
    let count = if feedback > 0.0 { (0.01f64.ln() / (feedback / 100.0).ln()).ceil() } else { 1.0 };
    // Not on and on: 10 seconds is plenty.
    count.min(10_000.0 / time).clamp(1.0, 60.0) as usize
}

fn delay(v: &[f64]) -> String {
    let (time, feedback, (dry, wet)) = (v[0], v[1] / 100.0, blend(v[2]));
    if wet == 0.0 {
        return String::new();
    }
    let echoes = 1..=echoes(time, v[1]) as i32;
    let times: Vec<_> = echoes.clone().map(|n| (time * f64::from(n)).to_string()).collect();
    let levels: Vec<_> = echoes.map(|n| (wet * feedback.powi(n - 1)).to_string()).collect();
    format!("aecho={dry}:1:{}:{}", times.join("|"), levels.join("|"))
}

/// The echo of a room is noise that dies out. That is made here, and the sound
/// goes through it as it would through a recording of a real room.
fn reverb(v: &[f64]) -> String {
    let (size, length, (dry, wet)) = (v[0] / 100.0, v[1], blend(v[3]));
    // Soft walls take the highs away.
    let top = 16_000.0 * (1200.0 / 16_000.0f64).powf(v[2] / 100.0);
    // In a large room it takes a moment to begin, and to build up.
    let (wait, rise) = (1.0 + 30.0 * size, 0.001 + 0.06 * size);
    let side = |n| format!("(random({n})*2-1)*exp(-6.9*t/{length})*(1-exp(-t/{rise}))");
    let room = format!("aevalsrc='{}|{}':s=48000:d={length},lowpass=f={top},adelay={wait}:all=1", side(0), side(1));
    // All of its strength is in fewer tones then, which makes those louder.
    let wet = wet * (top / 24_000.0).sqrt();
    format!(
        "asplit[@dry][@in];{room}[@room];[@in][@room]afir=irnorm=2:irlink=1[@wet];\
         [@dry][@wet]amix=inputs=2:normalize=0:weights={dry} {wet}"
    )
}

/// An effect by name, and which of its dials are not the usual.
pub type Preset = (&'static str, &'static [(usize, f64)]);

pub const PRESETS: &[(&str, &[Preset])] = &[
    ("Clearer voice", &[
        ("High pass", &[]),
        ("Parametric EQ", &[(4, -3.0), (10, 3.5), (13, 2.0)]),
        ("De-esser", &[]),
        ("Compressor", &[]),
    ]),
    ("Phone call", &[("High pass", &[(0, 400.0)]), ("Low pass", &[(0, 3200.0)]), ("Distortion", &[(0, 6.0)])]),
    ("Bass boost", &[("Parametric EQ", &[(1, 10.0)]), ("Limiter", &[])]),
    ("Behind a wall", &[("Low pass", &[(0, 450.0)])]),
    ("Big hall", &[("Reverb", &[(0, 90.0), (1, 5.0), (3, 45.0)])]),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub id: u32,
    /// Its place in `KINDS`.
    pub kind: usize,
    pub on: bool,
    pub values: Vec<f64>,
}

impl Effect {
    /// Panics for a name that isn't in the table, which a test looks after.
    pub fn new(id: u32, name: &str, changes: &[(usize, f64)]) -> Self {
        let kind = KINDS.iter().position(|kind| kind.name == name).expect("an effect from the table");
        let mut values: Vec<_> = KINDS[kind].dials.iter().map(|dial| dial.usual).collect();
        for &(dial, value) in changes {
            values[dial] = value;
        }
        Self { id, kind, on: true, values }
    }

    /// The part of the graph that takes `from` to `to`. `tag` is its own.
    pub fn filter(&self, from: &str, to: &str, tag: &str) -> String {
        let filter = (KINDS[self.kind].filter)(&self.values).replace('@', tag);
        format!("[{from}]{}[{to}]", if filter.is_empty() { "anull" } else { &filter })
    }

    /// How long it still sounds when what goes in is over, in seconds.
    pub fn tail(&self) -> f64 {
        match KINDS[self.kind].name {
            "Delay" => self.values[0] / 1000.0 * echoes(self.values[0], self.values[1]) as f64,
            "Reverb" => self.values[1],
            _ => 0.0,
        }
    }
}

/// How many dB a band of the parametric EQ adds at `hz`: the filters from the
/// audio EQ cookbook, which ffmpeg uses as well. The outer two are shelves.
pub fn band_gain(band: usize, values: &[f64], hz: f64) -> f64 {
    const RATE: f64 = 48_000.0;
    let [middle, gain, focus] = [0, 1, 2].map(|n| values[band * 3 + n]);
    let a = 10f64.powf(gain / 40.0);
    let (sin, cos) = (TAU * middle / RATE).sin_cos();
    let alpha = sin / (2.0 * focus);
    let (b, c) = if (1..=3).contains(&band) {
        ([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a])
    } else {
        // The high shelf is the low one mirrored.
        let side = if band == 0 { 1.0 } else { -1.0 };
        let (cos, slope) = (side * cos, 2.0 * a.sqrt() * alpha);
        let (up, down) = (a + 1.0, a - 1.0);
        (
            [a * (up - down * cos + slope), side * 2.0 * a * (down - up * cos), a * (up - down * cos - slope)],
            [up + down * cos + slope, side * -2.0 * (down + up * cos), up + down * cos - slope],
        )
    };
    let w = TAU * hz / RATE;
    let power = |[k0, k1, k2]: [f64; 3]| {
        let (re, im) = (k0 + k1 * w.cos() + k2 * (2.0 * w).cos(), k1 * w.sin() + k2 * (2.0 * w).sin());
        re * re + im * im
    };
    10.0 * (power(b) / power(c)).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_goes_through_its_points() {
        // 6 dB at 1000 Hz and 4 less from 9000 up, nothing far away from both.
        let effect = Effect::new(1, "Parametric EQ", &[(7, 6.0), (13, -4.0)]);
        let sum = |hz: f64| (0..5).map(|band| band_gain(band, &effect.values, hz)).sum::<f64>();
        assert!((band_gain(2, &effect.values, 1000.0) - 6.0).abs() < 0.01);
        assert!((band_gain(4, &effect.values, 9000.0) + 2.0).abs() < 0.01, "a shelf is halfway there");
        assert!((sum(20_000.0) + 4.0).abs() < 0.6, "{}", sum(20_000.0));
        assert!(sum(25.0).abs() < 0.1, "{}", sum(25.0));
    }

    #[test]
    fn presets_only_use_what_exists() {
        for (name, recipe) in PRESETS {
            for (effect, changes) in *recipe {
                let made = Effect::new(1, effect, changes);
                for (dial, value) in KINDS[made.kind].dials.iter().zip(&made.values) {
                    assert!((dial.low..=dial.high).contains(value), "{name}: {effect} {}", dial.name);
                }
            }
        }
    }
}
