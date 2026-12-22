import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { CoreEvent, DeviceSummary, TransferSnapshot } from "@xshare/types";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AppSnapshot, FileDrop, XShareBridge } from "../platform";
import { glyphCells } from "./Glyph";
import { applyEvent, needsResync } from "./store";
import { XShareApp } from "./XShareApp";

const ALICE = "a1".repeat(32);
const BOB = "b2".repeat(32);

function device(over: Partial<DeviceSummary> = {}): DeviceSummary {
  return {
    id: BOB,
    fingerprint: "b2b2-b2b2-b2b2-b2b2",
    displayName: "Bob's laptop",
    platform: "windows",
    endpoint: { addresses: ["192.168.1.20:47800"], source: "discovered" },
    protocolVersions: [1],
    trust: "unknown",
    lastSeenMs: 0,
    ...over,
  };
}

function transfer(over: Partial<TransferSnapshot> = {}): TransferSnapshot {
  return {
    id: "t-1",
    direction: "receive",
    peer: device(),
    state: "awaitingUser",
    files: [{ name: "holiday.jpg", size: 2_400_000 }],
    totalBytes: 2_400_000,
    completedBytes: 0,
    filesTotal: 1,
    filesCompleted: 0,
    bytesPerSecond: null,
    error: null,
    ...over,
  };
}

function snapshot(over: Partial<AppSnapshot> = {}): AppSnapshot {
  return {
    profile: "default",
    local: {
      id: ALICE,
      fingerprint: "a1a1-a1a1-a1a1-a1a1",
      displayName: "Alice's Mac",
      platform: "macos",
    },
    settings: {
      displayName: "Alice's Mac",
      receiveDir: "/Users/alice/Downloads",
      visible: true,
      incomingPolicy: "askEveryone",
    },
    receiving: { address: "0.0.0.0:47800", port: 47800, announced: true },
    discovering: true,
    devices: [device()],
    transfers: [],
    pendingPairings: [],
    ...over,
  };
}

const ADD_CODE = `xshare://add?v=1&id=${"a".repeat(64)}&a=192.168.1.65:47800&n=Alice`;

function mockBridge(snap: AppSnapshot) {
  let emit: (e: CoreEvent) => void = () => {};
  let drop: (d: FileDrop) => void = () => {};
  const bridge = {
    getSnapshot: vi.fn(async () => snap),
    setVisible: vi.fn(async () => null),
    refreshDiscovery: vi.fn(async () => {}),
    updateSettings: vi.fn(async () => snap),
    describeFiles: vi.fn(async (paths: string[]) =>
      paths.map((p) => ({
        path: p,
        name: p.split("/").pop() ?? p,
        size: 1200,
        isDir: p.endsWith("/"),
      })),
    ),
    sendFiles: vi.fn(async () => "t-new"),
    retryTransfer: vi.fn(async () => "t-retry"),
    acceptTransfer: vi.fn(async () => {}),
    rejectTransfer: vi.fn(async () => {}),
    cancelTransfer: vi.fn(async () => {}),
    connectManual: vi.fn(async () => device()),
    beginPairing: vi.fn(async () => ({
      deviceId: BOB,
      fingerprint: "b2b2-b2b2-b2b2-b2b2",
      displayName: "Bob's laptop",
      code: "694230",
      incoming: false,
    })),
    confirmPairing: vi.fn(async () => ({ type: "declined" as const, byPeer: false })),
    forgetDevice: vi.fn(async () => {}),
    blockDevice: vi.fn(async () => {}),
    myAddCode: vi.fn(async () => ADD_CODE),
    connectFromCode: vi.fn(async () => device()),
    clearHistory: vi.fn(async () => {}),
    forgetHistory: vi.fn(async () => {}),
    openTransferFile: vi.fn(async () => {}),
    showTransferFile: vi.fn(async () => {}),
    pickFiles: vi.fn(async () => ["/Users/alice/report.pdf"]),
    pickFolder: vi.fn(async () => null),
    pickFolderToSend: vi.fn(async () => "/Users/alice/Trip/"),
    showFolder: vi.fn(async () => {}),
    onCoreEvent: vi.fn(async (h: (e: CoreEvent) => void) => {
      emit = h;
      return () => {};
    }),
    onResync: vi.fn(async () => () => {}),
    onFileDrop: vi.fn(async (h: (d: FileDrop) => void) => {
      drop = h;
      return () => {};
    }),
  } satisfies XShareBridge;
  return {
    bridge,
    emit: (e: CoreEvent) => act(() => emit(e)),
    drop: (d: FileDrop) => act(() => drop(d)),
  };
}

afterEach(cleanup);

describe("XShare desktop UI", () => {
  it("shows this device and nearby devices with their trust in words", async () => {
    const { bridge } = mockBridge(snapshot());
    render(<XShareApp bridge={bridge} />);
    expect(await screen.findByText("Alice's Mac")).toBeTruthy();
    expect(screen.getByText("Bob's laptop")).toBeTruthy();
    expect(screen.getByText("Not paired")).toBeTruthy();
    expect(screen.getByText(/Visible to nearby devices/)).toBeTruthy();
  });

  it("asks before saving an incoming transfer and accepts into the default folder", async () => {
    const user = userEvent.setup();
    const { bridge } = mockBridge(snapshot({ transfers: [transfer()] }));
    render(<XShareApp bridge={bridge} />);
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Bob's laptop wants to send you a file")).toBeTruthy();
    expect(within(dialog).getByText("holiday.jpg")).toBeTruthy();
    expect(within(dialog).getByText(/isn't paired/)).toBeTruthy();
    expect(within(dialog).getByText("/Users/alice/Downloads")).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Save files" }));
    expect(bridge.acceptTransfer).toHaveBeenCalledWith("t-1", null);
  });

  it("declines an incoming transfer", async () => {
    const user = userEvent.setup();
    const { bridge } = mockBridge(snapshot({ transfers: [transfer()] }));
    render(<XShareApp bridge={bridge} />);
    await user.click(await screen.findByRole("button", { name: "Decline" }));
    expect(bridge.rejectTransfer).toHaveBeenCalledWith("t-1");
  });

  it("requires explicit confirmation to send to an unpaired device", async () => {
    const user = userEvent.setup();
    const { bridge } = mockBridge(snapshot());
    render(<XShareApp bridge={bridge} />);
    await user.click(await screen.findByRole("button", { name: /Bob's laptop/ }));
    await user.click(screen.getByRole("button", { name: "Choose files…" }));
    expect(await screen.findByText("report.pdf")).toBeTruthy();
    const send = screen.getByRole("button", { name: /Send 1 file/ });
    expect((send as HTMLButtonElement).disabled).toBe(true);
    await user.click(screen.getByLabelText("Send to Bob's laptop without pairing"));
    await user.click(send);
    expect(bridge.sendFiles).toHaveBeenCalledWith(BOB, ["/Users/alice/report.pdf"], true);
  });

  it("sends dropped files and folders together", async () => {
    const user = userEvent.setup();
    const { bridge, drop } = mockBridge(snapshot({ devices: [device({ trust: "trusted" })] }));
    render(<XShareApp bridge={bridge} />);
    await user.click(await screen.findByRole("button", { name: /Bob's laptop/ }));
    await drop({ kind: "drop", paths: ["/tmp/a.txt", "/tmp/folder/"] });
    expect(await screen.findByText("a.txt")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: /Send 1 file and 1 folder/ }));
    expect(bridge.sendFiles).toHaveBeenCalledWith(BOB, ["/tmp/a.txt", "/tmp/folder/"], false);
  });

  it("chooses a folder to send", async () => {
    const user = userEvent.setup();
    const { bridge } = mockBridge(snapshot({ devices: [device({ trust: "trusted" })] }));
    render(<XShareApp bridge={bridge} />);
    await user.click(await screen.findByRole("button", { name: /Bob's laptop/ }));
    await user.click(screen.getByRole("button", { name: "Choose folder…" }));
    await user.click(await screen.findByRole("button", { name: /Send 1 folder/ }));
    expect(bridge.sendFiles).toHaveBeenCalledWith(BOB, ["/Users/alice/Trip/"], false);
  });

  it("shows the pairing code for an incoming pairing and sends the answer", async () => {
    const user = userEvent.setup();
    const { bridge, emit } = mockBridge(snapshot());
    render(<XShareApp bridge={bridge} />);
    await screen.findByText("Alice's Mac");
    await emit({
      type: "pairingRequested",
      deviceId: BOB,
      fingerprint: "b2b2-b2b2-b2b2-b2b2",
      displayName: "Bob's laptop",
      code: "694230",
      incoming: true,
    });
    expect(screen.getByText("694 230")).toBeTruthy();
    expect(screen.getByText("Bob's laptop wants to pair")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "They don't match" }));
    expect(bridge.confirmPairing).toHaveBeenCalledWith(BOB, false);
  });

  it("never keeps a code from a pairing attempt that already ended", async () => {
    const old = {
      deviceId: BOB,
      fingerprint: "b2b2-b2b2-b2b2-b2b2",
      displayName: "Bob's laptop",
      code: "037036",
      incoming: true,
    };
    const { bridge, emit } = mockBridge(snapshot());
    render(<XShareApp bridge={bridge} />);
    await screen.findByText("Alice's Mac");
    await emit({ type: "pairingRequested", ...old });
    expect(screen.getByText("037 036")).toBeTruthy();

    // That attempt ended and a new one started, but its events were missed:
    // the next snapshot is the truth.
    bridge.getSnapshot.mockResolvedValue(
      snapshot({ pendingPairings: [{ ...old, code: "881605" }] }),
    );
    await emit({ type: "pairingCompleted", deviceId: "c3".repeat(32), result: null, error: null });
    expect(await screen.findByText("881 605")).toBeTruthy();
    expect(screen.queryByText("037 036")).toBeNull();

    // No pairing left: the dialog closes instead of showing a dead code.
    bridge.getSnapshot.mockResolvedValue(snapshot());
    await emit({ type: "pairingCompleted", deviceId: "c3".repeat(32), result: null, error: null });
    await waitFor(() => expect(screen.queryByText("881 605")).toBeNull());
  });

  it("opens a pairing that is waiting when the app loads", async () => {
    const waiting = {
      deviceId: BOB,
      fingerprint: "b2b2-b2b2-b2b2-b2b2",
      displayName: "Bob's laptop",
      code: "167502",
      incoming: true,
    };
    const { bridge } = mockBridge(snapshot({ pendingPairings: [waiting] }));
    render(<XShareApp bridge={bridge} />);
    expect(await screen.findByText("167 502")).toBeTruthy();
  });

  it("follows progress events and offers retry after a failure", async () => {
    const user = userEvent.setup();
    const sending = transfer({
      id: "t-2",
      direction: "send",
      state: "transferring",
      peer: device({ trust: "trusted" }),
    });
    const { bridge, emit } = mockBridge(snapshot({ transfers: [sending] }));
    render(<XShareApp bridge={bridge} />);
    expect(await screen.findByText("Sending 0%")).toBeTruthy();
    await emit({
      type: "transferProgress",
      transferId: "t-2",
      completedBytes: 1_200_000,
      totalBytes: 2_400_000,
      filesCompleted: 0,
      filesTotal: 1,
    });
    expect(screen.getByText("Sending 50%")).toBeTruthy();
    // A transfer that ends makes the app re-read state, as the core would answer.
    const error = { code: "CONNECTION_LOST", fromPeer: false, retryable: true, message: "x" };
    bridge.getSnapshot.mockResolvedValue(
      snapshot({ transfers: [{ ...sending, state: "failed", error, endedAtMs: 2_000 }] }),
    );
    await emit({
      type: "transferStateChanged",
      transferId: "t-2",
      from: "transferring",
      to: "failed",
      error: { code: "CONNECTION_LOST", fromPeer: false, retryable: true, message: "x" },
    });
    expect(await screen.findByText("Failed: the connection was lost")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Send again" }));
    expect(bridge.retryTransfer).toHaveBeenCalledWith("t-2");
  });

  it("turns command errors into instructions", async () => {
    const user = userEvent.setup();
    const { bridge } = mockBridge(snapshot());
    bridge.connectManual.mockRejectedValueOnce({ code: "CONNECTION_FAILED", message: "refused" });
    render(<XShareApp bridge={bridge} />);
    await user.click(await screen.findByRole("button", { name: "Add by address" }));
    await user.type(screen.getByLabelText("Address shown on the other device"), "10.0.0.9:47800");
    await user.click(screen.getByRole("button", { name: "Add device" }));
    expect(await screen.findByRole("alert")).toHaveProperty(
      "textContent",
      expect.stringContaining("Couldn't connect. Check the address"),
    );
  });
});

describe("icons", () => {
  it("gives every button a name people and screen readers can use", async () => {
    const { bridge } = mockBridge(
      snapshot({ transfers: [transfer({ state: "completed", completedBytes: 2_400_000 })] }),
    );
    render(<XShareApp bridge={bridge} />);
    await screen.findByText("Alice's Mac");
    for (const button of screen.getAllByRole("button")) {
      expect(button.textContent?.trim() || button.getAttribute("aria-label")).toBeTruthy();
    }
  });

  it("shows a device-type icon beside the key glyph", async () => {
    const { bridge } = mockBridge(snapshot({ devices: [device({ platform: "android" })] }));
    const { container } = render(<XShareApp bridge={bridge} />);
    await screen.findByText("Bob's laptop");
    const row = screen.getByText("Bob's laptop").closest("button");
    expect(row?.querySelector(".lucide-smartphone")).toBeTruthy();
    expect(row?.querySelector(".glyph")).toBeTruthy();
    expect(container.querySelector(".lucide-smartphone")?.getAttribute("aria-hidden")).toBe("true");
  });

  it("marks a finished transfer with an icon next to its words", async () => {
    const { bridge } = mockBridge(
      snapshot({ transfers: [transfer({ state: "completed", completedBytes: 2_400_000 })] }),
    );
    render(<XShareApp bridge={bridge} />);
    await userEvent.click(await screen.findByRole("button", { name: /Activity/ }));
    const row = screen.getByText("holiday.jpg").closest("li");
    expect(row?.querySelector(".lucide-circle-check")).toBeTruthy();
    expect(within(row as HTMLElement).getByRole("status").textContent).toMatch(/Received|Saved/);
  });

  it("explains what to do when there are no devices", async () => {
    const { bridge } = mockBridge(snapshot({ devices: [] }));
    const { container } = render(<XShareApp bridge={bridge} />);
    expect(
      await screen.findByText(
        "No devices yet. Open XShare on another device, or add one by address.",
      ),
    ).toBeTruthy();
    expect(container.querySelector(".empty-state svg")).toBeTruthy();
  });
});

describe("store and glyph", () => {
  it("reloads when a transfer's peer isn't known yet, so it shows under that device", () => {
    const pending = transfer({ id: "t-9", direction: "send", state: "connecting", peer: null });
    const snap = snapshot({ transfers: [pending] });
    const next = {
      type: "transferStateChanged",
      transferId: "t-9",
      from: "connecting",
      to: "negotiating",
      error: null,
    } as const;
    expect(needsResync(snap, next)).toBe(true);
    const withPeer = snapshot({ transfers: [{ ...pending, peer: device() }] });
    expect(needsResync(withPeer, next)).toBe(false);
  });

  it("keeps a path's leading slash when shortening it", async () => {
    const { bridge } = mockBridge(snapshot({ transfers: [transfer()] }));
    render(<XShareApp bridge={bridge} />);
    const path = await screen.findByText("/Users/alice/Downloads");
    expect(path.tagName).toBe("BDI");
  });

  it("never removes a paired device when it goes out of range", () => {
    const snap = snapshot({
      devices: [device({ trust: "trusted" }), device({ id: "c3".repeat(32) })],
    });
    const next = applyEvent(applyEvent(snap, { type: "deviceLost", deviceId: BOB }), {
      type: "deviceLost",
      deviceId: "c3".repeat(32),
    });
    expect(next.devices).toHaveLength(1);
    expect(next.devices[0]?.endpoint).toBeNull();
  });

  it("draws the same pattern for the same key and a mirrored grid", () => {
    const a = glyphCells(BOB);
    expect(glyphCells(BOB)).toEqual(a);
    for (let row = 0; row < 4; row++) {
      expect(a.cells[row * 4]).toBe(a.cells[row * 4 + 3]);
      expect(a.cells[row * 4 + 1]).toBe(a.cells[row * 4 + 2]);
    }
    expect(glyphCells("ff".repeat(32))).not.toEqual(glyphCells("00".repeat(32)));
  });
});

describe("history, file actions and add code", () => {
  const CAROL = "c3".repeat(32);
  const done = (over: Partial<TransferSnapshot>) =>
    transfer({ state: "completed", completedBytes: 2_400_000, endedAtMs: 1_000, ...over });

  it("opens a received file and shows it in its folder", async () => {
    const t = done({
      files: [
        { name: "holiday.jpg", size: 2_400_000, location: "/Users/alice/Downloads/holiday.jpg" },
      ],
    });
    const { bridge } = mockBridge(snapshot({ transfers: [t] }));
    render(<XShareApp bridge={bridge} />);
    await userEvent.click(await screen.findByRole("button", { name: /Activity/ }));
    const file = screen.getByRole("listitem", { name: "holiday.jpg" });
    await userEvent.click(within(file).getByRole("button", { name: "Open holiday.jpg" }));
    expect(bridge.openTransferFile).toHaveBeenCalledWith("t-1", "holiday.jpg");
    await userEvent.click(within(file).getByRole("button", { name: "Show holiday.jpg in folder" }));
    expect(bridge.showTransferFile).toHaveBeenCalledWith("t-1", "holiday.jpg");
  });

  it("says a file was moved or deleted when it can't be opened", async () => {
    const t = done({ files: [{ name: "holiday.jpg", size: 1, location: "/gone/holiday.jpg" }] });
    const { bridge } = mockBridge(snapshot({ transfers: [t] }));
    bridge.openTransferFile.mockRejectedValueOnce({
      code: "INVALID_INPUT",
      message: "Moved or deleted",
    });
    render(<XShareApp bridge={bridge} />);
    await userEvent.click(await screen.findByRole("button", { name: /Activity/ }));
    await userEvent.click(screen.getByRole("button", { name: "Open holiday.jpg" }));
    const file = screen.getByRole("listitem", { name: "holiday.jpg" });
    expect(await within(file).findByText("Moved or deleted")).toBeTruthy();
    expect(within(file).queryByRole("button", { name: "Open holiday.jpg" })).toBeNull();
  });

  it("offers no file buttons when the location is unknown", async () => {
    const { bridge } = mockBridge(snapshot({ transfers: [done({})] }));
    render(<XShareApp bridge={bridge} />);
    await userEvent.click(await screen.findByRole("button", { name: /Activity/ }));
    expect(screen.queryByRole("button", { name: "Open holiday.jpg" })).toBeNull();
  });

  it("groups finished transfers by device, newest device first", async () => {
    const carol = device({ id: CAROL, displayName: "Carol's phone", platform: "android" });
    const { bridge } = mockBridge(
      snapshot({
        devices: [device(), carol],
        transfers: [
          done({ id: "t-old", endedAtMs: 1_000 }),
          done({
            id: "t-new",
            peer: carol,
            files: [{ name: "notes.txt", size: 3 }],
            endedAtMs: 5_000,
          }),
        ],
      }),
    );
    const { container } = render(<XShareApp bridge={bridge} />);
    await userEvent.click(await screen.findByRole("button", { name: /Activity/ }));
    const groups = [...container.querySelectorAll<HTMLElement>("section.peer-group")];
    expect(groups.map((g) => g.getAttribute("aria-label"))).toEqual([
      "Carol's phone",
      "Bob's laptop",
    ]);
    expect(within(groups[0] as HTMLElement).getByText("notes.txt")).toBeTruthy();
  });

  it("asks before clearing all history, then clears it", async () => {
    const { bridge } = mockBridge(snapshot({ transfers: [done({})] }));
    render(<XShareApp bridge={bridge} />);
    await userEvent.click(await screen.findByRole("button", { name: /Settings/ }));
    await userEvent.click(screen.getByRole("button", { name: "Clear transfer history" }));
    expect(bridge.clearHistory).not.toHaveBeenCalled();
    expect(
      screen.getByText("Clear all transfer history? Your files stay where they are."),
    ).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Clear history" }));
    expect(bridge.clearHistory).toHaveBeenCalled();
  });

  it("clears history with one device from its page", async () => {
    const { bridge } = mockBridge(snapshot({ transfers: [done({})] }));
    render(<XShareApp bridge={bridge} />);
    await userEvent.click(await screen.findByRole("button", { name: /Bob's laptop/ }));
    await userEvent.click(screen.getByRole("button", { name: "Clear history with this device" }));
    await userEvent.click(screen.getByRole("button", { name: "Clear history" }));
    expect(bridge.forgetHistory).toHaveBeenCalledWith(BOB);
  });

  it("shows this device's code as a QR picture with its address", async () => {
    const { bridge } = mockBridge(snapshot());
    render(<XShareApp bridge={bridge} />);
    await userEvent.click(await screen.findByRole("button", { name: /Settings/ }));
    const qr = await screen.findByRole("img", { name: "QR code to add Alice's Mac" });
    expect(qr.tagName.toLowerCase()).toBe("svg");
    expect(qr.querySelectorAll("rect").length).toBeGreaterThan(50);
    expect(screen.getByText("192.168.1.65:47800")).toBeTruthy();
  });

  it("explains why there is no code while hidden", async () => {
    const { bridge } = mockBridge(snapshot({ receiving: null }));
    bridge.myAddCode.mockRejectedValue({
      code: "INVALID_INPUT",
      message: "Turn on visibility to show your code.",
    });
    render(<XShareApp bridge={bridge} />);
    await userEvent.click(await screen.findByRole("button", { name: /Settings/ }));
    expect(await screen.findByText("Turn on visibility to show your code.")).toBeTruthy();
  });

  it("re-reads state when a transfer ends, to learn where its files went", () => {
    const snap = snapshot({ transfers: [transfer({ state: "receiving" })] });
    const ended = {
      type: "transferStateChanged",
      transferId: "t-1",
      from: "receiving",
      to: "completed",
      error: null,
    } as const;
    expect(needsResync(snap, ended)).toBe(true);
  });
});
