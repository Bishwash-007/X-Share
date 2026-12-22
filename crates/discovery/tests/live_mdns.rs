//! Live mDNS tests: real multicast on this machine's interfaces.
//!
//! Ignored by default because they depend on the host network (CI runners and
//! sandboxes often lack multicast). Run with:
//! `cargo test -p xshare-discovery -- --ignored --test-threads=1`

use std::time::Duration;

use tokio::time::timeout;
use xshare_discovery::{Announcement, Discovery, DiscoveryEvent, NetworkHealth};
use xshare_protocol::message::Platform;

fn announcement(seed: u8, port: u16) -> Announcement {
    Announcement {
        device_id: format!("{seed:02x}").repeat(32),
        display_name: format!("Live test {seed}"),
        platform: Platform::MacOs,
        port,
    }
}

async fn wait_for(
    browser: &mut xshare_discovery::Browser,
    mut pred: impl FnMut(&DiscoveryEvent) -> bool,
) -> DiscoveryEvent {
    timeout(Duration::from_secs(10), async {
        loop {
            let ev = browser.next().await.expect("daemon running");
            if pred(&ev) {
                return ev;
            }
        }
    })
    .await
    .expect("event within 10 s")
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a real network with multicast"]
async fn announce_browse_and_withdraw() {
    let a = Discovery::start().unwrap();
    let b = Discovery::start().unwrap();
    println!("health: {:?}", b.health().await);
    let ann = announcement(0xa1, 47911);
    let mut browser = b.browse(None).unwrap();
    let ad = a.advertise(&ann).unwrap();

    let found = wait_for(
        &mut browser,
        |e| matches!(e, DiscoveryEvent::Found(d) if d.device_id == ann.device_id),
    )
    .await;
    let DiscoveryEvent::Found(d) = found else {
        unreachable!()
    };
    println!("found: {d:?}");
    assert_eq!(d.display_name, ann.display_name);
    assert!(d.compatible);
    assert!(!d.addresses.is_empty());
    assert!(d.addresses.iter().all(|s| s.port() == 47911));

    ad.withdraw().await;
    // Other devices (or earlier test runs) on the network may withdraw too:
    // wait for ours.
    let lost = wait_for(
        &mut browser,
        |e| matches!(e, DiscoveryEvent::Lost { device_id } if *device_id == ann.device_id),
    )
    .await;
    assert_eq!(
        lost,
        DiscoveryEvent::Lost {
            device_id: ann.device_id.clone()
        }
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a real network with multicast"]
async fn own_announcement_is_skipped() {
    let d = Discovery::start().unwrap();
    let mine = announcement(0xb2, 47912);
    let other = announcement(0xc3, 47913);
    let mut browser = d.browse(Some(&mine.device_id)).unwrap();
    let _a = d.advertise(&mine).unwrap();
    let _b = d.advertise(&other).unwrap();
    // Other tests and devices may announce concurrently: look only at ours.
    let ours = |id: &str| id == mine.device_id || id == other.device_id;
    let ev = wait_for(
        &mut browser,
        |e| matches!(e, DiscoveryEvent::Found(d) if ours(&d.device_id)),
    )
    .await;
    let DiscoveryEvent::Found(first) = ev else {
        unreachable!()
    };
    assert_eq!(first.device_id, other.device_id);
    // Give our own announcement time to show up: it must never be reported.
    let mine_seen = timeout(Duration::from_secs(3), async {
        loop {
            if let Some(DiscoveryEvent::Found(d)) = browser.next().await
                && d.device_id == mine.device_id
            {
                return d;
            }
        }
    })
    .await;
    assert!(
        mine_seen.is_err(),
        "own announcement was reported: {mine_seen:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_usable_interface_is_reported_actionably() {
    let d = Discovery::start().unwrap();
    d.disable_all_interfaces_for_tests().unwrap();
    // The daemon applies interface changes asynchronously.
    let mut health = d.health().await;
    for _ in 0..20 {
        if !matches!(health, NetworkHealth::Ready { .. }) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        health = d.health().await;
    }
    println!("health with interfaces disabled: {health:?}");
    assert!(
        matches!(
            health,
            NetworkHealth::NoNetwork | NetworkHealth::MulticastUnavailable { .. }
        ),
        "{health:?}"
    );
}
