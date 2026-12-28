/** A public lookup hint. Authentication always uses the complete fingerprint. */
export function relayId(fingerprint: string): string {
  if (!/^[\da-f]{64}$/i.test(fingerprint)) return fingerprint;
  return fingerprint.slice(0, 12).toUpperCase().match(/.{4}/g)?.join("-") ?? "";
}

/** Accept a displayed Relay ID or the full fingerprint for manual pairing. */
export function validRelayId(value: string): boolean {
  return /^(?:[\da-f]{12}|[\da-f]{64})$/i.test(value.replace(/[-\s]/g, ""));
}
