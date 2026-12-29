//! Speech to text, for dictating a message. Nothing of it leaves the machine.
//!
//! The model is GigaAM v4 (MIT), its RNN-T with the head that writes punctuation and
//! capitals, in the ONNX export of `istupakov/gigaam-v4-onnx`, with whole-number weights.
//! It knows Russian and English and writes each word in its own alphabet.
//!
//! Three graphs: the encoder is run once over the whole recording, and then for each of
//! its frames the joint chooses a token out of the frame and what the decoder makes of
//! the tokens before it.

use crate::model::ModelFile;
use anyhow::{bail, Context, Result};
use ndarray::{Array1, Array2, Array3, Axis};
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::TensorRef;
use std::f64::consts::PI;
use std::io::Read;
use std::path::Path;

/// What it hears: one channel, so many samples in a second.
pub const RATE: usize = 16_000;
/// A shorter recording has no word in it.
const LEAST: usize = RATE / 10;
/// How much is recognised at once. The model takes 400 seconds, and the memory it needs
/// grows with the length.
const PIECE: usize = 30 * RATE;

const ENCODER: &str = "v4_rnnt_encoder.int8.onnx";
const DECODER: &str = "v4_rnnt_e2e_decoder.int8.onnx";
const JOINT: &str = "v4_rnnt_e2e_joint.int8.onnx";
const WORDS: &str = "v4_rnnt_e2e_vocab.txt";

/// What has to be downloaded, of one version of it, so that the sizes are its sizes.
pub fn files() -> Vec<ModelFile> {
    const FROM: &str = "https://huggingface.co/istupakov/gigaam-v4-onnx/resolve/8dc5855a691fb7f77081a46bf74c33980647c137";
    [(ENCODER, 249_687_548), (DECODER, 2_156_695), (JOINT, 704_031), (WORDS, 9_982)]
        .map(|(name, expected)| ModelFile { url: format!("{FROM}/{name}"), name, expected })
        .into()
}

const WINDOW: usize = 320;
const HOP: usize = 160;
const MELS: usize = 64;
const BINS: usize = WINDOW / 2 + 1;
/// The width of what the decoder remembers.
const STATE: usize = 320;
/// How many tokens one frame may give.
const PER_FRAME: usize = 10;

pub struct Ear {
    encoder: Session,
    decoder: Session,
    joint: Session,
    tokens: Vec<String>,
    blank: usize,
    features: Features,
}

impl Ear {
    pub fn load(dir: &Path) -> Result<Ear> {
        let open = |name: &str| -> Result<Session> {
            let path = dir.join(name);
            Session::builder()?
                .with_optimization_level(GraphOptimizationLevel::Level3)?
                .commit_from_file(&path)
                .with_context(|| format!("{} could not be loaded", path.display()))
        };
        let words = std::fs::read_to_string(dir.join(WORDS)).context("the vocabulary could not be read")?;
        let tokens = vocabulary(&words)?;
        let blank = tokens.iter().position(|t| t == "<blk>").context("the vocabulary has no blank")?;
        Ok(Ear {
            encoder: open(ENCODER)?,
            decoder: open(DECODER)?,
            joint: open(JOINT)?,
            tokens,
            blank,
            features: Features::new(),
        })
    }

    /// What is said in it.
    pub fn hear(&mut self, sound: &[f32]) -> Result<String> {
        let mut said = Vec::new();
        for piece in pieces(sound) {
            let words = self.piece(piece)?;
            if !words.is_empty() {
                said.push(words);
            }
        }
        Ok(said.join(" "))
    }

    fn piece(&mut self, sound: &[f32]) -> Result<String> {
        if sound.len() < LEAST {
            return Ok(String::new());
        }
        let mel = self.features.of(sound);
        let length = Array1::from_vec(vec![mel.shape()[2] as i64]);
        let heard = self.encoder.run(ort::inputs![
            "audio_signal" => TensorRef::from_array_view(&mel)?,
            "length" => TensorRef::from_array_view(&length)?,
        ])?;
        let encoded = heard["encoded"].try_extract_array::<f32>()?.into_dimensionality::<ndarray::Ix3>()?.to_owned();
        let frames = heard["encoded_len"].try_extract_array::<i32>()?.iter().next().copied().unwrap_or(0) as usize;
        drop(heard);

        let mut text = String::new();
        let (mut h, mut c) = (Array3::<f32>::zeros((1, 1, STATE)), Array3::<f32>::zeros((1, 1, STATE)));
        let mut said = Array3::<f32>::zeros((1, STATE, 1));
        // Before the first word it is asked what follows nothing.
        let mut last = Some(self.blank);
        let (mut at, mut here) = (0, 0);
        while at < frames.min(encoded.shape()[2]) {
            if let Some(token) = last.take() {
                let x = Array2::from_elem((1, 1), token as i64);
                let next = self.decoder.run(ort::inputs![
                    "x" => TensorRef::from_array_view(&x)?,
                    "h.1" => TensorRef::from_array_view(&h)?,
                    "c.1" => TensorRef::from_array_view(&c)?,
                ])?;
                let dec = next["dec"].try_extract_array::<f32>()?;
                said = Array3::from_shape_vec((1, STATE, 1), dec.iter().copied().collect())?;
                let kept = |name: &str| -> Result<Array3<f32>> {
                    Ok(next[name].try_extract_array::<f32>()?.into_dimensionality::<ndarray::Ix3>()?.to_owned())
                };
                (h, c) = (kept("h")?, kept("c")?);
            }
            let frame = encoded.index_axis(Axis(2), at).insert_axis(Axis(2)).to_owned();
            let chosen = self.joint.run(ort::inputs![
                "enc" => TensorRef::from_array_view(&frame)?,
                "dec" => TensorRef::from_array_view(&said)?,
            ])?;
            let scores = chosen["joint"].try_extract_array::<f32>()?;
            let best = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(self.blank, |(i, _)| i);
            if best != self.blank {
                text.push_str(self.tokens.get(best).map_or("", String::as_str));
                here += 1;
                last = Some(best);
            }
            if best == self.blank || here == PER_FRAME {
                at += 1;
                here = 0;
            }
        }
        Ok(text.trim().to_string())
    }
}

/// What is said in a recording that is read as it is made, in 16-bit samples. The model is
/// loaded meanwhile, which takes about as long as the first words do.
pub fn hear(dir: &Path, sound: &mut (impl Read + Send)) -> Result<String> {
    let mut samples = Vec::new();
    let ear = std::thread::scope(|s| {
        let ear = s.spawn(|| Ear::load(dir));
        let read = sound.read_to_end(&mut samples);
        let ear = ear.join().unwrap_or_else(|_| bail!("the speech model could not be loaded"));
        read.context("the recording broke off")?;
        ear
    });
    let samples: Vec<f32> = samples.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s) as f32 / 32_768.0).collect();
    ear?.hear(&samples)
}

/// Every token at its number. A line is the token and the number, and `▁` in a token is a
/// space.
fn vocabulary(words: &str) -> Result<Vec<String>> {
    let mut tokens = Vec::new();
    for line in words.lines().filter(|l| !l.is_empty()) {
        let Some((token, n)) = line.rsplit_once(' ') else { bail!("the vocabulary has a line without a number") };
        if n.parse() != Ok(tokens.len()) {
            bail!("the vocabulary is out of order at {n}");
        }
        tokens.push(token.replace('\u{2581}', " "));
    }
    Ok(tokens)
}

/// A long recording in pieces, each cut where it is quietest in its last third, so that no
/// word is cut in two.
fn pieces(mut sound: &[f32]) -> Vec<&[f32]> {
    let mut out = Vec::new();
    while sound.len() > PIECE {
        let quiet = (PIECE * 2 / 3..PIECE)
            .step_by(HOP)
            .min_by(|a, b| {
                let loud = |at: usize| sound[at - HOP * 5..(at + HOP * 5).min(sound.len())].iter().map(|s| s * s).sum::<f32>();
                loud(*a).total_cmp(&loud(*b))
            })
            .unwrap_or(PIECE);
        let (piece, rest) = sound.split_at(quiet);
        out.push(piece);
        sound = rest;
    }
    out.push(sound);
    out
}

/// What the encoder is given of a recording: how much of each of 64 bands there is in each
/// hundredth of a second, as a logarithm.
struct Features {
    window: Vec<f32>,
    /// cos and sin of every bin at every sample of the window.
    waves: Vec<(f32, f32)>,
    /// Of each band, its first bin and the weights from there on.
    bands: Vec<(usize, Vec<f32>)>,
}

impl Features {
    fn new() -> Features {
        let around = |k: usize| 2.0 * PI * (k % WINDOW) as f64 / WINDOW as f64;
        let window = (0..WINDOW).map(|n| (0.5 - 0.5 * around(n).cos()) as f32).collect();
        let waves = (0..BINS)
            .flat_map(|k| (0..WINDOW).map(move |n| (around(k * n).cos() as f32, around(k * n).sin() as f32)))
            .collect();
        let mel = |f: f64| 2595.0 * (1.0 + f / 700.0).log10();
        let top = mel(RATE as f64 / 2.0);
        let edge = |i: usize| 700.0 * (10f64.powf(top * i as f64 / (MELS + 1) as f64 / 2595.0) - 1.0);
        let bands = (0..MELS)
            .map(|m| {
                let (low, mid, high) = (edge(m), edge(m + 1), edge(m + 2));
                let weight = |k: usize| {
                    let f = (k * RATE / WINDOW) as f64;
                    ((f - low) / (mid - low)).min((high - f) / (high - mid)).max(0.0) as f32
                };
                let first = (0..BINS).find(|k| weight(*k) > 0.0).unwrap_or(0);
                (first, (first..BINS).map(weight).take_while(|w| *w > 0.0).collect())
            })
            .collect();
        Features { window, waves, bands }
    }

    fn of(&self, sound: &[f32]) -> Array3<f32> {
        let frames = if sound.len() < WINDOW { 0 } else { (sound.len() - WINDOW) / HOP + 1 };
        let mut out = Array3::zeros((1, MELS, frames));
        let mut power = [0f32; BINS];
        for t in 0..frames {
            let seen: Vec<f32> = sound[t * HOP..][..WINDOW].iter().zip(&self.window).map(|(s, w)| s * w).collect();
            for (k, power) in power.iter_mut().enumerate() {
                let (re, im) = seen
                    .iter()
                    .zip(&self.waves[k * WINDOW..])
                    .fold((0f32, 0f32), |(re, im), (s, (cos, sin))| (re + s * cos, im + s * sin));
                *power = re * re + im * im;
            }
            for (m, (first, weights)) in self.bands.iter().enumerate() {
                let sum: f32 = weights.iter().zip(&power[*first..]).map(|(w, p)| w * p).sum();
                out[[0, m, t]] = sum.clamp(1e-9, 1e9).ln();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vocabulary_is_read_in_its_order_with_its_spaces() {
        let words = vocabulary("<unk> 0\n\u{2581}в 1\n\u{2581} 2\nет 3\n<blk> 4\n").unwrap();
        assert_eq!(words, ["<unk>", " в", " ", "ет", "<blk>"]);
        assert!(vocabulary("a 0\nb 2\n").is_err());
        assert!(vocabulary("a\n").is_err());
    }

    #[test]
    fn a_tone_is_in_its_own_band_and_silence_is_in_none() {
        let features = Features::new();
        let tone: Vec<f32> = (0..RATE).map(|n| (2.0 * PI * 1_000.0 * n as f64 / RATE as f64).sin() as f32).collect();
        let mel = features.of(&tone);
        assert_eq!(mel.shape(), [1, MELS, 99]);
        let loudest = (0..MELS).max_by(|a, b| mel[[0, *a, 50]].total_cmp(&mel[[0, *b, 50]])).unwrap();
        // 1000 Hz is 1000 mel of the 2840 that 64 bands go over.
        assert!((21..=23).contains(&loudest), "{loudest}");
        assert!(features.of(&vec![0.0; RATE]).iter().all(|v| (*v - 1e-9f32.ln()).abs() < 1e-3));
        assert_eq!(features.of(&[0.0; 10]).shape(), [1, MELS, 0]);
    }

    #[test]
    fn a_long_recording_is_cut_where_it_is_quiet_and_nothing_of_it_is_lost() {
        let mut sound = vec![0.5f32; PIECE * 2 + 1_000];
        let quiet = PIECE - RATE;
        sound[quiet - 2_000..quiet + 2_000].fill(0.0);
        let cut = pieces(&sound);
        assert!(cut[0].len().abs_diff(quiet) < 2_000, "{}", cut[0].len());
        assert!(cut.iter().all(|p| p.len() <= PIECE));
        assert_eq!(cut.iter().map(|p| p.len()).sum::<usize>(), sound.len());
        assert_eq!(pieces(&sound[..100]).len(), 1);
    }

    /// `COWORK_HEARING_DIR=… COWORK_HEARING_SAY=file.pcm cargo test -p cowork-memory a_real_recording -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the model, which is 253 MB, and a recording"]
    fn a_real_recording_is_written_down() {
        let dir = std::env::var("COWORK_HEARING_DIR").unwrap();
        let mut sound = std::fs::File::open(std::env::var("COWORK_HEARING_SAY").unwrap()).unwrap();
        let said = hear(Path::new(&dir), &mut sound).unwrap();
        println!("{said}");
        assert!(!said.is_empty());
    }
}
