/**
 * Desktop platform adapter boundary.
 *
 * This folder is the ONLY place in the desktop frontend allowed to import
 * `@tauri-apps/*` (enforced by ESLint). UI components receive an
 * `XShareBridge` and never talk to Tauri, sockets, or the protocol directly.
 */
export type { XShareBridge, FileDrop } from "./bridge";
export { toCoreError } from "./bridge";
export type { AppSnapshot, FileInfo, Settings } from "./types";
