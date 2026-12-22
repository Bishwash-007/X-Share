# tests/performance

No hard performance targets yet (`docs/TESTING.md` §5). These are the first baselines.

## Automated

- `crates/transfer/tests/memory.rs` (`peak_memory_does_not_scale_with_file_size`): peak memory
  while sending must stay flat as the file grows.
- `crates/transfer/tests/loopback.rs` (`many_small_files_arrive_intact`): 1,000 small files in one
  transfer over loopback.

## Baselines (T-012, 2026-12-22, debug app builds, home Wi-Fi)

| Measurement                                  | Result                                                  |
| -------------------------------------------- | ------------------------------------------------------- |
| 4 GiB, Mac → Galaxy A15 (5 GHz)              | 163 s, ~25 MiB/s; app PSS flat at ~330 MB               |
| 4 GiB, Galaxy A15 → Mac (5 GHz)              | ~183 s, ~23 MiB/s; app PSS flat at ~360 MB              |
| Copy of a received 4 GiB file into Downloads | 31 s extra on the A15                                   |
| 200 MB, Galaxy A15 → Redmi 9C (2.4 GHz)      | ~41 s including the copy to Downloads (~5 MB/s)         |
| 1,000 small files (0–4 KiB each), loopback   | 5.2 s in a debug build, about 5 ms of overhead per file |
| Wi-Fi drop detected by the sender            | 30 s (the idle timeout)                                 |
| App backgrounded, detected by the Mac sender | within 15 s                                             |

Memory was read with `adb shell dumpsys meminfo` during each transfer. Most of the app's PSS is the
React Native runtime in a debug build, not transfer buffers. It did not grow with the file.

Not measured yet: CPU use, time to discover, handshake latency, time to first byte, cancellation
latency, and anything on Windows or iOS.
