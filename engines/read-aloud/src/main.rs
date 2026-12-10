//! `read-aloud <track> [--tts pocket|phonon] [--voice <name>] [--pocket <dir>] [--phonon <dir>]
//! [--threads <n>]`: rift's reference speech engine on the mouth `<track>`. The model `--tts`
//! names (Pocket TTS, voice alba, unless told) speaks each say as its text comes, in spans of
//! whole sentences as long as one model piece, its 24 kHz audio given as it is made; each
//! checkpoint defaults to its pinned snapshot in the Hugging Face cache (engines/README.md),
//! `--threads` to 4.
#![expect(
    unused_crate_dependencies,
    reason = "the library's, which the binary reaches through it"
)]

use std::env;
use std::process::ExitCode;

use read_aloud::models::{self, Model};
use read_aloud::speak;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(track) = args.first().filter(|held| !held.starts_with('-')) else {
        eprintln!(
            "usage: read-aloud <track> [--tts pocket|phonon] [--voice <name>] [--pocket <dir>] \
             [--phonon <dir>] [--threads <n>]"
        );
        return ExitCode::from(2);
    };
    let mut voice = match models::threads(&args).and_then(|()| Model::load(&args)) {
        Ok(voice) => voice,
        Err(cause) => {
            eprintln!("read-aloud: {cause}; the downloads are in engines/README.md");
            return ExitCode::FAILURE;
        }
    };
    link::stand("read-aloud", &mut || {
        speak::session(&link::socket(), track, &mut voice)
    })
}
