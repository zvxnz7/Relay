export const KEYBOARD_MAPPINGS = [
  ["physical", "Physical keys"],
  ["qwertyToQwertz", "QWERTY → QWERTZ"],
  ["qwertzToQwerty", "QWERTZ → QWERTY"],
  ["qwertyToAzerty", "QWERTY → AZERTY"],
  ["azertyToQwerty", "AZERTY → QWERTY"],
  ["qwertzToAzerty", "QWERTZ → AZERTY"],
  ["azertyToQwertz", "AZERTY → QWERTZ"],
] as const;

export type KeyboardMapping = (typeof KEYBOARD_MAPPINGS)[number][0];
