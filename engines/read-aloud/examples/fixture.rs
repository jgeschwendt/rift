//! `cargo run --release --example fixture -- <out.pcm> [<voice>=]<text>…`: the engines' synthetic
//! fixture, Pocket TTS saying each text in its preset voice (alba unless one of `VOICES` is named,
//! each voice loaded once), 0.5 s of silence first, 0.7 s between, 1.5 s last, as 16 kHz 16-bit
//! mono little-endian PCM, the file a file-fed ear plays. No recording of a person.
#![expect(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::integer_division_remainder_used,
    reason = "sample counts and the 24 kHz to 16 kHz index map, over a few seconds of audio"
)]
#![expect(
    unused_crate_dependencies,
    reason = "the library's, which the example reaches through it"
)]

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::{env, fs, io};

use read_aloud::models::Model;
use read_aloud::speak::Voice as _;

/// Pocket TTS's preset voices: a text's `<voice>=` prefix is read as a voice only when it names
/// one, so a text holding `=` is said whole.
const VOICES: [&str; 8] = [
    "alba", "azelma", "cosette", "eponine", "fantine", "javert", "jean", "marius",
];

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut pockets = BTreeMap::new();
    let mut said = vec![0.0; 12_000];
    for (at, arg) in args.iter().skip(1).enumerate() {
        if at > 0 {
            said.resize(said.len() + 16_800, 0.0);
        }
        let (voice, text) = arg
            .split_once('=')
            .filter(|&(voice, _)| VOICES.contains(&voice))
            .unwrap_or(("alba", arg));
        let pocket = match pockets.entry(voice) {
            Entry::Occupied(held) => held.into_mut(),
            Entry::Vacant(free) => {
                free.insert(Model::load(&["--voice".to_owned(), voice.to_owned()])?)
            }
        };
        pocket.speak(text, &mut |chunk| {
            said.extend_from_slice(chunk);
            Ok(true)
        })?;
    }
    said.resize(said.len() + 36_000, 0.0);
    // 24 kHz to 16 kHz: each output sample interpolated between its two neighbours
    let pcm: Vec<u8> = (0..said.len() * 2 / 3)
        .map(|at| {
            let (whole, part) = (at * 3 / 2, if at % 2 == 1 { 0.5 } else { 0.0 });
            let next = said.get(whole + 1).copied().unwrap_or_default();
            said[whole].mul_add(1.0 - part, next * part)
        })
        .flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
        .collect();
    fs::write(args.first().map_or("fixture.pcm", String::as_str), pcm)
}
