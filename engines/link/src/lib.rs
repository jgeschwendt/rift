//! What rift's Rust engines share (docs/protocol.html#engines): the daemon's socket, a
//! connection past its hello, the stream's PCM as hex, a flag's value, a model's place in the
//! Hugging Face cache, and standing: a session run again forever, a stop signal one stderr line.

/// A daemon a test plays, for the engines' suites.
#[cfg(any(test, feature = "fake"))]
pub mod fake {
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::{env, fs, io, process};

    use serde_json::{Value, json};

    use super::{BufReader, Conn};

    /// A socket in a directory of its own under the system's temp directory.
    #[derive(Debug)]
    #[non_exhaustive]
    pub struct Fake {
        /// What accepts on it.
        pub listener: UnixListener,
        /// The socket's path.
        pub sock: PathBuf,
    }

    impl Fake {
        /// The next connection, its hello answered: it and its first request.
        #[inline]
        pub fn accept(&self) -> io::Result<(Conn, Value)> {
            let (write, _) = self.listener.accept()?;
            let mut conn = Conn {
                hello: Value::Null,
                read: BufReader::new(write.try_clone()?),
                write,
            };
            drop(conn.line()?);
            conn.send(&json!({"boot": 1u8, "ok": true, "proto": 1u8}))?;
            let request = conn.line()?;
            Ok((conn, request))
        }

        /// A fresh socket for the test `name`.
        #[inline]
        pub fn new(name: &str) -> io::Result<Self> {
            let dir = env::temp_dir().join(format!("rift-{name}-{}", process::id()));
            drop(fs::remove_dir_all(&dir));
            fs::create_dir_all(&dir)?;
            let sock = dir.join("rift.sock");
            Ok(Self {
                listener: UnixListener::bind(&sock)?,
                sock,
            })
        }
    }
}

use std::io::{self, BufRead as _, BufReader, Write as _};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, process, thread};

use serde_json::{Value, json};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;
use signal_hook::low_level::signal_name;

/// The stream's rate: 16 kHz mono.
pub const RATE: u64 = 16_000;

/// One connection to the daemon, past its hello.
#[derive(Debug)]
pub struct Conn {
    /// The hello's reply: the daemon's boot, version and state.
    hello: Value,
    /// Its read side, a line at a time.
    read: BufReader<UnixStream>,
    /// Its write side.
    write: UnixStream,
}

impl Conn {
    /// The hello's reply.
    #[inline]
    #[must_use]
    pub const fn hello(&self) -> &Value {
        &self.hello
    }

    /// The next line read, as JSON; the connection's end an error.
    #[inline]
    pub fn line(&mut self) -> io::Result<Value> {
        let mut text = String::new();
        if self.read.read_line(&mut text)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the connection ended",
            ));
        }
        serde_json::from_str(&text).map_err(io::Error::other)
    }

    /// Connects to `sock`, says hello as `client` and sends `request`: the connection and the
    /// request's reply, or the refusing line as the error.
    #[inline]
    pub fn open(sock: &Path, client: &str, request: &Value) -> io::Result<(Self, Value)> {
        let write = UnixStream::connect(sock)?;
        let mut conn = Self {
            hello: Value::Null,
            read: BufReader::new(write.try_clone()?),
            write,
        };
        let mut reply = Value::Null;
        for line in [
            &json!({"client": client, "op": "hello", "proto": 1u8}),
            request,
        ] {
            conn.send(line)?;
            reply = conn.line()?;
            if reply["ok"] != true {
                return Err(io::Error::other(reply.to_string()));
            }
            // the hello's reply kept, the request's returned
            if conn.hello.is_null() {
                conn.hello = reply.clone();
            }
        }
        Ok((conn, reply))
    }

    /// Writes `line` and its newline.
    #[inline]
    pub fn send(&mut self, line: &Value) -> io::Result<()> {
        writeln!(self.write, "{line}")
    }

    /// Ends both directions, so a reader blocked on it wakes to its end.
    #[inline]
    pub fn shutdown(&self) {
        drop(self.write.shutdown(Shutdown::Both));
    }

    /// A second handle writing on the same connection, so one thread reads while another writes;
    /// only one of the two is ever read.
    #[inline]
    pub fn twin(&self) -> io::Result<Self> {
        Ok(Self {
            hello: self.hello.clone(),
            read: BufReader::new(self.write.try_clone()?),
            write: self.write.try_clone()?,
        })
    }
}

/// The value after `--<name>` among `args`.
#[must_use]
#[inline]
pub fn flag<'args>(args: &'args [String], name: &str) -> Option<&'args str> {
    args.iter()
        .skip_while(|arg| arg.strip_prefix("--") != Some(name))
        .nth(1)
        .map(String::as_str)
}

/// A frame's samples, from its hex of 16-bit little-endian PCM, as floats in [-1, 1).
#[must_use]
#[inline]
pub fn samples(hex: &str) -> Vec<f32> {
    let byte = |pair: &[u8]| {
        str::from_utf8(pair)
            .ok()
            .and_then(|text| u8::from_str_radix(text, 16).ok())
            .unwrap_or_default()
    };
    hex.as_bytes()
        .chunks_exact(4)
        .map(|quad| {
            let (low, high) = quad.split_at(2);
            f32::from(i16::from_le_bytes([byte(low), byte(high)])) / 32768.0
        })
        .collect()
}

/// Samples as a give's hex: clamped to 16 bits, little-endian, lowercase.
#[must_use]
#[inline]
pub fn hex(samples: &[f32]) -> String {
    samples
        .iter()
        .flat_map(|&sample| ((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
        .fold(
            String::with_capacity(samples.len().saturating_mul(4)),
            |mut out, byte| {
                out.extend(
                    [byte >> 4u8, byte & 15u8]
                        .map(|nibble| char::from_digit(u32::from(nibble), 16).unwrap_or_default()),
                );
                out
            },
        )
}

/// The snapshot of Hugging Face repo `repo` at `revision` in the hub cache: `$HF_HUB_CACHE`,
/// else `$HF_HOME/hub`, else `~/.cache/huggingface/hub`, where `hf download` puts it.
#[must_use]
#[inline]
pub fn hub(repo: &str, revision: &str) -> PathBuf {
    let home = || PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".cache/huggingface");
    env::var_os("HF_HUB_CACHE")
        .map_or_else(
            || {
                env::var_os("HF_HOME")
                    .map_or_else(home, PathBuf::from)
                    .join("hub")
            },
            PathBuf::from,
        )
        .join(format!("models--{}", repo.replace('/', "--")))
        .join("snapshots")
        .join(revision)
}

/// The daemon's socket: `run/rift.sock` under `$RIFT_ROOT`, else under `~/.local/state/rift`.
#[must_use]
#[inline]
pub fn socket() -> PathBuf {
    env::var_os("RIFT_ROOT")
        .map_or_else(
            || PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".local/state/rift"),
            PathBuf::from,
        )
        .join("run/rift.sock")
}

/// Stands as `name`, as a device does, until a stop signal.
///
/// SIGTERM, SIGINT and SIGHUP each end it with one stderr line, `<name>: stopped by SIG<name>`,
/// and exit 0; `session` runs again forever, each end waited out `$RIFT_POLL_MS` (default 1000)
/// ms; its failure is one stderr line, said once until another cause or a session's clean end.
#[inline]
pub fn stand(name: &str, session: &mut dyn FnMut() -> io::Result<()>) -> ! {
    let named = name.to_owned();
    // an engine that cannot be stopped cleanly does not stand
    let stops = [SIGHUP, SIGINT, SIGTERM];
    let mut caught = Signals::new(stops).unwrap_or_else(|why| quit(&format!("{name}: {why}"), 1));
    drop(thread::spawn(move || {
        let said = caught
            .forever()
            .next()
            .and_then(signal_name)
            .unwrap_or_default();
        quit(&format!("{named}: stopped by {said}"), 0)
    }));
    let poll = env::var("RIFT_POLL_MS")
        .ok()
        .and_then(|held| held.parse().ok())
        .unwrap_or(1000);
    let mut said = String::new();
    loop {
        let cause = session()
            .err()
            .map(|cause| cause.to_string())
            .unwrap_or_default();
        if !cause.is_empty() && cause != said {
            drop(writeln!(io::stderr(), "{name}: {cause}"));
        }
        said = cause;
        thread::sleep(Duration::from_millis(poll));
    }
}

/// An engine's end: `line` on stderr, then `code`. A function of its own, so its lines keep
/// their count in a coverage profile the exit writes.
#[expect(
    clippy::exit,
    reason = "a stop signal's exit 0, as rift's devices, or a failed start's 1"
)]
fn quit(line: &str, code: i32) -> ! {
    drop(writeln!(io::stderr(), "{line}"));
    process::exit(code)
}

#[cfg(test)]
#[expect(
    clippy::panic_in_result_fn,
    reason = "a test asserts, and propagates its setup with ?"
)]
mod tests {
    use std::process::Command;
    use std::{env, fs, io, iter, thread};

    use serde_json::json;
    use signal_hook::consts::SIGTERM;
    use signal_hook::low_level::raise;

    use super::fake::Fake;
    use super::{Conn, flag, hex, hub, samples, socket, stand};

    /// PCM round-trips through hex, clamped, and a flag's value is the word after it.
    #[test]
    fn words() {
        let pcm = [0.0f32, 0.5, -1.0, 2.0];
        assert_eq!(
            hex(&pcm),
            "0000ff3f0180ff7f",
            "16-bit little-endian, clamped"
        );
        assert_eq!(
            samples(&hex(&pcm)),
            [
                0.0f32,
                16383.0 / 32768.0,
                -32767.0 / 32768.0,
                32767.0 / 32768.0
            ],
            "back as floats"
        );
        let args = ["ear-desk", "--bar", "0.7", "--x"].map(str::to_owned);
        assert_eq!(
            (flag(&args, "bar"), flag(&args, "x"), flag(&args, "y")),
            (Some("0.7"), None, None),
            "the word after the flag"
        );
    }

    /// The socket and the hub cache follow their variables, each case a child of this suite with
    /// its environment set, since the suite never mutates its own.
    #[test]
    fn places() -> io::Result<()> {
        if env::var_os("LINK_PLACES").is_some() {
            println!("\nat {} {}", socket().display(), hub("a/b", "c").display());
            return Ok(());
        }
        let mut seen = Vec::new();
        for vars in [
            &[("RIFT_ROOT", "r"), ("HF_HUB_CACHE", "h")][..],
            &[("HF_HOME", "f")],
            &[],
        ] {
            let out = Command::new(env::current_exe()?)
                .args(["--exact", "tests::places", "--nocapture", "--quiet"])
                .env_remove("RIFT_ROOT")
                .env_remove("HF_HUB_CACHE")
                .env_remove("HF_HOME")
                .env("HOME", "/home")
                .env("LINK_PLACES", "1")
                .envs(vars.iter().copied())
                .output()?;
            let printed = String::from_utf8_lossy(&out.stdout).into_owned();
            seen.push(
                printed
                    .lines()
                    .find_map(|line| line.strip_prefix("at "))
                    .unwrap_or_default()
                    .to_owned(),
            );
        }
        assert_eq!(
            seen,
            [
                "r/run/rift.sock h/models--a--b/snapshots/c",
                "/home/.local/state/rift/run/rift.sock f/hub/models--a--b/snapshots/c",
                "/home/.local/state/rift/run/rift.sock /home/.cache/huggingface/hub/models--a--b/snapshots/c",
            ],
            "each variable in its order"
        );
        Ok(())
    }

    /// A connection: hello then the request, its reply returned; a twin writing on it; a shutdown
    /// ending it, its own read the end; a refusal its line. The end is read after the shutdown,
    /// on the shut side: on macOS a read already blocked when a shutdown(2) lands can sleep
    /// through it, though a fresh read sees the end (observed 2026-12-09 · the peer's read here
    /// hung in 1 to 5 % of runs under load).
    #[test]
    fn connection() -> io::Result<()> {
        let fake = Fake::new("link-connection")?;
        let sock = fake.sock.clone();
        let client = thread::spawn(move || -> io::Result<String> {
            let said =
                |cause: Option<io::Error>| cause.map(|why| why.to_string()).unwrap_or_default();
            let (mut conn, reply) = Conn::open(&sock, "test", &json!({"op": "x"}))?;
            conn.twin()?.send(&json!({"op": "y"}))?;
            conn.shutdown();
            let ended = said(conn.line().err());
            let refused = said(Conn::open(&sock, "test", &json!({"op": "x"})).err());
            Ok(format!(
                "{} {reply} {ended} {refused}",
                conn.hello()["boot"]
            ))
        });
        let (mut conn, request) = fake.accept()?;
        assert_eq!(request, json!({"op": "x"}), "the request after the hello");
        conn.send(&json!({"ok": true, "seq": 1u8}))?;
        assert_eq!(conn.line()?, json!({"op": "y"}), "the twin's line");
        let (mut other, _) = fake.accept()?;
        other.send(&json!({"code": "taken", "ok": false}))?;
        assert_eq!(
            client.join().ok().transpose()?.unwrap_or_default(),
            r#"1 {"ok":true,"seq":1} the connection ended {"code":"taken","ok":false}"#,
            "the hello's boot, the reply, the shutdown's end, then the refusal"
        );
        Ok(())
    }

    /// `stand`, run as a child of this suite: a failure said once while it repeats, the stop
    /// signal's line and exit 0.
    #[test]
    fn standing() -> io::Result<()> {
        if env::var_os("LINK_STAND").is_some() {
            let mut tries = 0u8;
            stand("probe", &mut || {
                tries = tries.saturating_add(1);
                if tries == 3 {
                    drop(raise(SIGTERM));
                }
                Err(io::Error::other("down"))
            });
        }
        let out = Command::new(env::current_exe()?)
            .args(["--exact", "tests::standing", "--nocapture"])
            .env("LINK_STAND", "1")
            .env("RIFT_POLL_MS", "1")
            .output()?;
        assert_eq!(
            (
                String::from_utf8_lossy(&out.stderr).into_owned(),
                out.status.code()
            ),
            (
                "probe: down\nprobe: stopped by SIGTERM\n".to_owned(),
                Some(0i32)
            ),
            "one line per cause, then the stop"
        );
        Ok(())
    }

    /// `stand` unable to arm its stop signals (its child here out of file descriptors): one
    /// line and exit 1, never standing unstoppable.
    #[test]
    fn refusing() -> io::Result<()> {
        if env::var_os("LINK_REFUSE").is_some() {
            let mut held: Vec<fs::File> = iter::repeat_with(|| fs::File::open("/dev/null"))
                .map_while(Result::ok)
                .collect();
            // one descriptor left: too few for the signals' socket pair, enough for the exit
            drop(held.pop());
            let mut session = || Ok(());
            session()?;
            stand("probe", &mut session);
        }
        let out = Command::new("/bin/sh")
            .args([
                "-c",
                r#"ulimit -n 64 && exec "$0" --exact tests::refusing --nocapture"#,
            ])
            .arg(env::current_exe()?)
            .env("LINK_REFUSE", "1")
            .output()?;
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(
            (said.lines().last(), out.status.code()),
            (Some("probe: Too many open files (os error 24)"), Some(1i32)),
            "one line, exit 1"
        );
        Ok(())
    }
}
