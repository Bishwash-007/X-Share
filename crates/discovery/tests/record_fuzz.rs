//! Deterministic fuzzing of discovery records (T-012). Anyone on the LAN can
//! announce anything; the parser must never panic, and whatever it accepts
//! must be well-formed. Acceptance is still only a hint, never identity.

use std::net::IpAddr;

use xshare_discovery::record::parse;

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

const ID: &str = "1dc97db352f43f79aa00bb11cc22dd33ee44ff5566778899aabbccddeeff0011";

fn pick<'a>(rng: &mut Rng, options: &[&'a str]) -> &'a str {
    options[rng.below(options.len())]
}

#[test]
fn hostile_announcements_never_panic_and_accepted_ones_are_well_formed() {
    let seed = std::env::var("XSHARE_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7u64);
    let iters: u64 = std::env::var("XSHARE_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    let mut rng = Rng(seed | 1);
    let long_name = "n".repeat(300);
    let names = [
        "A",
        "",
        " ",
        "Alice's Mac",
        "\u{0}",
        "\u{202e}evil",
        "名前",
        long_name.as_str(),
        "a\nb",
    ];
    let ids = [
        ID,
        "",
        "zz",
        &ID[..63],
        "1DC97DB352F43F79AA00BB11CC22DD33EE44FF5566778899AABBCCDDEEFF0011",
    ];
    let pvs = [
        "1",
        "1,2",
        "",
        "x",
        "1,1,1",
        "65536",
        "-1",
        " 1 ",
        "1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17",
    ];
    let keys = [
        "txtvers", "id", "name", "pf", "pv", "ID", "Name", "", "x", "id",
    ];
    let ips: [IpAddr; 6] = [
        "10.0.0.2".parse().unwrap(),
        "127.0.0.1".parse().unwrap(),
        "0.0.0.0".parse().unwrap(),
        "fe80::1".parse().unwrap(),
        "224.0.0.251".parse().unwrap(),
        "255.255.255.255".parse().unwrap(),
    ];
    let mut accepted = 0u64;
    for _ in 0..iters {
        let id = pick(&mut rng, &ids);
        let instance = match rng.below(3) {
            0 => format!("xshare-{}", id.get(..16).unwrap_or(id)),
            1 => format!("xshare-{}", &ID[..16]),
            _ => "x".repeat(rng.below(80)),
        };
        let mut txt: Vec<(String, Option<Vec<u8>>)> = vec![
            (
                "txtvers".into(),
                Some(pick(&mut rng, &["1", "2", "", "01"]).as_bytes().to_vec()),
            ),
            ("id".into(), Some(id.as_bytes().to_vec())),
            (
                "name".into(),
                Some(pick(&mut rng, &names).as_bytes().to_vec()),
            ),
            (
                "pf".into(),
                Some(
                    pick(&mut rng, &["macos", "android", "beos", ""])
                        .as_bytes()
                        .to_vec(),
                ),
            ),
            ("pv".into(), Some(pick(&mut rng, &pvs).as_bytes().to_vec())),
        ];
        for _ in 0..rng.below(4) {
            match rng.below(4) {
                0 if !txt.is_empty() => {
                    let i = rng.below(txt.len());
                    txt.remove(i);
                }
                1 => {
                    let key = pick(&mut rng, &keys).to_owned();
                    txt.insert(0, (key, None));
                }
                2 => {
                    let bytes: Vec<u8> = (0..rng.below(16)).map(|_| rng.next() as u8).collect();
                    let key = pick(&mut rng, &keys).to_owned();
                    txt.insert(rng.below(txt.len() + 1), (key, Some(bytes)));
                }
                _ => {}
            }
        }
        let addrs: Vec<IpAddr> = (0..rng.below(4))
            .map(|_| ips[rng.below(ips.len())])
            .collect();
        let port = [0u16, 1, 47800, 65535][rng.below(4)];
        let result = parse(
            &instance,
            port,
            addrs,
            txt.iter().map(|(k, v)| (k.as_str(), v.as_deref())),
        );
        if let Ok(d) = result {
            accepted += 1;
            assert!(d.device_id.len() == 64 && d.device_id.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(!d.display_name.is_empty() && d.display_name.chars().count() <= 255);
            assert!(
                !d.display_name.chars().any(char::is_control),
                "{:?}",
                d.display_name
            );
            assert!(!d.addresses.is_empty() && d.addresses.iter().all(|a| a.port() != 0));
            assert!(
                d.addresses
                    .iter()
                    .all(|a| !a.ip().is_unspecified() && !a.ip().is_multicast())
            );
        }
    }
    assert!(
        accepted > 0,
        "no record was ever accepted; the generator is broken"
    );
    eprintln!("seed {seed}: {iters} records, {accepted} accepted");
}
