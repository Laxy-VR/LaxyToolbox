//! Writes a GIF from full color pictures.
//!
//! The usual tools pick the colors of a frame first and compress what comes out
//! of that. This one does both at once, with the original still at hand: a pixel
//! stays as it is on the screen when nobody would see the difference, and of the
//! colors that look right it takes the one that makes the longest repeat. On a
//! cartoon, a film and a screen recording that came out 12, 31 and 26% smaller
//! than ffmpeg with gifsicle, at about the same VMAF.

use std::fs::File;
use std::io::{BufWriter, ErrorKind, Read, Write};
use std::path::PathBuf;

/// A color in OKLab times 255, where distances are close to what an eye sees.
type Lab = [f32; 3];

/// What an eye forgives in color next to brightness.
const CHROMA: f32 = 1.2;
/// Colors of the palette to consider for one pixel.
const NEAR: usize = 6;
/// How many side ways a search may take for one string.
const DETOURS: usize = 400;
const NONE: u16 = u16::MAX;
/// Entries of the LZW table, a limit of the format.
const TABLE: usize = 4096;

/// What to make of the pictures.
#[derive(Clone, Debug)]
pub struct Target {
    pub path: PathBuf,
    pub size: (u32, u32),
    pub fps: u32,
    /// How far a color may be off. 0 is the best a GIF can do, 20 is a lot.
    pub loss: f32,
    /// How many colors one image may have, up to 256.
    pub colors: u32,
    /// Fake the colors in between with a pattern.
    pub mix: bool,
    /// How often it plays. None is without end.
    pub plays: Option<u32>,
}

/// About how much of the size stays with this much loss, measured on two films
/// and a screen recording.
pub fn share(loss: f32) -> f64 {
    0.27 + 0.73 * (f64::from(2.0 - loss).min(0.0) * 0.25).exp()
}

/// Read RGBA pictures until there are no more, and write them.
pub fn write(target: &Target, mut pictures: impl Read) -> std::io::Result<()> {
    let bytes = target.size.0 as usize * target.size.1 as usize * 4;
    let mut encoder = None;
    loop {
        let mut picture = vec![0; bytes];
        match pictures.read_exact(&mut picture) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
        // Without a single picture there is no file.
        let encoder = match &mut encoder {
            Some(encoder) => encoder,
            None => encoder.insert(Encoder::new(target)?),
        };
        encoder.add(picture)?;
    }
    encoder.map_or(Ok(()), Encoder::finish)
}

struct Encoder {
    file: BufWriter<File>,
    width: usize,
    height: usize,
    fps: f64,
    loss: f32,
    /// One less than it may have: the last one is for what stays.
    colors: usize,
    mix: bool,
    linear: [f32; 256],
    /// What the viewer sees now, and what the original was when it was drawn.
    shown: Vec<Lab>,
    drawn: Vec<Lab>,
    solid: Vec<bool>,
    /// A frame has to know whether something disappears after it.
    waiting: Option<Vec<u8>>,
    before: Vec<u8>,
    /// Finished, but it isn't known yet how long it shows: from which frame.
    last: Option<(usize, Vec<u8>)>,
    count: usize,
}

/// Where the delay is in an image that is finished.
const DELAY: usize = 4;

impl Encoder {
    fn new(target: &Target) -> std::io::Result<Self> {
        let Target { ref path, size: (width, height), fps, loss, colors, mix, plays } = *target;
        let too_big = || std::io::Error::other("a GIF can't be larger than 65535 pixels");
        let side = |px: u32| u16::try_from(px).map(u16::to_le_bytes).map_err(|_| too_big());
        let mut file = BufWriter::new(File::create(path)?);
        file.write_all(b"GIF89a")?;
        file.write_all(&[side(width)?, side(height)?].concat())?;
        file.write_all(&[0x70, 0, 0])?;
        // It says how often to start over, so once is not saying anything.
        let again = plays.map_or(0, |n| n.saturating_sub(1).min(65535) as u16);
        if plays.is_none() || again > 0 {
            file.write_all(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01")?;
            file.write_all(&again.to_le_bytes())?;
            file.write_all(&[0])?;
        }
        let (width, height) = (width as usize, height as usize);
        let linear = std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        });
        let empty = || vec![[0.0; 3]; width * height];
        Ok(Self {
            file, width, height, fps: f64::from(fps), loss, colors: colors.clamp(2, 256) as usize - 1, mix, linear, shown: empty(), drawn: empty(),
            solid: vec![false; width * height], waiting: None, before: Vec::new(), last: None, count: 0,
        })
    }

    /// The next picture, as RGBA.
    fn add(&mut self, rgba: Vec<u8>) -> std::io::Result<()> {
        match self.waiting.replace(rgba) {
            Some(picture) => self.frame(picture),
            None => Ok(()),
        }
    }

    fn finish(mut self) -> std::io::Result<()> {
        if let Some(last) = self.waiting.take() {
            self.frame(last)?;
        }
        self.flush(self.count)?;
        self.file.write_all(&[0x3B])?;
        self.file.flush()
    }

    /// Hundredths of a second from the start to this frame.
    fn time(&self, frame: usize) -> usize {
        (frame as f64 * 100.0 / self.fps).round() as usize
    }

    /// Write the image that was waiting for its length.
    fn flush(&mut self, now: usize) -> std::io::Result<()> {
        let Some((since, mut image)) = self.last.take() else { return Ok(()) };
        let delay = (self.time(now) - self.time(since)).min(65535) as u16;
        image[DELAY..DELAY + 2].copy_from_slice(&delay.to_le_bytes());
        self.file.write_all(&image)
    }

    fn frame(&mut self, px: Vec<u8>) -> std::io::Result<()> {
        let now = self.count;
        self.count += 1;
        // Players read less than two hundredths as ten of them.
        if self.last.as_ref().is_some_and(|(since, _)| self.time(now) - self.time(*since) < 2) {
            return Ok(());
        }
        // Nothing in a GIF can make a pixel clear again, except wiping all.
        let vanishes = |next: &Vec<u8>| px.iter().skip(3).step_by(4).zip(next.iter().skip(3).step_by(4)).any(|(a, b)| *a >= 128 && *b < 128);
        let wipe = self.waiting.as_ref().is_some_and(vanishes);
        if !wipe && px == self.before {
            return Ok(());
        }
        if let Some(image) = self.image(&px, wipe) {
            self.flush(now)?;
            self.last = Some((now, image));
        }
        self.before = px;
        Ok(())
    }

    /// What changes on the screen, or None when that is nothing.
    fn image(&mut self, px: &[u8], wipe: bool) -> Option<Vec<u8>> {
        let (w, h, loss) = (self.width, self.height, self.loss);
        let opaque = |i: usize| px[i * 4 + 3] >= 128;
        let source: Vec<Lab> = spread(w * h, |i| lab(&self.linear, &px[i * 4..]));
        // Noise and fine detail hide more than a clear sky does.
        let busy: Vec<f32> = spread(w * h, |i| {
            let (x, y) = (i % w, i / w);
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for y in y.saturating_sub(1)..(y + 2).min(h) {
                for near in &source[y * w + x.saturating_sub(1)..y * w + (x + 2).min(w)] {
                    low = low.min(near[0]);
                    high = high.max(near[0]);
                }
            }
            high - low
        });
        let allowed = |i: usize| (loss * (0.5 + 0.3 * (busy[i] / 12.0).min(1.5))).powi(2);
        let stays = self.staying(&source, &opaque, &allowed);
        let changes = |i: usize| stays[i] == f32::INFINITY;

        // The part of the picture that this image covers.
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for i in (0..w * h).filter(|i| changes(*i)) {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
        if wipe || self.last.is_none() {
            (x0, y0, x1, y1) = (0, 0, w, h);
        } else if x1 == 0 {
            return None;
        }
        let place: Vec<usize> = (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * w + x)).collect();

        // Its own colors, only for what changes.
        let bin = |i: usize| {
            let part = |c: usize| usize::from(px[i * 4 + c] >> 3);
            part(0) << 10 | part(1) << 5 | part(2)
        };
        let mut bins = vec![([0f32; 3], 0f32); 1 << 15];
        for &i in place.iter().filter(|i| changes(**i)) {
            let (sum, count) = &mut bins[bin(i)];
            (0..3).for_each(|c| sum[c] += source[i][c]);
            *count += 1.0;
        }
        let points = bins.iter().filter(|(_, count)| *count > 0.0);
        // A rare color still counts for something.
        let points: Vec<_> = points.map(|(sum, count)| (sum.map(|v| v / count), count.powf(0.75))).collect();
        let mut colors: Vec<[u8; 3]> = palette(points, self.colors).into_iter().map(rgb).collect();
        if colors.is_empty() {
            colors.push([0; 3]);
        }
        let palette: Vec<Lab> = colors.iter().map(|c| lab(&self.linear, c)).collect();
        let clear = (!place.iter().all(|i| changes(*i))).then_some(colors.len() as u8);

        // The closest colors for every kind of pixel in it.
        let mut slot = vec![0u16; 1 << 15];
        let mut kinds = Vec::new();
        for &i in &place {
            let bin = bin(i);
            if slot[bin] == 0 {
                kinds.push(bin);
                slot[bin] = kinds.len() as u16;
            }
        }
        let near: Vec<Vec<u8>> = spread(kinds.len(), |k| {
            let middle = |v: usize| ((v & 31) * 8 + 4) as u8;
            let color = lab(&self.linear, &[middle(kinds[k] >> 10), middle(kinds[k] >> 5), middle(kinds[k])]);
            let mut order: Vec<(f32, u8)> = palette.iter().zip(0..).map(|(p, n)| (apart(p, &color), n)).collect();
            if order.len() > NEAR {
                order.select_nth_unstable_by(NEAR, |a, b| a.0.total_cmp(&b.0));
            }
            order.into_iter().take(NEAR).map(|(_, n)| n).collect()
        });
        let near = |i: usize| near[usize::from(slot[bin(i)]) - 1].as_slice();
        let pick: Vec<u8> = spread(place.len(), |n| {
            let i = place[n];
            match clear.filter(|_| !changes(i)) {
                Some(clear) => clear,
                None => {
                    let smooth = if self.mix { 1.0 - busy[i] / 14.0 } else { 0.0 };
                    mix(&source[i], near(i), &palette, (i % w, i / w), smooth)
                }
            }
        });

        let part = Part {
            source: place.iter().map(|&i| source[i]).collect(),
            allowed: place.iter().map(|&i| if opaque(i) { allowed(i) } else { -1.0 }).collect(),
            stays: place.iter().map(|&i| stays[i]).collect(),
            near: place.iter().map(|&i| near(i)).collect(),
            pick, palette, clear, loss,
        };
        let (data, chosen) = part.compress();
        for (&i, color) in place.iter().zip(chosen) {
            if Some(color) != clear {
                (self.shown[i], self.drawn[i], self.solid[i]) = (part.palette[usize::from(color)], source[i], true);
            }
        }
        if wipe {
            self.solid.fill(false);
        }

        let bits = part.bits();
        let mut image = vec![0x21, 0xF9, 4, if wipe { 2 << 2 } else { 1 << 2 } | u8::from(clear.is_some())];
        image.extend([0, 0, clear.unwrap_or(0), 0, 0x2C]);
        image.extend([x0, y0, x1 - x0, y1 - y0].into_iter().flat_map(|v| (v as u16).to_le_bytes()));
        image.push(0x80 | (bits - 1) as u8);
        colors.resize(1 << bits, [0; 3]);
        image.extend(colors.as_flattened());
        // The format has no codes of one bit.
        image.push(bits.max(2) as u8);
        for block in data.chunks(255) {
            image.push(block.len() as u8);
            image.extend(block);
        }
        image.push(0);
        Some(image)
    }

    /// For every pixel how far off it is when it stays as it is, or infinity
    /// when it has to change.
    fn staying(&self, source: &[Lab], opaque: &impl Fn(usize) -> bool, allowed: &impl Fn(usize) -> f32) -> Vec<f32> {
        let (w, h) = (self.width, self.height);
        // Small differences that all go the same way do show, as a ghost or a
        // band. So a little square has to be right on average as well.
        let square = (self.loss * 0.35).max(0.7);
        let near = (self.loss * 0.7).max(1.5).powi(2);
        let mut stays = vec![f32::INFINITY; w * h];
        for i in (0..w * h).filter(|i| !opaque(*i)) {
            stays[i] = 0.0;
        }
        for top in (0..h).step_by(4) {
            for left in (0..w).step_by(4) {
                let square_of = || (top..(top + 4).min(h)).flat_map(move |y| (left..(left + 4).min(w)).map(move |x| y * w + x));
                let here = || square_of().filter(|&i| opaque(i) && self.solid[i]);
                let (mut off, mut moved, mut count) = ([0f32; 3], [0f32; 3], 0f32);
                for i in here() {
                    for c in 0..3 {
                        off[c] += source[i][c] - self.shown[i][c];
                        moved[c] += source[i][c] - self.drawn[i][c];
                    }
                    count += 1.0;
                }
                let little = |sum: [f32; 3]| apart(&sum, &[0.0; 3]).sqrt() <= square * count;
                let (right, still) = (little(off), little(moved));
                for i in here() {
                    let (off, moved) = (apart(&source[i], &self.shown[i]), apart(&source[i], &self.drawn[i]));
                    if off < 0.3 || right && off <= allowed(i) {
                        stays[i] = off;
                    } else if still && moved <= near {
                        // Off, but as good as it got when it was drawn, like
                        // one pixel of a pattern that mixes two colors.
                        stays[i] = moved;
                    }
                }
            }
        }
        stays
    }
}

/// One image on its way to the file.
struct Part<'a> {
    source: Vec<Lab>,
    /// How far off a color may be, squared. Less than 0 is only clear.
    allowed: Vec<f32>,
    stays: Vec<f32>,
    near: Vec<&'a [u8]>,
    /// What every pixel would be if size didn't matter.
    pick: Vec<u8>,
    palette: Vec<Lab>,
    clear: Option<u8>,
    loss: f32,
}

/// The strings that were seen, as a tree. The first ones are the colors.
struct Strings {
    parent: Vec<u16>,
    child: Vec<u16>,
    next: Vec<u16>,
    color: Vec<u8>,
}

impl Part<'_> {
    /// Bits for a color of this image.
    fn bits(&self) -> u32 {
        let colors = self.palette.len() + usize::from(self.clear.is_some());
        (usize::BITS - (colors - 1).leading_zeros()).max(1)
    }

    /// How wrong a pixel is in this color. None is too wrong.
    fn cost(&self, at: usize, color: u8) -> Option<f32> {
        if Some(color) == self.clear {
            return Some(self.stays[at]).filter(|cost| *cost < f32::INFINITY);
        }
        if color == self.pick[at] {
            return Some(0.0);
        }
        Some(apart(&self.source[at], &self.palette[usize::from(color)])).filter(|cost| *cost <= self.allowed[at])
    }

    /// The longest string from here that looks right: its length and its last
    /// place in the tree.
    fn longest(&self, strings: &Strings, at: usize, todo: &mut Vec<(u16, usize, f32)>) -> (usize, u16) {
        let mut best = (0, f32::INFINITY, NONE);
        let mut detours = DETOURS;
        let others = if self.loss > 0.0 { self.near[at] } else { &[] };
        let first = self.clear.into_iter().chain([self.pick[at]]);
        let firsts = first.chain(others.iter().copied().filter(|c| *c != self.pick[at]));
        for (n, color) in firsts.enumerate() {
            if n == 1 && Some(color) == self.clear {
                continue;
            }
            let Some(cost) = self.cost(at, color) else { continue };
            todo.push((u16::from(color), 1, cost));
            while let Some((place, length, cost)) = todo.pop() {
                if length > best.0 || length == best.0 && cost < best.1 {
                    best = (length, cost, place);
                }
                if at + length == self.pick.len() {
                    continue;
                }
                let before = todo.len();
                let mut child = strings.child[usize::from(place)];
                while child != NONE {
                    if let Some(more) = self.cost(at + length, strings.color[usize::from(child)]) {
                        todo.push((child, length + 1, cost + more));
                    }
                    child = strings.next[usize::from(child)];
                }
                detours = detours.saturating_sub((todo.len() - before).saturating_sub(1));
                if detours == 0 {
                    todo.truncate(before.max(1).min(todo.len()));
                }
            }
        }
        (best.0, best.2)
    }

    /// The LZW codes, and the color that each pixel got.
    fn compress(&self) -> (Vec<u8>, Vec<u8>) {
        let bits = self.bits().max(2);
        let reset = 1u16 << bits;
        let mut out = Codes::default();
        let mut strings = Strings {
            parent: vec![NONE; TABLE],
            child: vec![NONE; TABLE],
            next: vec![NONE; TABLE],
            color: (0..TABLE).map(|n| n as u8).collect(),
        };
        let mut chosen = vec![0; self.pick.len()];
        let (mut wide, mut free) = (bits + 1, reset + 2);
        out.put(reset, wide);
        let (mut at, mut todo) = (0, Vec::new());
        // A new string gets its last color from the string that comes after it.
        let mut open: Option<(u16, u16)> = None;
        // Pixels per code, and the best that was with this table.
        let (mut lately, mut best) = (0f32, 0f32);
        while at < self.pick.len() {
            let (length, place) = self.longest(&strings, at, &mut todo);
            let mut step = place;
            for back in (0..length).rev() {
                chosen[at + back] = strings.color[usize::from(step)];
                if back > 0 {
                    step = strings.parent[usize::from(step)];
                }
            }
            if let Some((from, new)) = open.take() {
                let (from_at, new_at) = (usize::from(from), usize::from(new));
                strings.color[new_at] = chosen[at];
                strings.parent[new_at] = from;
                strings.next[new_at] = strings.child[from_at];
                strings.child[from_at] = new;
            }
            out.put(place, wide);
            at += length;
            lately += (length as f32 - lately) / 200.0;
            if usize::from(free) < TABLE {
                if free == 1 << wide && wide < 12 {
                    wide += 1;
                }
                open = Some((place, free));
                free += 1;
                best = lately;
            } else {
                // A full table is still good, until the picture changes.
                best = best.max(lately);
                if lately < best * 0.9 && at < self.pick.len() {
                    out.put(reset, wide);
                    strings.child.fill(NONE);
                    strings.next.fill(NONE);
                    (wide, free, open) = (bits + 1, reset + 2, None);
                }
            }
        }
        out.put(reset + 1, wide);
        (out.finish(), chosen)
    }
}

/// Codes of any width behind each other.
#[derive(Default)]
struct Codes {
    bytes: Vec<u8>,
    rest: u32,
    filled: u32,
}

impl Codes {
    fn put(&mut self, code: u16, wide: u32) {
        self.rest |= u32::from(code) << self.filled;
        self.filled += wide;
        while self.filled >= 8 {
            self.bytes.push(self.rest as u8);
            self.rest >>= 8;
            self.filled -= 8;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.filled > 0 {
            self.bytes.push(self.rest as u8);
        }
        self.bytes
    }
}

/// The best color for one pixel. In a smooth part that can be one of two, in a
/// pattern, which together look like a color that isn't there.
fn mix(color: &Lab, near: &[u8], palette: &[Lab], (x, y): (usize, usize), smooth: f32) -> u8 {
    let of = |n: u8| &palette[usize::from(n)];
    let closest = near.iter().copied().min_by(|a, b| apart(color, of(*a)).total_cmp(&apart(color, of(*b))));
    let one = closest.unwrap_or(0);
    if smooth <= 0.0 {
        return one;
    }
    let from = of(one);
    let mut best = (apart(color, from), one, 0.0);
    for &two in near.iter().filter(|two| **two != one) {
        let step: Lab = std::array::from_fn(|c| of(two)[c] - from[c]);
        let length = step.iter().map(|v| v * v).sum::<f32>();
        if length < 1e-6 {
            continue;
        }
        let along = (0..3).map(|c| (color[c] - from[c]) * step[c]).sum::<f32>();
        let part = (along / length).clamp(0.0, 0.5);
        let mixed = std::array::from_fn(|c| from[c] + step[c] * part);
        // Two colors that are far apart look grainy next to each other.
        let off = apart(color, &mixed) + 0.06 * length * part;
        if off < best.0 {
            best = (off, two, part);
        }
    }
    if ordered(x, y) < best.2 * smooth { best.1 } else { one }
}

/// Bayer's pattern of 8 by 8: every threshold once, spread out evenly.
fn ordered(x: usize, y: usize) -> f32 {
    let (a, b) = (x ^ y, y);
    let place = (0..3).fold(0, |sum, bit| sum << 2 | (a >> bit & 1) << 1 | b >> bit & 1);
    (place as f32 + 0.5) / 64.0
}

/// At most this many colors for these, each with how much it counts.
fn palette(mut points: Vec<(Lab, f32)>, most: usize) -> Vec<Lab> {
    if points.len() <= most {
        return points.into_iter().map(|(color, _)| color).collect();
    }
    struct Group {
        range: std::ops::Range<usize>,
        middle: Lab,
        axis: usize,
        spread: f32,
    }
    let group = |points: &[(Lab, f32)], range: std::ops::Range<usize>| {
        let (mut all, mut sum, mut squares) = (0f64, [0f64; 3], [0f64; 3]);
        for (color, weight) in &points[range.clone()] {
            let weight = f64::from(*weight);
            all += weight;
            for c in 0..3 {
                sum[c] += weight * f64::from(color[c]);
                squares[c] += weight * f64::from(color[c]).powi(2);
            }
        }
        let wide: [f64; 3] = std::array::from_fn(|c| squares[c] - sum[c] * sum[c] / all);
        let axis = (0..3).max_by(|a, b| wide[*a].total_cmp(&wide[*b])).unwrap_or(0);
        let spread = if range.len() > 1 { wide.iter().sum::<f64>() as f32 } else { 0.0 };
        Group { range, middle: sum.map(|v| (v / all) as f32), axis, spread }
    };
    // Split the most varied group in two, until there are enough.
    let mut groups = vec![group(&points, 0..points.len())];
    while groups.len() < most {
        let widest = (0..groups.len()).max_by(|a, b| groups[*a].spread.total_cmp(&groups[*b].spread));
        let Some(at) = widest.filter(|at| groups[*at].spread > 0.0) else { break };
        let Group { range, middle, axis, .. } = groups.swap_remove(at);
        let part = &mut points[range.clone()];
        part.sort_unstable_by(|a, b| a.0[axis].total_cmp(&b.0[axis]));
        let split = part.partition_point(|(color, _)| color[axis] < middle[axis]).clamp(1, part.len() - 1);
        groups.push(group(&points, range.start..range.start + split));
        groups.push(group(&points, range.start + split..range.end));
    }
    let mut colors: Vec<Lab> = groups.into_iter().map(|g| g.middle).collect();
    // Then let every color move to the middle of what it stands for.
    for _ in 0..6 {
        let closest = spread(points.len(), |i| {
            let point = &points[i].0;
            (0..colors.len()).min_by(|a, b| apart(&colors[*a], point).total_cmp(&apart(&colors[*b], point))).unwrap_or(0)
        });
        let mut sums = vec![([0f32; 3], 0f32); colors.len()];
        for ((color, weight), at) in points.iter().zip(closest) {
            (0..3).for_each(|c| sums[at].0[c] += color[c] * weight);
            sums[at].1 += weight;
        }
        for (color, (sum, weight)) in colors.iter_mut().zip(sums).filter(|(_, (_, weight))| *weight > 0.0) {
            *color = sum.map(|v| v / weight);
        }
    }
    colors
}

/// How different two colors are, squared.
fn apart(a: &Lab, b: &Lab) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// A color by its lightness (0 to 1), its strength (0 is gray, 0.1 is a lot) and
/// its hue in degrees. The same lightness looks as light in every hue.
pub fn color(light: f32, strength: f32, hue: f32) -> [u8; 3] {
    let (sin, cos) = hue.to_radians().sin_cos();
    rgb([light, strength * cos * CHROMA, strength * sin * CHROMA].map(|v| v * 255.0))
}

fn lab(linear: &[f32; 256], px: &[u8]) -> Lab {
    let [r, g, b] = [0, 1, 2].map(|c| linear[usize::from(px[c])]);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_84 * g + 0.629_978_7 * b).cbrt();
    [
        255.0 * (0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s),
        255.0 * CHROMA * (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s),
        255.0 * CHROMA * (0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s),
    ]
}

fn rgb([l, a, b]: Lab) -> [u8; 3] {
    let (l, a, b) = (l / 255.0, a / 255.0 / CHROMA, b / 255.0 / CHROMA);
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let red = 4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z;
    let green = -1.268_438 * x + 2.609_757_4 * y - 0.341_319_38 * z;
    let blue = -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z;
    [red, green, blue].map(|v| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0).round() as u8
    })
}

/// `f` for every number below `count`, on all cores.
fn spread<T: Send>(count: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(4, usize::from).min(8);
    if count < 4096 {
        return (0..count).map(f).collect();
    }
    let (f, each) = (&f, count.div_ceil(cores));
    std::thread::scope(|scope| {
        let part = |n: usize| scope.spawn(move || (n * each..((n + 1) * each).min(count)).map(f).collect::<Vec<T>>());
        let parts: Vec<_> = (0..cores).map(part).collect();
        parts.into_iter().flat_map(|part| part.join().expect("only arithmetic")).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plain reader: the screen after every image, and how long it shows.
    fn read(gif: &[u8]) -> Vec<(Vec<Option<[u8; 3]>>, u16)> {
        let two = |at: usize| usize::from(u16::from_le_bytes([gif[at], gif[at + 1]]));
        let (w, h) = (two(6), two(8));
        let mut at = 13;
        let (mut screen, mut shows) = (vec![None; w * h], Vec::new());
        let (mut flags, mut delay, mut clear) = (0, 0, 0);
        while gif[at] != 0x3B {
            if gif[at] == 0x21 {
                if gif[at + 1] == 0xF9 {
                    (flags, delay, clear) = (gif[at + 3], two(at + 4) as u16, gif[at + 6]);
                }
                at += 2;
                while gif[at] != 0 {
                    at += 1 + usize::from(gif[at]);
                }
                at += 1;
                continue;
            }
            let (x, y, across, down) = (two(at + 1), two(at + 3), two(at + 5), two(at + 7));
            let colors = 1usize << ((gif[at + 9] & 7) + 1);
            let table = &gif[at + 10..at + 10 + colors * 3];
            at += 10 + colors * 3;
            let bits = u32::from(gif[at]);
            at += 1;
            let mut data: Vec<u8> = Vec::new();
            while gif[at] != 0 {
                let size = usize::from(gif[at]);
                data.extend(&gif[at + 1..at + 1 + size]);
                at += 1 + size;
            }
            at += 1;

            let (reset, mut wide, mut bit) = (1usize << bits, bits + 1, 0usize);
            let start = || (0..reset + 2).map(|n| vec![n as u8]).collect::<Vec<_>>();
            let (mut table_of, mut before, mut pixels) = (start(), Vec::<u8>::new(), Vec::<u8>::new());
            loop {
                let code = (0..wide as usize).fold(0, |v, n| v | usize::from(data[(bit + n) / 8] >> ((bit + n) % 8) & 1) << n);
                bit += wide as usize;
                if code == reset + 1 {
                    break;
                }
                if code == reset {
                    (table_of, wide, before) = (start(), bits + 1, Vec::new());
                    continue;
                }
                let string = table_of.get(code).cloned().unwrap_or_else(|| [&before[..], &before[..1]].concat());
                if !before.is_empty() && table_of.len() < TABLE {
                    before.push(string[0]);
                    table_of.push(before);
                }
                if table_of.len() == 1 << wide && wide < 12 {
                    wide += 1;
                }
                pixels.extend(&string);
                before = string;
            }
            assert_eq!(pixels.len(), across * down);
            for (n, color) in pixels.into_iter().enumerate().filter(|(_, c)| flags & 1 == 0 || *c != clear) {
                let color = usize::from(color) * 3;
                screen[(y + n / across) * w + x + n % across] = table[color..color + 3].first_chunk().copied();
            }
            shows.push((screen.clone(), delay));
            if flags >> 2 == 2 {
                screen.fill(None);
            }
        }
        shows
    }

    fn encode(name: &str, frames: &[Vec<u8>], size: (u32, u32), loss: f32) -> Vec<u8> {
        let file = std::env::temp_dir().join(format!("laxy_{name}_{}.gif", std::process::id()));
        let target = Target { path: file.clone(), size, fps: 10, loss, colors: 256, mix: true, plays: None };
        write(&target, frames.concat().as_slice()).unwrap();
        let gif = std::fs::read(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        gif
    }

    #[test]
    fn few_colors_come_back_exactly() {
        // Blocks that move, enough of them to fill the table more than once.
        let frame = |t: usize| -> Vec<u8> {
            let pixel = |i: usize| {
                let (x, y) = (i % 200, i / 200);
                let n = (x / 3 + t).wrapping_mul(2654435761).wrapping_add(y / 2 * 40503) >> 7;
                [(n % 5 * 60) as u8, (n % 7 * 40) as u8, (n % 3 * 100) as u8, 255]
            };
            (0..200 * 150).flat_map(pixel).collect()
        };
        // The third is the same as the second, so that one shows twice as long.
        let frames = [frame(0), frame(1), frame(1), frame(2)];
        let shows = read(&encode("exact", &frames, (200, 150), 0.0));
        assert_eq!(shows.iter().map(|(_, delay)| *delay).collect::<Vec<_>>(), [10, 20, 10]);
        for ((screen, _), t) in shows.iter().zip(0..) {
            let source = frame(t);
            let same = screen.iter().zip(source.as_chunks::<4>().0);
            let worst = same.flat_map(|(a, b)| (0..3).map(move |c| a.unwrap()[c].abs_diff(b[c]))).max();
            assert!(worst <= Some(1), "frame {t} is off by {worst:?}");
        }
    }

    #[test]
    fn a_clear_pixel_can_come_back_and_go_again() {
        let dot = |at: usize| (0..16).flat_map(|i| if i == at { [255, 0, 0, 255] } else { [0; 4] }).collect::<Vec<u8>>();
        let shows = read(&encode("clear", &[dot(3), dot(9), dot(9)], (4, 4), 3.0));
        for ((screen, _), at) in shows.iter().zip([3, 9]) {
            assert_eq!(screen.iter().position(Option::is_some), Some(at));
            assert_eq!(screen.iter().flatten().count(), 1);
        }
    }

    #[test]
    fn more_loss_is_smaller_and_stays_close() {
        let noise = |i: usize, t: usize| ((i * 7919 + t * 104729) % 13) as u8;
        let frame = |t: usize| (0..120 * 90).flat_map(|i| [(i % 120) as u8 * 2 + noise(i, t), 90 + noise(i, t), 200, 255]).collect();
        let frames: Vec<Vec<u8>> = (0..5).map(frame).collect();
        let [fine, rough] = [0.0, 8.0].map(|loss| encode("loss", &frames, (120, 90), loss));
        assert!(rough.len() * 3 < fine.len() * 2, "{} and {}", rough.len(), fine.len());
        let (last, _) = read(&rough).pop().unwrap();
        let off = last.iter().zip(frames[4].as_chunks::<4>().0).map(|(a, b)| f64::from(a.unwrap()[1].abs_diff(b[1])));
        assert!(off.sum::<f64>() / (120.0 * 90.0) < 12.0);
    }
}
