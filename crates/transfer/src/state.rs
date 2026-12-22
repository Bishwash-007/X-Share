//! Typed transfer lifecycle (`docs/TRANSFER_STATE_MACHINE.md`).
//!
//! The transition table is the single authority on which state changes are
//! legal. v1 rules (decided in T-006):
//! - Any non-terminal state may move to `Cancelled` or `Failed`.
//! - Terminal states never change.
//! - `Interrupted` is reserved for the future resume contract: no v1
//!   transition reaches it. A lost connection is `Failed(CONNECTION_LOST)`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Which side of a transfer this device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    /// Outgoing.
    Send,
    /// Incoming.
    Receive,
}

/// Lifecycle state of one transfer (serialized camelCase, e.g. `awaitingUser`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferState {
    // --- outgoing ---
    /// Created, nothing done yet.
    Draft,
    /// Validating sources and building the manifest.
    Preparing,
    /// Opening the secure connection.
    Connecting,
    /// Handshake and identity binding.
    Negotiating,
    /// Request sent; waiting for the receiver's decision.
    AwaitingReceiver,
    // --- shared ---
    /// The receiver accepted.
    Accepted,
    // --- outgoing ---
    /// Streaming file data.
    Transferring,
    /// Sender: all bytes sent, waiting for the receiver's confirmation.
    /// Receiver: checking the last file's integrity.
    Verifying,
    // --- incoming ---
    /// A request arrived and is being validated.
    RequestReceived,
    /// Waiting for the local user's decision.
    AwaitingUser,
    /// Accepted; getting the destination ready.
    PreparingStorage,
    /// Receiving file data (each file is verified as it ends).
    Receiving,
    /// Moving verified files to their final names.
    Finalizing,
    // --- reserved ---
    /// Reserved for resume (not reachable in v1).
    Interrupted,
    // --- terminal ---
    /// Verified and finalized (receiver) / confirmed by the receiver (sender).
    Completed,
    /// Declined by the receiver or by policy.
    Rejected,
    /// The request was not answered in time.
    Expired,
    /// Cancelled by either side.
    Cancelled,
    /// Failed; see the snapshot's error.
    Failed,
}

impl TransferState {
    /// Whether the state is final.
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Rejected | Self::Expired | Self::Cancelled | Self::Failed
        )
    }

    /// The state a transfer starts in.
    pub const fn initial(direction: Direction) -> Self {
        match direction {
            Direction::Send => Self::Draft,
            Direction::Receive => Self::RequestReceived,
        }
    }
}

impl fmt::Display for TransferState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// An attempted transition that the table forbids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("illegal {direction:?} transition {from} -> {to}")]
pub struct IllegalTransition {
    /// Direction of the transfer.
    pub direction: Direction,
    /// Current state.
    pub from: TransferState,
    /// Requested state.
    pub to: TransferState,
}

/// Whether `from -> to` is legal for `direction`.
pub const fn can_transition(direction: Direction, from: TransferState, to: TransferState) -> bool {
    use TransferState::*;
    if from.is_terminal() {
        return false;
    }
    if matches!(to, Cancelled | Failed) {
        return true;
    }
    match direction {
        Direction::Send => matches!(
            (from, to),
            (Draft, Preparing)
                | (Preparing, Connecting)
                | (Connecting, Negotiating)
                | (Negotiating, AwaitingReceiver)
                | (AwaitingReceiver, Accepted | Rejected | Expired)
                | (Accepted, Transferring)
                | (Transferring, Verifying)
                | (Verifying, Completed)
        ),
        Direction::Receive => matches!(
            (from, to),
            (RequestReceived, AwaitingUser | Rejected)
                | (AwaitingUser, Accepted | Rejected | Expired)
                | (Accepted, PreparingStorage)
                | (PreparingStorage, Receiving)
                | (Receiving, Verifying)
                | (Verifying, Finalizing)
                | (Finalizing, Completed)
        ),
    }
}

/// Validates a transition.
pub fn check_transition(
    direction: Direction,
    from: TransferState,
    to: TransferState,
) -> Result<(), IllegalTransition> {
    if can_transition(direction, from, to) {
        Ok(())
    } else {
        Err(IllegalTransition {
            direction,
            from,
            to,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Direction::*;
    use super::TransferState::*;
    use super::*;

    const ALL: [TransferState; 19] = [
        Draft,
        Preparing,
        Connecting,
        Negotiating,
        AwaitingReceiver,
        Accepted,
        Transferring,
        Verifying,
        RequestReceived,
        AwaitingUser,
        PreparingStorage,
        Receiving,
        Finalizing,
        Interrupted,
        Completed,
        Rejected,
        Expired,
        Cancelled,
        Failed,
    ];

    fn walk(direction: Direction, path: &[TransferState]) {
        for pair in path.windows(2) {
            assert!(
                can_transition(direction, pair[0], pair[1]),
                "{direction:?}: {} -> {} should be legal",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn happy_paths_are_legal() {
        walk(
            Send,
            &[
                Draft,
                Preparing,
                Connecting,
                Negotiating,
                AwaitingReceiver,
                Accepted,
                Transferring,
                Verifying,
                Completed,
            ],
        );
        walk(
            Receive,
            &[
                RequestReceived,
                AwaitingUser,
                Accepted,
                PreparingStorage,
                Receiving,
                Verifying,
                Finalizing,
                Completed,
            ],
        );
        walk(Send, &[Negotiating, AwaitingReceiver, Rejected]);
        walk(Send, &[Negotiating, AwaitingReceiver, Expired]);
        walk(Receive, &[RequestReceived, Rejected]);
        walk(Receive, &[RequestReceived, AwaitingUser, Expired]);
    }

    #[test]
    fn terminal_states_are_final() {
        for dir in [Send, Receive] {
            for from in ALL.into_iter().filter(|s| s.is_terminal()) {
                for to in ALL {
                    assert!(!can_transition(dir, from, to), "{dir:?} {from} -> {to}");
                }
            }
        }
    }

    #[test]
    fn every_active_state_can_cancel_or_fail() {
        for dir in [Send, Receive] {
            for from in ALL.into_iter().filter(|s| !s.is_terminal()) {
                assert!(can_transition(dir, from, Cancelled));
                assert!(can_transition(dir, from, Failed));
            }
        }
    }

    #[test]
    fn illegal_transitions_are_rejected() {
        let illegal = [
            (Send, Draft, Transferring),            // skipping consent
            (Send, Negotiating, Transferring),      // data before acceptance
            (Send, AwaitingReceiver, Transferring), // data before acceptance
            (Send, Transferring, Completed),        // success before confirmation
            (Send, Draft, AwaitingUser),            // wrong direction
            (Receive, RequestReceived, Receiving),  // data before consent
            (Receive, AwaitingUser, Receiving),     // data before consent
            (Receive, Receiving, Completed),        // completion before finalization
            (Receive, Verifying, Completed),        // completion before finalization
            (Receive, RequestReceived, Expired),    // expiry only while awaiting the user
            (Send, Transferring, Interrupted),      // resume not specified (v1)
            (Receive, Receiving, Interrupted),
            (Send, Accepted, Draft), // no going back
        ];
        for (dir, from, to) in illegal {
            assert_eq!(
                check_transition(dir, from, to),
                Err(IllegalTransition {
                    direction: dir,
                    from,
                    to
                })
            );
        }
        // Nothing reaches the reserved Interrupted state in v1.
        for dir in [Send, Receive] {
            for from in ALL {
                assert!(!can_transition(dir, from, Interrupted));
            }
        }
    }
}
