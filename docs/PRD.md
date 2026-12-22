# Product Requirements Document

**Product:** XShare (working title)  
**Status:** Draft  
**Platforms:** macOS, Windows, Linux, Android, iOS  
**Product category:** Local-first peer-to-peer file sharing

## 1. Product summary

XShare lets people discover nearby devices and send files directly between them over a local network, without accounts or mandatory cloud storage.

## 2. Problem

Moving files between different operating systems is often awkward: cables, messaging apps, cloud uploads, incompatible sharing tools, or platform-specific ecosystems create friction.

## 3. Goals

- Send files between any supported platform pair.
- Make device discovery and sending understandable with minimal setup.
- Transfer large files without loading them entirely into memory.
- Protect transfers with encryption and receiver consent.
- Provide clear progress, completion, cancellation, and failure states.
- Build a maintainable shared transfer engine and protocol.

## 4. Non-goals for MVP

- Internet-wide remote transfer
- Cloud storage or account system
- Public share links
- Automatic acceptance from unknown devices
- Clipboard synchronization
- Media transcoding or file conversion
- Guaranteed background transfer on mobile when the OS suspends the app

## 5. Primary user journeys

### Send
1. User opens XShare and grants required local-network permissions.
2. App discovers available devices or allows manual connection.
3. User selects files/folders and a destination device.
4. Receiver sees sender identity, file names, count, and total size.
5. Receiver accepts or rejects.
6. Transfer starts over an authenticated encrypted connection.
7. Sender and receiver see progress and final status.

### Receive
1. Receiver app is available on the network.
2. Incoming request appears with sender and file metadata.
3. User accepts or rejects.
4. Accepted files are written to a safe destination.
5. Receiver verifies integrity and reports completion.

### Recovery
1. A transfer is interrupted.
2. App reports interruption and preserves safe temporary state when possible.
3. User can retry or resume if the protocol and persisted state support it.
4. Receiver verifies completed chunks before continuing.

## 6. Functional requirements

### Device discovery
- Discover compatible devices on the same LAN using mDNS/DNS-SD.
- Display device name, platform, protocol compatibility, and availability.
- Refresh discovery.
- Support QR/manual connection fallback.
- Do not treat discovery as proof of trust.

### Sending
- Select one or multiple files.
- Support desktop drag-and-drop.
- Integrate Android share intents and iOS share sheet where practical.
- Display file metadata before sending.
- Support folder transfer through a manifest of relative paths.
- Stream data with bounded memory usage.

### Receiving
- Require consent for unknown devices.
- Show sender, file names, file count, and total size.
- Allow user to choose a destination where platform APIs permit.
- Prevent path traversal and unsafe overwrites.
- Write to temporary files and finalize only after validation.
- Verify integrity.

### Transfer management
- Show progress, speed, and estimated remaining time when measurable.
- Cancel transfers.
- Queue multiple transfers.
- Report success, failure, and interruption.
- Support retry; resume is a planned capability and must be specified before implementation.

### Settings
- Device display name
- Desktop receive directory / mobile storage behavior
- Theme
- Discovery and connection preferences
- Trusted-device management
- Privacy and diagnostics controls

## 7. Quality requirements

- No whole-file buffering for large transfers.
- Encryption in transit.
- Clear permission and connection failure messages.
- Stable protocol versioning.
- Avoid silent data loss; partial files must be clearly identified and safely handled.
- Support accessibility basics and localization-ready UI.
- Collect no telemetry by default unless explicitly designed and disclosed.

## 8. MVP acceptance criteria

- Each of the five platforms can send to and receive from every other supported platform in the supported LAN configuration.
- Receiver approval works for unknown devices.
- Transfer progress and cancellation work.
- Received files match source content according to integrity verification.
- Disconnects and low-storage conditions produce understandable errors.
- No cloud account or cloud upload is required for LAN transfers.

## 9. Open questions

- Final product name and branding
- Exact minimum OS versions
- Whether desktop apps run a receiver service while minimized
- Mobile background-transfer behavior and limits
- Resume semantics and persistence format
- QR pairing format and trust model
- Whether optional relay is ever included
