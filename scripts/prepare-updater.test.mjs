import assert from "node:assert/strict";
import test from "node:test";
import { releaseUpdaterConfig } from "./prepare-updater.mjs";

function publicKey() {
  const raw = Buffer.alloc(42, 7);
  raw.write("Ed");
  return Buffer.from(
    `untrusted comment: minisign public key\n${raw.toString("base64")}\n`,
  ).toString("base64");
}

test("embeds the public key alongside the updater bundle configuration", () => {
  const key = publicKey();
  const base = { bundle: { createUpdaterArtifacts: true } };
  const config = releaseUpdaterConfig(` ${key}\n`, base);
  assert.equal(config.plugins.updater.pubkey, key);
  assert.equal(config.bundle.createUpdaterArtifacts, true);
  assert.equal(base.plugins, undefined);
});

test("rejects missing keys, file paths and malformed keys without exposing them", () => {
  for (const value of [
    undefined,
    "",
    "C:\\Users\\example\\relay.key.pub",
    "not-base64",
    Buffer.from("wrong\nkey").toString("base64"),
  ]) {
    assert.throws(
      () => releaseUpdaterConfig(value, {}),
      /complete Tauri \.pub file contents/,
    );
  }
});
