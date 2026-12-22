/** Compile-time check: Rust adapter output fits `types.ts`. */
import { desktopFixtures } from "./desktop-fixtures.generated";
import type { AppSnapshot, FileInfo, Settings } from "./types";

type DeepReadonly<T> = T extends (infer U)[]
  ? readonly DeepReadonly<U>[]
  : T extends object
    ? { readonly [K in keyof T]: DeepReadonly<T[K]> }
    : T;

desktopFixtures.snapshots satisfies DeepReadonly<AppSnapshot[]>;
desktopFixtures.settings satisfies DeepReadonly<Settings>;
desktopFixtures.files satisfies DeepReadonly<FileInfo[]>;
