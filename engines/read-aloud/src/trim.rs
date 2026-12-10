//! A span's quiet edges cut away by measure, never by a fixed count.
//!
//! Its audio is read in 10 ms frames, a frame under [`FLOOR`] RMS quiet; the quiet before its
//! first loud frame is cut to its last 50 ms and the quiet after its last loud one to its first
//! 100 ms, so a join between spans holds about 150 ms of quiet whatever the model pads. Quiet
//! between loud frames is given whole once the next loud frame comes, so nothing inside the span
//! moves.

use std::io;

/// A frame's RMS under which it is quiet, the floor every quiet in engines/README.md is
/// measured by.
pub const FLOOR: f32 = 0.01;

/// The edges of one span as they stream.
#[derive(Debug)]
pub struct Trim {
    /// Samples in a frame.
    frame: usize,
    /// Quiet held back since the last loud frame, or since the start.
    held: Vec<f32>,
    /// Quiet samples kept ahead of the first loud frame.
    lead: usize,
    /// Samples of an unfinished frame.
    part: Vec<f32>,
    /// Whether a loud frame has come.
    sounded: bool,
    /// Quiet samples kept after the last loud frame.
    tail: usize,
}

impl Trim {
    /// The span's end: the first `tail` samples of the quiet after its last loud frame, given;
    /// whether to go on.
    #[inline]
    pub fn end(mut self, give: &mut dyn FnMut(&[f32]) -> io::Result<bool>) -> io::Result<bool> {
        self.held.append(&mut self.part);
        self.held.truncate(self.tail);
        if self.sounded && !self.held.is_empty() {
            give(&self.held)
        } else {
            Ok(true)
        }
    }

    /// The edges of a span at `rate`.
    #[must_use]
    #[inline]
    pub fn new(rate: u32) -> Self {
        let second = rate as usize;
        Self {
            frame: second.div_euclid(100).max(1),
            held: Vec::new(),
            lead: second.div_euclid(20),
            part: Vec::new(),
            sounded: false,
            tail: second.div_euclid(10),
        }
    }

    /// Takes `chunk`, handing `give` what it has decided in one piece; whether to go on.
    #[inline]
    pub fn take(
        &mut self,
        chunk: &[f32],
        give: &mut dyn FnMut(&[f32]) -> io::Result<bool>,
    ) -> io::Result<bool> {
        self.part.extend_from_slice(chunk);
        let whole = self
            .part
            .len()
            .div_euclid(self.frame)
            .saturating_mul(self.frame);
        let mut out = Vec::new();
        for frame in self
            .part
            .drain(..whole)
            .collect::<Vec<_>>()
            .chunks(self.frame)
        {
            let power =
                frame.iter().map(|sample| sample * sample).sum::<f32>() / frame.len() as f32;
            let loud = power.sqrt() >= FLOOR;
            self.held.extend_from_slice(frame);
            if !self.sounded {
                // of the quiet ahead of the first loud frame only the lead is ever kept
                let keep = self.lead.saturating_add(if loud { frame.len() } else { 0 });
                drop(self.held.drain(..self.held.len().saturating_sub(keep)));
            }
            if loud {
                out.append(&mut self.held);
                self.sounded = true;
            }
        }
        if out.is_empty() { Ok(true) } else { give(&out) }
    }
}

#[cfg(test)]
#[expect(
    clippy::panic_in_result_fn,
    reason = "a test asserts, and propagates its setup with ?"
)]
mod tests {
    use std::io;

    use super::Trim;

    /// Runs `audio` through a trim at 1 kHz (10-sample frames, 50 samples of lead, 100 of tail)
    /// in chunks of `size`; the pieces given.
    fn trimmed(audio: &[f32], size: usize) -> io::Result<Vec<Vec<f32>>> {
        let mut given = Vec::new();
        let mut give = |piece: &[f32]| {
            given.push(piece.to_vec());
            Ok(true)
        };
        let mut trim = Trim::new(1000);
        for chunk in audio.chunks(size) {
            assert!(trim.take(chunk, &mut give)?, "goes on");
        }
        assert!(trim.end(&mut give)?, "goes on");
        Ok(given)
    }

    /// A span of 100 quiet samples, a soft onset under the floor, speech with a pause inside it,
    /// a soft fall and 200 quiet: cut to the lead before the first loud frame (the soft onset
    /// kept whole within it) and the tail after the last, the pause and every loud sample kept,
    /// however the audio is chunked.
    #[test]
    fn edges() -> io::Result<()> {
        let mut audio = vec![0.0f32; 100];
        audio.extend([0.005f32; 10]);
        audio.extend([0.5f32; 30]);
        audio.extend([0.0f32; 60]);
        audio.extend([-0.5f32; 20]);
        audio.extend([0.005f32; 20]);
        audio.extend([0.0f32; 200]);
        // a partial frame last: quiet, past the tail
        audio.extend([0.0f32; 5]);
        let want: Vec<f32> = audio.get(60..320).unwrap_or_default().to_vec();
        for size in [1, 7, 64, 1000] {
            assert_eq!(trimmed(&audio, size)?.concat(), want, "chunks of {size}");
        }
        assert_eq!(
            trimmed(&audio, 1000)?.len(),
            2,
            "a piece a chunk, then the tail"
        );
        Ok(())
    }

    /// Quiet alone gives nothing, an unfinished frame included; a stop from `give` is passed
    /// back, from a chunk and from the end.
    #[test]
    fn stops() -> io::Result<()> {
        assert!(trimmed(&[0.0f32; 95], 64)?.is_empty(), "nothing sounded");
        let mut stop = |_: &[f32]| Ok(false);
        let mut trim = Trim::new(1000);
        assert!(!trim.take(&[0.5f32; 10], &mut stop)?, "stopped mid-span");
        assert!(
            trim.take(&[0.0f32; 10], &mut stop)?,
            "quiet held, nothing given"
        );
        assert!(!trim.end(&mut stop)?, "stopped at the end");
        Ok(())
    }
}
