import type { CoreError, DeviceSummary, TransferSnapshot, TrustState } from "@xshare/types";

/** Decimal units, like Finder and Explorer's defaults. */
export function formatBytes(n: number): string {
  if (n < 1000) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n;
  let u = -1;
  while (v >= 1000 && u < units.length - 1) {
    v /= 1000;
    u += 1;
  }
  return `${v >= 100 ? Math.round(v) : v.toFixed(1)} ${units[u]}`;
}

export function percent(t: TransferSnapshot): number {
  if (t.totalBytes === 0) return t.state === "completed" ? 100 : 0;
  return Math.min(100, Math.floor((t.completedBytes / t.totalBytes) * 100));
}

export function fileSummary(files: { name: string }[]): string {
  const first = files[0];
  if (!first) return "No files";
  if (files.length === 1) return first.name;
  return `${first.name} and ${files.length - 1} more`;
}

export function deviceName(d: DeviceSummary | null | undefined): string {
  return d?.displayName || "Unknown device";
}

export function trustLabel(trust: TrustState): string {
  switch (trust) {
    case "trusted":
      return "Paired";
    case "blocked":
      return "Blocked";
    case "pairing":
      return "Pairing";
    case "unknown":
      return "Not paired";
  }
}

/** What a transfer is doing, in the user's words. */
export function stateLabel(t: TransferSnapshot): string {
  const sending = t.direction === "send";
  switch (t.state) {
    case "draft":
    case "preparing":
      return "Preparing";
    case "connecting":
    case "negotiating":
      return "Connecting";
    case "awaitingReceiver":
      return "Waiting for them to accept";
    case "requestReceived":
    case "awaitingUser":
      return "Waiting for your answer";
    case "accepted":
    case "preparingStorage":
      return "Starting";
    case "transferring":
    case "receiving":
      return `${sending ? "Sending" : "Receiving"} ${percent(t)}%`;
    case "verifying":
      return sending ? "Waiting for confirmation" : "Checking files";
    case "finalizing":
      return "Saving";
    case "interrupted":
      return "Interrupted";
    case "completed":
      return sending ? "Sent" : "Saved";
    case "rejected":
      return t.error?.code === "PAIRING_REQUIRED"
        ? "They only accept paired devices"
        : sending
          ? "Declined"
          : "You declined";
    case "expired":
      return sending ? "No answer in time" : "Expired without an answer";
    case "cancelled":
      return t.error?.fromPeer ? "Cancelled by the other device" : "Cancelled";
    case "failed":
      return `Failed: ${failureText(t.error?.code)}`;
  }
}

function failureText(code: string | undefined): string {
  switch (code) {
    case "CONNECTION_LOST":
    case "TIMEOUT":
      return "the connection was lost";
    case "AUTHENTICATION_FAILED":
      return "the device's key didn't match";
    case "INTEGRITY_MISMATCH":
      return "the file arrived damaged and was deleted";
    case "INSUFFICIENT_SPACE":
      return "not enough disk space";
    case "PERMISSION_DENIED":
      return "no permission to write there";
    case "SOURCE_CHANGED":
      return "the file changed while sending";
    case "PATH_UNSAFE":
      return "unsafe file name";
    case "UNSUPPORTED_VERSION":
      return "the other device has a different XShare version; update both";
    default:
      return "something went wrong";
  }
}

/** A command error as a sentence that says what to do. */
export function errorText(e: CoreError): string {
  switch (e.code) {
    case "DEVICE_UNAVAILABLE":
      return "That device isn't reachable. Check that it's on the same network and visible.";
    case "CONNECTION_FAILED":
      return "Couldn't connect. Check the address and that the other device is visible.";
    case "AUTHENTICATION_FAILED":
      return "The device at that address has a different key than expected. Don't send anything to it.";
    case "PAIRING_REQUIRED":
      return "Pair with this device first, or confirm sending without pairing.";
    case "STORAGE_UNAVAILABLE":
      return "That folder can't be used. Choose another folder.";
    case "UNSUPPORTED_PLATFORM_FEATURE":
      return e.message.includes("folder")
        ? "Folders can't be sent yet. Choose files instead."
        : e.message;
    case "RESOURCE_LIMIT":
      return "Too many transfers at once. Wait for one to finish.";
    case "INVALID_INPUT":
      return (
        e.message.charAt(0).toUpperCase() +
        e.message.slice(1) +
        (/[.!?]$/.test(e.message) ? "" : ".")
      );
    default:
      return e.message;
  }
}

/** "42% · 12 MB of 30 MB · 2.1 MB/s · about 9 s left", leaving out what isn't known yet. */
export function progressText(t: TransferSnapshot): string {
  const parts = [
    `${percent(t)}%`,
    `${formatBytes(t.completedBytes)} of ${formatBytes(t.totalBytes)}`,
  ];
  const bps = t.bytesPerSecond;
  if (bps && bps > 0) {
    parts.push(`${formatBytes(bps)}/s`);
    const s = (t.totalBytes - t.completedBytes) / bps;
    if (s >= 1) {
      parts.push(
        s < 60
          ? `about ${Math.ceil(s)} s left`
          : s < 3600
            ? `about ${Math.ceil(s / 60)} min left`
            : `about ${Math.round(s / 360) / 10} h left`,
      );
    }
  }
  return parts.join(" · ");
}
