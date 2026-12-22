//! Deterministic mutation fuzzing of everything a peer controls on the wire
//! (T-012). Every valid fixture is mutated many ways; the decoders must never
//! panic, and anything they accept must re-encode and decode to the same value.
//!
//! `XSHARE_FUZZ_ITERS` sets the number of cases (default 20 000, a few seconds).
//! `XSHARE_FUZZ_SEED` replays a run.

use std::fs;
use std::path::Path;

use xshare_protocol::frame::{decode_frame, decode_message_frame, encode_control_frame};
use xshare_protocol::path::validate_relative_path;
use xshare_protocol::{decode_message, encode_message};

/// xorshift64*: tiny, deterministic, and good enough to drive mutations.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn valid_fixtures() -> Vec<Vec<u8>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/valid");
    let mut out: Vec<Vec<u8>> = fs::read_dir(dir)
        .unwrap()
        .map(|e| fs::read(e.unwrap().path()).unwrap())
        .collect();
    out.sort();
    assert!(!out.is_empty());
    out
}

/// Byte sequences that tend to reach edge cases in a JSON/UUID/path decoder.
const TOKENS: &[&[u8]] = &[
    b"\"",
    b"\\",
    b"{",
    b"}",
    b"[",
    b"]",
    b",",
    b":",
    b"null",
    b"true",
    b"-1",
    b"0",
    b"1e309",
    b"18446744073709551616",
    b"9007199254740993",
    b"\"..\"",
    b"\"/\"",
    b"\"a/../b\"",
    b"\"\\u0000\"",
    b"\"\\ud800\"",
    b"\"CON\"",
    b"\xff\xfe",
    b"\xc3\x28",
    b"\"version\":2",
    b"\"type\":\"HELLO\"",
    b"\"type\":\"NOPE\"",
    b"[[[[[[[[[[[[[[[[",
];

fn mutate(rng: &mut Rng, input: &[u8], other: &[u8]) -> Vec<u8> {
    let mut m = input.to_vec();
    // Mostly one mutation, so many cases stay valid JSON and reach the
    // field validators; sometimes several.
    let rounds = if rng.below(2) == 0 {
        1
    } else {
        1 + rng.below(4)
    };
    for _ in 0..rounds {
        let len = m.len();
        match rng.below(8) {
            0 if len > 0 => {
                let i = rng.below(len);
                m[i] ^= 1 << rng.below(8);
            }
            1 if len > 0 => {
                let i = rng.below(len);
                m[i] = [0, 0xff, b'"', b'{', b'9', b'\\', b' ', 0x80][rng.below(8)];
            }
            2 => {
                let i = rng.below(len + 1);
                let t = TOKENS[rng.below(TOKENS.len())];
                m.splice(i..i, t.iter().copied());
            }
            3 if len > 0 => {
                let a = rng.below(len);
                let b = (a + 1 + rng.below(16)).min(len);
                m.drain(a..b);
            }
            4 if len > 0 => {
                let a = rng.below(len);
                let b = (a + 1 + rng.below(64)).min(len);
                let copy = m[a..b].to_vec();
                let at = rng.below(m.len() + 1);
                m.splice(at..at, copy);
            }
            5 => m.truncate(rng.below(len + 1)),
            6 if !other.is_empty() => {
                // Splice: head of one message, tail of another.
                let cut = rng.below(len + 1);
                let from = rng.below(other.len());
                m.truncate(cut);
                m.extend_from_slice(&other[from..]);
            }
            _ => {
                let i = rng.below(len + 1);
                let junk: Vec<u8> = (0..rng.below(8)).map(|_| rng.next() as u8).collect();
                m.splice(i..i, junk);
            }
        }
    }
    m
}

#[test]
fn mutated_messages_never_panic_and_accepted_ones_round_trip() {
    let seed = env_u64("XSHARE_FUZZ_SEED", 0x5eed_0001);
    let iters = env_u64("XSHARE_FUZZ_ITERS", 20_000);
    let corpus = valid_fixtures();
    let mut rng = Rng(seed | 1);
    let (mut accepted, mut rejected) = (0u64, 0u64);
    for case in 0..iters {
        let base = &corpus[rng.below(corpus.len())];
        let other = &corpus[rng.below(corpus.len())];
        let input = mutate(&mut rng, base, other);
        match decode_message(&input) {
            Ok(env) => {
                accepted += 1;
                let bytes = match encode_message(&env) {
                    Ok(bytes) => bytes,
                    // PROTOCOL.md §10.3: unknown error codes decode to a
                    // fallback that is never re-sent. Anything else must encode.
                    Err(e) if format!("{e:?}").contains("decode-only") => continue,
                    Err(e) => panic!(
                        "case {case} (seed {seed}): decoded but cannot re-encode: {e:?}\n{}",
                        String::from_utf8_lossy(&input)
                    ),
                };
                let again = decode_message(&bytes).unwrap_or_else(|e| {
                    panic!("case {case} (seed {seed}): re-encoded form rejected: {e:?}")
                });
                assert_eq!(
                    again, env,
                    "case {case} (seed {seed}): round trip changed the message"
                );
            }
            Err(_) => rejected += 1,
        }
        // The same bytes inside a frame, possibly with a corrupted header.
        if let Ok(mut frame) = encode_control_frame(&input) {
            if rng.below(4) == 0 && !frame.is_empty() {
                let i = rng.below(frame.len().min(5));
                frame[i] ^= 1 << rng.below(8);
            }
            let cut = if rng.below(3) == 0 {
                rng.below(frame.len() + 1)
            } else {
                frame.len()
            };
            if let Ok(Some((_, used))) = decode_message_frame(&frame[..cut]) {
                assert!(used <= cut, "case {case}: consumed more than the buffer");
            }
        }
    }
    eprintln!("seed {seed}: {iters} cases, {accepted} accepted, {rejected} rejected");
    // The mutations must stay close enough to valid input to exercise the
    // validators, not only the JSON parser.
    assert!(
        accepted > iters / 50,
        "only {accepted} mutants decoded; mutations too destructive"
    );
}

#[test]
fn random_bytes_never_panic_the_frame_decoder() {
    let seed = env_u64("XSHARE_FUZZ_SEED", 0x5eed_0002);
    let iters = env_u64("XSHARE_FUZZ_ITERS", 20_000);
    let mut rng = Rng(seed | 1);
    for case in 0..iters {
        let len = rng.below(64);
        let mut buf: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        // Often make the length prefix plausible so the payload path runs.
        if len >= 5 && rng.below(2) == 0 {
            let payload = (len - 5) as u32;
            buf[..4].copy_from_slice(&payload.to_be_bytes());
        }
        if let Ok(Some((_, used))) = decode_frame(&buf) {
            assert!(
                used <= buf.len(),
                "case {case}: consumed more than the buffer"
            );
        }
    }
}

#[test]
fn random_relative_paths_never_panic_and_never_escape() {
    let seed = env_u64("XSHARE_FUZZ_SEED", 0x5eed_0003);
    let iters = env_u64("XSHARE_FUZZ_ITERS", 20_000);
    let mut rng = Rng(seed | 1);
    let pieces = [
        "a", "..", ".", "/", "\\", "C:", "CON", "nul.txt", " ", "\u{0}", "\u{202e}", "é",
        "e\u{301}", "名", "~", ":", "*", "?", "|", "<", ">", "\"", "%2e%2e", "\u{ff0f}",
        "file.txt",
    ];
    for _ in 0..iters {
        let path: String = (0..1 + rng.below(8))
            .map(|_| pieces[rng.below(pieces.len())])
            .collect();
        if validate_relative_path(&path).is_ok() {
            assert!(
                !path.starts_with('/') && !path.contains('\\'),
                "accepted {path:?}"
            );
            assert!(
                !path
                    .split('/')
                    .any(|s| s.is_empty() || s == "." || s == ".."),
                "accepted traversal-capable path {path:?}"
            );
            assert!(!path.contains('\u{0}'), "accepted NUL in {path:?}");
        }
    }
}
