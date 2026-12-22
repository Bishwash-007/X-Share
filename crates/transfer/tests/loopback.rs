//! End-to-end transfers between real sender and receiver over loopback TCP.

mod common;

use std::time::Duration;

use common::{accept, pattern, transfer, tree, write_file};
use xshare_transfer::{
    CancellationToken, Decision, ErrorCode, IncomingOffer, Origin, RejectReason, TransferConfig,
    TransferState,
};

fn token() -> CancellationToken {
    CancellationToken::new()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transfers_small_empty_and_unicode_files() {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let small = pattern(10_000, 1);
    let files = vec![
        write_file(src.path(), "small.bin", &small),
        write_file(src.path(), "empty.txt", b""),
        write_file(src.path(), "résumé 名前.txt", b"unicode"),
    ];
    let run = transfer(
        &files,
        dest.path(),
        TransferConfig::default(),
        accept,
        token(),
        token(),
        |_| {},
    )
    .await;
    let sent = run.sent.expect("send succeeds");
    let received = run.received.expect("receive succeeds");
    assert_eq!((sent.files, sent.bytes), (3, 10_007));
    assert_eq!(
        run.states,
        (TransferState::Completed, TransferState::Completed)
    );
    assert_eq!(received.files.len(), 3);
    assert_eq!(std::fs::read(dest.path().join("small.bin")).unwrap(), small);
    assert_eq!(std::fs::read(dest.path().join("empty.txt")).unwrap(), b"");
    assert_eq!(
        std::fs::read(dest.path().join("résumé 名前.txt")).unwrap(),
        b"unicode"
    );
    assert_eq!(
        tree(dest.path()),
        ["empty.txt", "résumé 名前.txt", "small.bin"]
    );
}

/// Many small files in one transfer (TESTING.md §3), with names that differ
/// only in case and a long name, all checked byte for byte.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_small_files_arrive_intact() {
    const COUNT: usize = 1_000;
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let long_name = format!("{}.txt", "n".repeat(200));
    let mut names: Vec<String> = (0..COUNT - 1).map(|i| format!("file-{i:04}.dat")).collect();
    names.push(long_name);
    let files: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, name)| write_file(src.path(), name, &pattern(i % 4096, i as u64)))
        .collect();
    let expected_bytes: u64 = (0..COUNT).map(|i| (i % 4096) as u64).sum();
    let run = transfer(
        &files,
        dest.path(),
        TransferConfig::default(),
        accept,
        token(),
        token(),
        |_| {},
    )
    .await;
    let sent = run.sent.expect("send succeeds");
    let received = run.received.expect("receive succeeds");
    assert_eq!((sent.files as usize, sent.bytes), (COUNT, expected_bytes));
    assert_eq!(received.files.len(), COUNT);
    for (i, name) in names.iter().enumerate() {
        assert_eq!(
            std::fs::read(dest.path().join(name)).unwrap(),
            pattern(i % 4096, i as u64),
            "{name}"
        );
    }
    let mut want = names.clone();
    want.sort();
    assert_eq!(tree(dest.path()), want, "no extra or missing files");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multi_chunk_file_with_odd_chunk_size_matches() {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let data = pattern(3 * 1024 * 1024 + 17, 7);
    let files = vec![write_file(src.path(), "data.bin", &data)];
    let config = TransferConfig {
        chunk_size: 64 * 1024 + 3,
        ..TransferConfig::default()
    };
    let run = transfer(
        &files,
        dest.path(),
        config,
        accept,
        token(),
        token(),
        |_| {},
    )
    .await;
    run.sent.expect("send succeeds");
    run.received.expect("receive succeeds");
    assert_eq!(std::fs::read(dest.path().join("data.bin")).unwrap(), data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn existing_files_are_never_overwritten() {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    write_file(dest.path(), "doc.txt", b"keep me");
    let files = vec![write_file(src.path(), "doc.txt", b"incoming")];
    let run = transfer(
        &files,
        dest.path(),
        TransferConfig::default(),
        accept,
        token(),
        token(),
        |_| {},
    )
    .await;
    let received = run.received.expect("receive succeeds");
    assert!(run.sent.is_ok());
    assert_eq!(received.files[0].path.file_name().unwrap(), "doc (1).txt");
    assert_eq!(
        std::fs::read(dest.path().join("doc.txt")).unwrap(),
        b"keep me"
    );
    assert_eq!(
        std::fs::read(dest.path().join("doc (1).txt")).unwrap(),
        b"incoming"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejection_transfers_nothing() {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let files = vec![write_file(src.path(), "a.txt", b"a")];
    let reject = |offer: IncomingOffer| async move {
        assert_eq!(offer.files.len(), 1);
        assert_eq!(offer.peer.display_name, "alice");
        Decision::Reject(RejectReason::Declined)
    };
    let run = transfer(
        &files,
        dest.path(),
        TransferConfig::default(),
        reject,
        token(),
        token(),
        |_| {},
    )
    .await;
    let s = run.sent.unwrap_err();
    assert_eq!(
        (s.code, s.origin),
        (ErrorCode::RejectedByReceiver, Origin::Peer)
    );
    let r = run.received.unwrap_err();
    assert_eq!(
        (r.code, r.origin),
        (ErrorCode::RejectedByReceiver, Origin::Local)
    );
    assert!(tree(dest.path()).is_empty());
    assert_eq!(
        run.states,
        (TransferState::Rejected, TransferState::Rejected)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn undecided_request_expires() {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let files = vec![write_file(src.path(), "a.txt", b"a")];
    let config = TransferConfig {
        decision_timeout: Duration::from_millis(200),
        ..TransferConfig::default()
    };
    let never = |_: IncomingOffer| std::future::pending::<Decision>();
    let run = transfer(&files, dest.path(), config, never, token(), token(), |_| {}).await;
    let s = run.sent.unwrap_err();
    assert_eq!(
        (s.code, s.origin),
        (ErrorCode::RequestExpired, Origin::Peer)
    );
    assert_eq!(run.received.unwrap_err().code, ErrorCode::RequestExpired);
    assert_eq!(run.states, (TransferState::Expired, TransferState::Expired));
    assert!(tree(dest.path()).is_empty());
}

async fn cancel_mid_transfer(cancel_sender: bool) {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let files = vec![
        write_file(src.path(), "first.bin", &pattern(1024, 3)),
        write_file(src.path(), "big.bin", &pattern(8 * 1024 * 1024, 4)),
    ];
    let config = TransferConfig {
        chunk_size: 4096,
        ..TransferConfig::default()
    };
    let (sender_cancel, receiver_cancel) = (token(), token());
    let trigger = if cancel_sender {
        sender_cancel.clone()
    } else {
        receiver_cancel.clone()
    };
    let run = transfer(
        &files,
        dest.path(),
        config,
        accept,
        sender_cancel,
        receiver_cancel,
        move |p| {
            if p.bytes_done > 64 * 1024 {
                trigger.cancel();
            }
        },
    )
    .await;
    let s = run.sent.unwrap_err();
    let r = run.received.unwrap_err();
    assert_eq!(s.code, ErrorCode::Cancelled);
    assert_eq!(r.code, ErrorCode::Cancelled);
    let (initiator, other) = if cancel_sender { (&s, &r) } else { (&r, &s) };
    assert_eq!(initiator.origin, Origin::Local);
    assert_eq!(other.origin, Origin::Peer);
    // Nothing visible and no temporary files left, not even the completed first file.
    assert!(tree(dest.path()).is_empty(), "{:?}", tree(dest.path()));
    assert_eq!(
        run.states,
        (TransferState::Cancelled, TransferState::Cancelled)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sender_cancellation_cleans_up_receiver() {
    cancel_mid_transfer(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn receiver_cancellation_stops_sender() {
    cancel_mid_transfer(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn duplicate_names_are_refused_before_sending() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let files = vec![
        write_file(a.path(), "same.txt", b"1"),
        write_file(b.path(), "SAME.txt", b"2"),
    ];
    let run = transfer(
        &files,
        dest.path(),
        TransferConfig::default(),
        accept,
        token(),
        token(),
        |_| {},
    )
    .await;
    assert_eq!(run.sent.unwrap_err().code, ErrorCode::InvalidManifest);
    assert!(run.received.is_err());
    assert!(tree(dest.path()).is_empty());
}

/// Overwrites `path` in place with different bytes of the same length.
fn rewrite_same_size(path: &std::path::Path) {
    use std::io::{Seek, SeekFrom, Write};
    let mut f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    f.seek(SeekFrom::Start(0)).unwrap();
    f.write_all(b"EDITED").unwrap();
    f.sync_all().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_size_edit_after_selection_is_source_changed() {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let file = write_file(src.path(), "doc.txt", &pattern(64 * 1024, 7));
    let edited = file.clone();
    let run = transfer(
        std::slice::from_ref(&file),
        dest.path(),
        TransferConfig::default(),
        // The edit lands after selection but before any byte is read.
        move |_| async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            rewrite_same_size(&edited);
            Decision::Accept
        },
        token(),
        token(),
        |_| {},
    )
    .await;
    let s = run.sent.unwrap_err();
    assert_eq!(s.code, ErrorCode::SourceChanged, "{s:?}");
    assert_eq!(s.origin, Origin::Local);
    assert_eq!(run.received.unwrap_err().code, ErrorCode::SourceChanged);
    assert!(tree(dest.path()).is_empty(), "{:?}", tree(dest.path()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_size_edit_while_sending_is_source_changed() {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let file = write_file(src.path(), "video.bin", &pattern(32 * 1024 * 1024, 8));
    let edited = file.clone();
    let once = std::sync::Once::new();
    let config = TransferConfig {
        chunk_size: 4096,
        ..TransferConfig::default()
    };
    let run = transfer(
        std::slice::from_ref(&file),
        dest.path(),
        config,
        accept,
        token(),
        token(),
        move |p| {
            if p.bytes_done > 64 * 1024 {
                once.call_once(|| rewrite_same_size(&edited));
            }
        },
    )
    .await;
    // Without the modification-time check this would "complete" with the
    // receiver's digest matching the mixed bytes the sender actually read.
    let s = run.sent.unwrap_err();
    assert_eq!(s.code, ErrorCode::SourceChanged, "{s:?}");
    assert_eq!(run.received.unwrap_err().code, ErrorCode::SourceChanged);
    assert!(tree(dest.path()).is_empty(), "{:?}", tree(dest.path()));
}
