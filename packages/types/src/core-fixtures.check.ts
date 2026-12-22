/**
 * Compile-time check: every fixture serialized by the Rust core must fit the
 * TypeScript types in `core.ts`. A mismatch fails `pnpm typecheck`.
 */
import type {
  CoreError,
  CoreEvent,
  DeviceSummary,
  IncomingPolicy,
  LocalDevice,
  PairingChallenge,
  PairingResult,
  ReceiveDestination,
  ReceivingInfo,
  RejectReason,
  SourceEntry,
  TransferFilter,
  TransferSnapshot,
} from "./core";
import { coreFixtures } from "./core-fixtures.generated";

type DeepReadonly<T> = T extends (infer U)[]
  ? readonly DeepReadonly<U>[]
  : T extends object
    ? { readonly [K in keyof T]: DeepReadonly<T[K]> }
    : T;
type Fits<T> = DeepReadonly<T>;

coreFixtures.localDevice satisfies Fits<LocalDevice>;
coreFixtures.devices satisfies Fits<DeviceSummary[]>;
coreFixtures.transfers satisfies Fits<TransferSnapshot[]>;
coreFixtures.receiving satisfies Fits<ReceivingInfo>;
coreFixtures.pairingChallenge satisfies Fits<PairingChallenge>;
coreFixtures.pairingResults satisfies Fits<PairingResult[]>;
coreFixtures.error satisfies Fits<CoreError>;
coreFixtures.events satisfies Fits<CoreEvent[]>;
coreFixtures.inputs.sourceEntries satisfies Fits<SourceEntry[]>;
coreFixtures.inputs.destinations satisfies Fits<ReceiveDestination[]>;
coreFixtures.inputs.rejectReasons satisfies Fits<RejectReason[]>;
coreFixtures.inputs.incomingPolicies satisfies Fits<IncomingPolicy[]>;
coreFixtures.inputs.transferFilters satisfies Fits<TransferFilter[]>;
