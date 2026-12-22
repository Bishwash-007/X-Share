/** Spacing, corner and type scales shared by the desktop and phone apps. */
export const space = (n: number): number => n * 8;

export const radius = { control: 6, panel: 12 } as const;

export const typeScale = {
  small: 13,
  body: 15,
  title: 20,
  display: 28,
  /** The pairing code: the one thing on screen people must compare exactly. */
  code: 44,
} as const;
