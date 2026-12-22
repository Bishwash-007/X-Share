//! Acceptance (T-003): peak heap usage during a transfer must not scale with
//! file size. A counting global allocator measures the peak while a 64 MiB
//! file crosses loopback TCP; the budget is a small fraction of that.
//!
//! This file holds a single test so no concurrent test pollutes the counters.

// Test-only instrumentation: a global allocator must implement the unsafe
// `GlobalAlloc` trait. It only forwards to `System` and updates counters.
#![allow(unsafe_code)]

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{accept, transfer};
use xshare_transfer::{CancellationToken, TransferConfig};

struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every method forwards to `System` with the caller's arguments
// unchanged; the counters do not affect allocation behavior.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forwarded unchanged.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let now = CURRENT.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: forwarded unchanged.
        unsafe { System.dealloc(ptr, layout) };
        CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: forwarded unchanged.
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            let now = if new_size >= layout.size() {
                CURRENT.fetch_add(new_size - layout.size(), Ordering::Relaxed) + new_size
                    - layout.size()
            } else {
                CURRENT.fetch_sub(layout.size() - new_size, Ordering::Relaxed)
                    - (layout.size() - new_size)
            };
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const FILE_SIZE: usize = 64 * 1024 * 1024;
const BUDGET: usize = 8 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn peak_memory_does_not_scale_with_file_size() {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let path = src.path().join("large.bin");
    {
        // Write the source in 1 MiB pieces so setup itself stays small.
        let mut f = std::fs::File::create(&path).unwrap();
        let block = common::pattern(1024 * 1024, 42);
        for i in 0..(FILE_SIZE / block.len()) {
            let mut b = block.clone();
            b[0] = i as u8;
            f.write_all(&b).unwrap();
        }
    }

    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    let run = transfer(
        std::slice::from_ref(&path),
        dest.path(),
        TransferConfig::default(),
        accept,
        CancellationToken::new(),
        CancellationToken::new(),
        |_| {},
    )
    .await;
    let peak_growth = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    run.sent.expect("send succeeds");
    run.received.expect("receive succeeds");

    eprintln!("peak heap growth during 64 MiB transfer: {peak_growth} bytes");
    assert!(
        peak_growth < BUDGET,
        "peak heap growth {peak_growth} B exceeds {BUDGET} B for a {FILE_SIZE} B file"
    );

    // Byte-for-byte comparison, streamed.
    let mut a = std::fs::File::open(&path).unwrap();
    let mut b = std::fs::File::open(dest.path().join("large.bin")).unwrap();
    let (mut x, mut y) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let n = a.read(&mut x).unwrap();
        let mut filled = 0;
        while filled < n {
            let m = b.read(&mut y[filled..n]).unwrap();
            assert!(m > 0, "destination shorter than source");
            filled += m;
        }
        assert_eq!(x[..n], y[..n]);
        if n == 0 {
            assert_eq!(b.read(&mut y).unwrap(), 0, "destination longer than source");
            break;
        }
    }
}
