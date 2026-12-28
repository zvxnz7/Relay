/** A public lookup hint. Authentication always uses the complete fingerprint. */
export function relayId(fingerprint: string): string {
  if (!/^[\da-f]{64}$/i.test(fingerprint)) return fingerprint;
  const digits = String(
    Number.parseInt(fingerprint.slice(0, 12), 16) % 1_000_000_000,
  ).padStart(9, "0");
  return digits.slice(0, 3) + " " + digits.slice(3, 6) + " " + digits.slice(6);
}

/** Accept a displayed Relay ID or the full fingerprint for manual pairing. */
export function validRelayId(value: string): boolean {
  return /^(?:[0-9]{9}|[\da-f]{12}|[\da-f]{64})$/i.test(
    value.replace(/[-\s]/g, ""),
  );
}
