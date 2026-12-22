# tests/security

Hostile-input tests live next to the code they test, so they run with `cargo test --workspace`.
This folder indexes them.

| Area                                  | Where                                                                                         |
| ------------------------------------- | --------------------------------------------------------------------------------------------- |
| Malformed and oversized messages      | `crates/protocol/tests/` (fixtures), `crates/protocol/src/frame.rs`                           |
| Mutation fuzzing of protocol messages | `crates/protocol/tests/mutation_fuzz.rs`                                                      |
| Path traversal and unsafe names       | `crates/protocol/src/path.rs`, `mutation_fuzz.rs` (`random_relative_paths_*`)                 |
| Spoofed or hostile discovery records  | `crates/discovery/src/record.rs`, `crates/discovery/tests/record_fuzz.rs`                     |
| Hostile peers mid-transfer            | `crates/transfer/tests/hostile_peers.rs`                                                      |
| Identity change at a known address    | `crates/core/tests/mock_adapter.rs` (`a_different_key_at_a_known_address_is_refused`)         |
| HELLO claiming another identity       | `crates/transfer/tests/identity.rs`                                                           |
| TLS without a client certificate      | `crates/transport/src/tls.rs` (`client_without_certificate_is_rejected`)                      |
| Never overwriting existing files      | `crates/transfer/tests/loopback.rs` (`existing_files_are_never_overwritten`)                  |
| Resource limits (busy, entry counts)  | `crates/transfer/tests/lifecycle.rs`, `crates/protocol/tests/messages.rs`, `hostile_peers.rs` |
| Unsupported protocol version          | `hostile_peers.rs` (`unsupported_protocol_version_is_reported*`)                              |
| Full disk and unwritable folders      | `hostile_peers.rs` (`offer_larger_than_free_space_*`, `unwritable_destination_*`)             |

## Fuzzing longer

The fuzz tests run a short pass by default. For a longer run, set the iteration count and a seed:

```sh
XSHARE_FUZZ_ITERS=300000 XSHARE_FUZZ_SEED=7 \
  cargo test --release -p xshare-protocol --test mutation_fuzz
XSHARE_FUZZ_ITERS=300000 XSHARE_FUZZ_SEED=7 \
  cargo test --release -p xshare-discovery --test record_fuzz
```

T-012 ran five seeds × 300,000 cases for each, about 1.5 million protocol cases and 1.5 million
discovery records, with no failures. A failing case prints its seed so it can be replayed.
