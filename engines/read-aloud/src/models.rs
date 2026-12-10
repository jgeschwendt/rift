//! The speech models behind [`Voice`]: Pocket TTS or Phonon 31M through ptts, on the CPU.
//!
//! `--tts` chooses one at start: Pocket TTS, Kyutai's checkpoint without voice cloning, read with
//! `pocket.json`, the config ptts's own tests load it with; or Phonon 31M, Gradium's. The voice is
//! primed once in a session each span's stream reuses.

use std::fmt::{self, Debug, Display, Formatter};
use std::io;
use std::path::{Path, PathBuf};

use link::{flag, hub};
use ptts::checkpoint::{Checkpoint, ResolveOptions};
use ptts::preprocess::Lang;
use ptts::synth::{DeviceKind, Session, SpeechOptions, Synth, SynthBuilder};
use ptts::voice_catalog::VoiceCatalog;

use crate::speak::{PIECE, Voice};
use crate::trim::Trim;

/// Phonon's Hugging Face repo and revision, its snapshot the default `--phonon`: the 31M English
/// model, Apache-2.0 (the 40M ones are not).
pub const PHONON: [&str; 2] = [
    "gradium/phonon-31m-en",
    "92741c5b07d085ff840e26fea8ce43110b87852f",
];
/// Phonon's voice catalog, for a voice its checkpoint does not hold.
pub const PHONON_VOICES: [&str; 2] = [
    "gradium/phonon-voices",
    "a0637bef1714e5a42545a52932fedd71ed9ed522",
];
/// Pocket's, the default `--pocket`.
pub const POCKET: [&str; 2] = [
    "kyutai/pocket-tts-without-voice-cloning",
    "00eac05ed3d16bdc3f6b5d598874019c34a89214",
];
/// Pocket's weights in its snapshot.
const POCKET_WEIGHTS: &str = "tts_b6369a24.safetensors";
/// Pocket's sampling temperature, its reference CLI's; Phonon keeps its checkpoint's.
const TEMPERATURE: f32 = 0.7;
/// Tensor threads unless `--threads`: under load 4 beat one a core, Pocket 20× real time against
/// 16×, Phonon 52× against 34× (measured 2026-12-09 · the bake-off, a load average near 17).
const THREADS: usize = 4;

/// One model and voice, primed.
pub struct Model {
    /// `pocket` or `phonon`.
    name: &'static str,
    /// The voice's primed session.
    session: Session,
}

impl Debug for Model {
    #[inline]
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Model")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Model {
    /// The model `args` choose: `--tts pocket` (the default, voice alba) or `phonon` (voice
    /// `default`, its checkpoint's), `--voice` naming another, each checkpoint in its pinned
    /// snapshot unless `--pocket` or `--phonon` names a directory. Speaks one short sentence,
    /// so the first say pays no first-run stall.
    #[inline]
    pub fn load(args: &[String]) -> io::Result<Self> {
        let dir = |name: &str, pin: [&str; 2]| {
            flag(args, name).map_or_else(|| hub(pin[0], pin[1]), PathBuf::from)
        };
        let voice = flag(args, "voice");
        let mut model = match flag(args, "tts").unwrap_or("pocket") {
            "phonon" => Self::phonon(&dir("phonon", PHONON), voice.unwrap_or("default")),
            "pocket" => Self::pocket(&dir("pocket", POCKET), voice.unwrap_or("alba")),
            other => Err(io::Error::other(format!("--tts {other}: pocket or phonon"))),
        }?;
        model.speak("Ready.", &mut |_| Ok(true))?;
        Ok(model)
    }

    /// Phonon in `dir` with `voice`: its checkpoint's, else the catalog's.
    #[expect(
        clippy::single_call_fn,
        reason = "one model's loading, named for it beside the other's"
    )]
    fn phonon(dir: &Path, voice: &str) -> io::Result<Self> {
        let checkpoint = Checkpoint::resolve(dir, ResolveOptions::default()).map_err(at(dir))?;
        let mut synth = cpu(checkpoint.builder(Lang::En), dir)?;
        checkpoint.register_voices(&mut synth);
        let catalog = hub(PHONON_VOICES[0], PHONON_VOICES[1]);
        let named = VoiceCatalog::new(&catalog.to_string_lossy())
            .and_then(|voices| voices.register(&mut synth, voice))
            .map_err(at(&catalog))?;
        Self::primed("phonon", &synth, &named)
    }

    /// Pocket in `dir` with the preset `voice` (`embeddings/<voice>.safetensors`).
    #[expect(
        clippy::single_call_fn,
        reason = "one model's loading, named for it beside the other's"
    )]
    fn pocket(dir: &Path, voice: &str) -> io::Result<Self> {
        let config = serde_json::from_str(include_str!("pocket.json")).map_err(failed)?;
        let builder = Synth::builder(config, dir.join(POCKET_WEIGHTS), Lang::En)
            .tokenizer_file(dir.join("tokenizer.json"))
            .temperature(TEMPERATURE);
        let mut synth = cpu(builder, dir)?;
        let file = dir.join(format!("embeddings/{voice}.safetensors"));
        synth.add_voice_file(voice, &file).map_err(at(&file))?;
        Self::primed("pocket", &synth, voice)
    }

    /// `synth` with `voice` primed in a session of `PIECE`-token pieces.
    fn primed(name: &'static str, synth: &Synth, voice: &str) -> io::Result<Self> {
        let options = SpeechOptions::default()
            .voice(voice)
            .max_tokens_per_chunk(PIECE);
        Ok(Self {
            name,
            session: synth.session_default(&options).map_err(failed)?,
        })
    }

    /// `chunks` given through `give`, their quiet edges cut (`trim.rs`), until `give` says
    /// stop: Phonon pads a piece with about 0.14 s of quiet ahead and 0.62 s after, Pocket on
    /// ptts 0.8 with up to 0.26 s ahead.
    fn trimmed(
        &self,
        chunks: impl IntoIterator<Item = ptts::Result<Vec<f32>>>,
        give: &mut dyn FnMut(&[f32]) -> io::Result<bool>,
    ) -> io::Result<()> {
        let mut trim = Trim::new(self.rate());
        for chunk in chunks {
            if !trim.take(&chunk.map_err(failed)?, give)? {
                return Ok(());
            }
        }
        trim.end(give).map(drop)
    }
}

impl Voice for Model {
    #[inline]
    fn rate(&self) -> u32 {
        self.session.sample_rate()
    }

    #[inline]
    fn speak(
        &mut self,
        text: &str,
        give: &mut dyn FnMut(&[f32]) -> io::Result<bool>,
    ) -> io::Result<()> {
        // dropped at a stop, the stream stops its workers and joins them
        let stream = self.session.stream(text).map_err(failed)?;
        self.trimmed(stream, give)
    }
}

/// A ptts error as an I/O one naming `path`.
fn at(path: &Path) -> impl Fn(ptts::Error) -> io::Error + '_ {
    move |cause| io::Error::other(format!("{}: {cause}", path.display()))
}

/// `builder` built on the CPU, its failure naming `dir`.
fn cpu(builder: SynthBuilder, dir: &Path) -> io::Result<Synth> {
    builder.device(DeviceKind::Cpu).build().map_err(at(dir))
}

/// A ptts error as an I/O one.
fn failed(cause: impl Display) -> io::Error {
    io::Error::other(cause.to_string())
}

/// Sets the tensor threads `--threads` names, else [`THREADS`]; called before any thread starts,
/// as xn sets the variable rayon's pool reads.
#[inline]
pub fn threads(args: &[String]) -> io::Result<()> {
    let threads = flag(args, "threads").map_or(Ok(THREADS), str::parse);
    xn::set_num_threads(threads.map_err(|cause| failed(format!("--threads: {cause}")))?);
    Ok(())
}

#[cfg(test)]
#[expect(
    clippy::panic_in_result_fn,
    reason = "a test asserts, and propagates its setup with ?"
)]
mod tests {
    use std::io;

    use super::{Model, PHONON, POCKET, failed};
    use crate::speak::Voice as _;
    use crate::trim::FLOOR;

    /// A long sentence, its pieces ending in pauses.
    const LONG: &str = "When the morning train finally pulled into the station, a little after \
        seven, the platform was crowded with commuters, students carrying heavy backpacks, and a \
        few tired travelers who had been waiting since midnight.";

    /// `args` as owned strings.
    fn args(args: &[&str]) -> Vec<String> {
        args.iter().map(ToString::to_string).collect()
    }

    /// A stop mid-span ends the stream: nothing is given after it, and the next span speaks.
    /// No time is asserted: the stop returns once ptts joins its workers, after the model step
    /// under way, which no stop interrupts, and load or an unoptimized build stretches that step,
    /// never what is heard (engines/README.md; the gate's build joined in up to 0.5 s at a load
    /// average near 60, measured 2026-12-09).
    #[test]
    fn cancels() -> io::Result<()> {
        if !weights() {
            return Ok(());
        }
        for tts in ["pocket", "phonon"] {
            let mut model = Model::load(&args(&["--tts", tts]))?;
            let mut gives = 0u8;
            model.speak(LONG, &mut |_| {
                gives = gives.saturating_add(1);
                Ok(false)
            })?;
            assert_eq!(gives, 1, "{tts}: nothing given after the stop");
            assert!(
                !said(&mut model, "Next.")?.is_empty(),
                "{tts}: the next span"
            );
        }
        Ok(())
    }

    /// Whether each 10 ms frame of `pcm` at 24 kHz is loud.
    fn loud(pcm: &[f32]) -> Vec<bool> {
        pcm.chunks_exact(240)
            .map(|frame| (frame.iter().map(|x| x * x).sum::<f32>() / 240.0).sqrt() >= FLOOR)
            .collect()
    }

    /// `model` speaking `text`, every chunk joined.
    fn said(model: &mut Model, text: &str) -> io::Result<Vec<f32>> {
        let mut pcm = Vec::new();
        model.speak(text, &mut |chunk| {
            pcm.extend_from_slice(chunk);
            Ok(true)
        })?;
        Ok(pcm)
    }

    /// `--tts` chooses the model, Pocket and alba by default, any other name refused; each
    /// speaks a short line at 24 kHz. Skipped, saying so, without the weights.
    #[test]
    fn selects() -> io::Result<()> {
        if !weights() {
            return Ok(());
        }
        let refused = Model::load(&args(&["--tts", "kokoro"]))
            .err()
            .map(|cause| cause.to_string());
        assert_eq!(
            refused.as_deref(),
            Some("--tts kokoro: pocket or phonon"),
            "refused"
        );
        for (chosen, name) in [(vec![], "pocket"), (vec!["--tts", "phonon"], "phonon")] {
            let mut model = Model::load(&args(&chosen))?;
            let pcm = said(&mut model, "The tests pass.")?;
            assert_eq!((model.name, model.rate()), (name, 24_000), "chosen");
            assert!(
                pcm.len() > 12_000 && loud(&pcm).contains(&true),
                "{name}: speech, {} samples",
                pcm.len()
            );
        }
        Ok(())
    }

    /// Each model's span is its stream with the quiet edges alone cut: every sample from 50 ms
    /// before its first loud frame to 100 ms after its last, so no word is clipped.
    #[test]
    fn trims() -> io::Result<()> {
        if !weights() {
            return Ok(());
        }
        for tts in ["phonon", "pocket"] {
            let model = Model::load(&args(&["--tts", tts]))?;
            let chunks: Vec<Vec<f32>> = (model.session.stream(LONG).map_err(failed)?)
                .collect::<Result<_, _>>()
                .map_err(failed)?;
            let raw = chunks.concat();
            let mut pcm = Vec::new();
            let mut give = |chunk: &[f32]| {
                pcm.extend_from_slice(chunk);
                Ok(true)
            };
            model.trimmed(chunks.into_iter().map(Ok), &mut give)?;
            let frames = loud(&raw);
            let first = frames.iter().position(|&on| on).unwrap_or_default();
            let last = frames.iter().rposition(|&on| on).unwrap_or_default();
            let start = first.saturating_mul(240).saturating_sub(1200);
            let end = last
                .saturating_add(1)
                .saturating_mul(240)
                .saturating_add(2400);
            assert_eq!(
                raw.get(start..end.min(raw.len())),
                Some(pcm.as_slice()),
                "{tts}: the stream from 50 ms before its first loud frame to 100 ms after its last"
            );
        }
        Ok(())
    }

    /// Whether both checkpoints are where the defaults look, saying so when not.
    fn weights() -> bool {
        let found = [POCKET, PHONON]
            .map(|pin| link::hub(pin[0], pin[1]))
            .into_iter()
            .find(|dir| !dir.join("tokenizer.json").is_file());
        if let Some(dir) = found.as_ref() {
            eprintln!("skipped: no {} (engines/README.md)", dir.display());
        }
        found.is_none()
    }
}
