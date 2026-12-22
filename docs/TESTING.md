# Testing Strategy

## 1. Test layers

- Unit: protocol parsing, state transitions, path validation, transfer math
- Component: discovery, TLS, storage, queue, bridge API
- Integration: two peers complete real transfers
- Interoperability: every supported platform pair
- Security: malformed inputs, spoofed discovery, path traversal, resource limits
- Performance: throughput, memory, CPU, concurrent transfer behavior
- Manual UX: permissions, prompts, file picker, app lifecycle, error recovery

## 2. Interoperability matrix

Test all sender/receiver combinations across macOS, Windows, Linux, Android, and iOS. At minimum, release testing must cover each platform as both sender and receiver and include representative cross-platform pairs.

## 3. Required scenarios

- Small file, large file, many small files
- Folder with nested directories
- Unicode and long filenames
- Duplicate destination filenames
- Empty file
- File modified during send
- Network drop and reconnect
- Sender cancellation
- Receiver rejection
- Receiver app backgrounded or suspended
- Insufficient storage
- Permission denied
- Unsupported protocol version
- Malformed or oversized manifest
- Invalid relative path and traversal attempts
- Unknown and trusted sender flows
- Discovery unavailable; manual connection fallback

## 4. Integrity

For successful transfers:
- Compare source and destination SHA-256.
- Confirm exact size.
- Confirm no unexpected extra files.
- Confirm completion is not reported before verification/finalization.

## 5. Performance measurements

Record:
- Throughput by file size and platform pair
- Peak memory usage
- CPU usage
- Time to discover devices
- Connection and handshake latency
- Time to first byte
- Transfer cancellation latency
- Recovery behavior after interruption

Do not set hard performance targets until baseline prototypes have been measured.

## 6. Scenario coverage (T-012, 2026-12-22)

Where each scenario in §3 is tested. "Device" means checked by hand on real hardware; the results
are in `tests/interoperability/MATRIX.md`.

| Scenario                                    | Covered by                                                                       |
| ------------------------------------------- | -------------------------------------------------------------------------------- |
| Small, large, many small files              | `loopback.rs`, `memory.rs`, `many_small_files_arrive_intact`; device: 4 GiB each way |
| Folder with nested directories              | `folders.rs` (subfolders, links skipped, empty refused, phone-style names)       |
| Unicode and long filenames                  | `transfers_small_empty_and_unicode_files`, `many_small_files_arrive_intact`      |
| Duplicate destination filenames             | `existing_files_are_never_overwritten`; device: renamed to `name (1).ext`        |
| Empty file                                  | `transfers_small_empty_and_unicode_files`                                        |
| File modified during send                   | `same_size_edit_*_is_source_changed`                                             |
| Network drop and reconnect                  | `sender_vanishing_mid_file_leaves_nothing`; device: Wi-Fi off mid-transfer. No resume (by design) |
| Sender cancellation                         | `sender_cancellation_cleans_up_receiver`                                         |
| Receiver rejection                          | `rejection_transfers_nothing`; device                                            |
| Receiver app backgrounded or suspended      | Device only (Android): fails clearly, no partial file                            |
| Insufficient storage                        | `offer_larger_than_free_space_*`; Linux: pre-check and disk full mid-write       |
| Permission denied                           | `unwritable_destination_is_permission_denied`                                    |
| Unsupported protocol version                | `unsupported_protocol_version_is_reported*`                                      |
| Malformed or oversized manifest             | protocol fixtures, `manifest_*_limit_*`, `mutation_fuzz.rs`                      |
| Invalid relative path and traversal         | `crates/protocol/src/path.rs`, `random_relative_paths_*`                         |
| Unknown and trusted sender flows            | `crates/core/tests/mock_adapter.rs`; device: unpaired and paired                 |
| Discovery unavailable; manual fallback      | Device: phones on different Wi-Fi bands paired and sent by address               |

Not covered: Windows and iOS (not tested or not built), Android 9 and older, CPU and latency
measurements (`tests/performance/README.md`).
