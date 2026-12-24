//! Plays the mix of the audio editor, also while that is still being made.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, OutputCallbackInfo, Stream, StreamConfig};
use laxy_core::mix::{self, loudest};
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

const RATE: usize = mix::RATE as usize;
/// How often a second the loudness is kept, to draw it.
const PEAKS: usize = 200;

/// One second.
struct Block {
    samples: Vec<i16>,
    peaks: [f32; PEAKS],
}

/// The whole mix, coming in from the start.
///
/// shortcut: in memory, 11 MB for a minute. Keep it in a file when projects of
/// hours get normal.
pub struct Sound {
    frames: usize,
    blocks: Vec<OnceLock<Block>>,
    /// The rest isn't coming.
    pub broken: AtomicBool,
}

impl Sound {
    pub fn new(seconds: f64) -> Self {
        let frames = (seconds * RATE as f64).round() as usize;
        let blocks = std::iter::repeat_with(OnceLock::new).take(frames.div_ceil(RATE)).collect();
        Self { frames, blocks, broken: AtomicBool::new(false) }
    }

    /// Take in what ffmpeg makes. `news` is called for every second of it.
    pub fn fill(&self, mut from: impl Read, news: impl Fn()) {
        for (n, block) in self.blocks.iter().enumerate() {
            let mut bytes = vec![0; RATE.min(self.frames - n * RATE) * 4];
            if from.read_exact(&mut bytes).is_err() {
                return;
            }
            let samples: Vec<_> = bytes.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
            let mut peaks = [0f32; PEAKS];
            for (i, sample) in samples.iter().enumerate() {
                let peak = &mut peaks[i / 2 * PEAKS / RATE];
                *peak = peak.max(f32::from(sample.unsigned_abs()) / 32767.0);
            }
            let _ = block.set(Block { samples, peaks });
            news();
        }
    }

    pub fn seconds(&self) -> f64 {
        self.frames as f64 / RATE as f64
    }

    /// Whether it is there up to this moment, or to the end.
    pub fn has(&self, at: f64) -> bool {
        // They come in order.
        let last = (at.max(0.0) as usize).min(self.blocks.len().saturating_sub(1));
        self.blocks.get(last).is_none_or(|block| block.get().is_some())
    }

    /// The loudest between two moments, 1 being the most that fits.
    pub fn peak(&self, from: f64, to: f64) -> f64 {
        let mut most: f64 = 0.0;
        for n in from.max(0.0) as usize..=to.max(0.0) as usize {
            let Some(block) = self.blocks.get(n).and_then(OnceLock::get) else { break };
            let there = |at: f64| (at - n as f64).clamp(0.0, 1.0) * PEAKS as f64;
            most = most.max(loudest(&block.peaks, there(from), there(to)));
        }
        most
    }

    /// Left and right, or None when that isn't there yet.
    fn frame(&self, n: usize) -> Option<[f32; 2]> {
        if n >= self.frames {
            return Some([0.0; 2]);
        }
        let samples = &self.blocks[n / RATE].get()?.samples;
        let at = n % RATE * 2;
        Some([samples[at], samples[at + 1]].map(|sample| f32::from(sample) / 32768.0))
    }
}

/// What the window and the sound device share. That one can never wait.
#[derive(Default)]
struct Deck {
    /// To go on with instead.
    next: Mutex<Option<Arc<Sound>>>,
    /// The next frame that the device gets.
    at: AtomicUsize,
    /// How many frames before that are not heard yet.
    behind: AtomicUsize,
    lost: AtomicBool,
}

/// Playing, until it is dropped. It takes the device that is the default now, so
/// plugging in headphones and pressing play again is enough.
pub struct Player {
    deck: Arc<Deck>,
    /// Where it started, in frames.
    from: usize,
    /// None in tests.
    stream: Option<Stream>,
}

impl Player {
    pub fn start(sound: Arc<Sound>, at: f64) -> Result<Self, String> {
        let deck = Arc::new(Deck::default());
        let mut player = Self { deck: deck.clone(), from: 0, stream: None };
        player.seek(at);
        if !cfg!(test) {
            player.stream = Some(open(sound, deck)?);
        }
        Ok(player)
    }

    /// The moment that is heard now. `passed` is since the last frame.
    pub fn heard(&self, passed: f64) -> f64 {
        if self.stream.is_none() {
            self.deck.at.fetch_add((passed * RATE as f64) as usize, Relaxed);
        }
        let at = self.deck.at.load(Relaxed).saturating_sub(self.deck.behind.load(Relaxed));
        at.max(self.from) as f64 / RATE as f64
    }

    pub fn seek(&mut self, at: f64) {
        self.from = (at * RATE as f64) as usize;
        self.deck.at.store(self.from, Relaxed);
    }

    /// Go on with another mix, from the same moment.
    pub fn change(&self, sound: Arc<Sound>) {
        *self.deck.next.lock().unwrap_or_else(PoisonError::into_inner) = Some(sound);
    }

    /// The device is gone.
    pub fn is_lost(&self) -> bool {
        self.deck.lost.load(Relaxed)
    }
}

fn open(mut sound: Arc<Sound>, deck: Arc<Deck>) -> Result<Stream, String> {
    let device = cpal::default_host().default_output_device().ok_or("No sound device was found.")?;
    // Windows and PipeWire turn this into what the device wants.
    let config = StreamConfig { channels: 2, sample_rate: mix::RATE, buffer_size: BufferSize::Default };
    let errors = deck.clone();
    let play = move |out: &mut [f32], info: &OutputCallbackInfo| {
        let time = info.timestamp();
        let ahead = time.playback.duration_since(time.callback).as_secs_f64();
        deck.behind.store((ahead * RATE as f64) as usize, Relaxed);
        let next = deck.next.try_lock().ok().and_then(|mut next| next.take());
        let (at, frames) = (deck.at.load(Relaxed), out.len() / 2);
        out.fill(0.0);
        let mut played = 0;
        for (n, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let Some(mut now) = sound.frame(at + n) else { break };
            if let Some(next) = &next {
                // From one to the other without a click.
                let part = n as f32 / frames as f32;
                let new = next.frame(at + n).unwrap_or_default();
                now = [0, 1].map(|ear| now[ear] * (1.0 - part) + new[ear] * part);
            }
            *pair = now;
            played += 1;
        }
        if let Some(next) = next {
            sound = next;
        }
        // Unless somebody just went to another moment.
        let _ = deck.at.compare_exchange(at, at + played, Relaxed, Relaxed);
    };
    let failed = move |error: cpal::Error| {
        let fine = [ErrorKind::Xrun, ErrorKind::DeviceChanged, ErrorKind::RealtimeDenied];
        if !fine.contains(&error.kind()) {
            errors.lost.store(true, Relaxed);
        }
    };
    let trouble = |e: cpal::Error| format!("The sound device can't be used: {e}");
    let stream = device.build_output_stream(config, play, failed, None).map_err(trouble)?;
    stream.play().map_err(trouble)?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_can_be_used_while_it_comes_in() {
        // 2.5 seconds that get louder, of which only 1.6 arrive.
        let frames = |seconds: f64| (0..(seconds * RATE as f64) as usize).map(|n| (n / 4) as i16);
        let bytes: Vec<_> = frames(1.6).flat_map(|s| [s, -s]).flat_map(i16::to_le_bytes).collect();
        let sound = Sound::new(2.5);
        let news = AtomicUsize::new(0);
        sound.fill(&bytes[..], || {
            news.fetch_add(1, Relaxed);
        });
        assert_eq!((sound.blocks.len(), news.load(Relaxed)), (3, 1));
        assert!(sound.has(0.9) && !sound.has(1.1) && !sound.has(99.0));
        assert_eq!(sound.frame(400), Some([100.0 / 32768.0, -100.0 / 32768.0]));
        assert_eq!((sound.frame(RATE), sound.frame(3 * RATE)), (None, Some([0.0; 2])));
        assert!((sound.peak(0.4, 0.5) - 0.183).abs() < 0.002, "{}", sound.peak(0.4, 0.5));
        assert_eq!(sound.peak(1.5, 1.6), 0.0);
    }
}
