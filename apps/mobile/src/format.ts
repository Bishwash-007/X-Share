import type { DeviceSummary, Platform, TransferSnapshot, TransferState } from "@xshare/types";

export function bytes(n: number | null | undefined): string {
  if (n == null) return "size unknown";
  if (n < 1000) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1000;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
}

const PLATFORMS: Record<Platform, string> = {
  macos: "Mac",
  windows: "Windows PC",
  linux: "Linux computer",
  android: "Android phone",
  ios: "iPhone or iPad",
  unknown: "Device",
};

export function platformName(p: Platform): string {
  return PLATFORMS[p];
}

export function deviceName(d: Pick<DeviceSummary, "displayName" | "platform">): string {
  return d.displayName.trim() || platformName(d.platform);
}

const STATES: Partial<Record<TransferState, string>> = {
  preparing: "Preparing",
  connecting: "Connecting",
  negotiating: "Connecting",
  awaitingReceiver: "Waiting for them to accept",
  accepted: "Starting",
  transferring: "Sending",
  verifying: "Checking",
  requestReceived: "Incoming",
  awaitingUser: "Waiting for you",
  preparingStorage: "Starting",
  receiving: "Receiving",
  finalizing: "Checking",
  completed: "Done",
  rejected: "Declined",
  expired: "Not answered in time",
  cancelled: "Cancelled",
  failed: "Failed",
};

export function stateLabel(t: TransferSnapshot): string {
  if (t.state === "completed") return t.direction === "send" ? "Sent" : "Received";
  return STATES[t.state] ?? t.state;
}

/** Plain-language reason for an unsuccessful transfer. */
export function failureText(t: TransferSnapshot, wasBackgrounded = false): string | null {
  const e = t.error;
  if (!e) return null;
  if (wasBackgrounded && (e.code === "CONNECTION_LOST" || e.code === "TIMEOUT")) {
    return "XShare was in the background, so Android paused it. Keep XShare open until transfers finish, then send again.";
  }
  switch (e.code) {
    case "REJECTED_BY_RECEIVER":
      return t.direction === "receive" ? "You declined it." : "They declined.";
    case "CONNECTION_LOST":
    case "TIMEOUT":
      return "The connection dropped. Send again when both devices are on the same Wi-Fi.";
    case "CANCELLED":
      return e.fromPeer ? "They cancelled it." : "You cancelled it.";
    case "INSUFFICIENT_SPACE":
      return "Not enough space on the receiving device.";
    case "PERMISSION_DENIED":
      return "XShare could not write the file on the receiving device.";
    case "UNSUPPORTED_VERSION":
      return "The other device has a different version of XShare. Update both, then send again.";
    case "PAIRING_REQUIRED":
      return "They only accept files from paired devices. Pair first.";
    case "SOURCE_CHANGED":
      return "A file changed or could not be read while sending.";
    case "INTEGRITY_MISMATCH":
      return "A file arrived damaged and was discarded. Send again.";
    case "REQUEST_EXPIRED":
      return "They did not answer in time.";
    case "PATH_UNSAFE":
      return "A file name cannot be used on the other device.";
    case "AUTHENTICATION_FAILED":
      return "This device's key did not match. Nothing was sent.";
    default:
      return "Something went wrong. Send again.";
  }
}

export function percent(t: TransferSnapshot): number {
  return t.totalBytes > 0 ? Math.min(1, t.completedBytes / t.totalBytes) : 0;
}

/** "2.1 MB/s", or null before the speed is known. */
export function speedText(t: TransferSnapshot): string | null {
  return t.bytesPerSecond && t.bytesPerSecond > 0 ? `${bytes(t.bytesPerSecond)}/s` : null;
}

/** "about 40 s left", "about 3 min left", or null when it can't be told. */
export function timeLeftText(t: TransferSnapshot): string | null {
  if (!t.bytesPerSecond || t.bytesPerSecond <= 0) return null;
  const s = Math.max(0, (t.totalBytes - t.completedBytes) / t.bytesPerSecond);
  if (s < 1) return null;
  if (s < 60) return `about ${Math.ceil(s)} s left`;
  if (s < 3600) return `about ${Math.ceil(s / 60)} min left`;
  return `about ${Math.round(s / 360) / 10} h left`;
}

/** Days between a time and today: 0 today, 1 yesterday. */
export function daysAgo(ms: number, now = new Date()): number {
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  return Math.round((day(now) - day(new Date(ms))) / 86_400_000);
}

/** "14:05" today and yesterday (their group says the day), "3 Dec" before. */
export function whenShort(ms: number): string {
  const at = new Date(ms);
  return daysAgo(ms) <= 1
    ? at.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })
    : at.toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

/** "today 14:05", "yesterday 09:12" or "3 Dec", for lists without day groups. */
export function whenText(ms: number): string {
  const days = daysAgo(ms);
  if (days === 0) return `today ${whenShort(ms)}`;
  if (days === 1) return `yesterday ${whenShort(ms)}`;
  return whenShort(ms);
}
