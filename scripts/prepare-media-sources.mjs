import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { access, copyFile, mkdir } from "node:fs/promises";
import { execFileSync } from "node:child_process";
import { join } from "node:path";

// Source revisions used by the pinned BtbN FFmpeg build.
const sources = [
  {
    name: "ffmpeg-b19b76de5528db185d0887a931957afbb16d3194.tar.gz",
    url: "https://codeload.github.com/FFmpeg/FFmpeg/tar.gz/b19b76de5528db185d0887a931957afbb16d3194",
    sha256: "aab7b57247ee1720666494eb857fe779e43ff41284c897ac08f9b64de5b0b3e5",
  },
  {
    name: "ffmpeg-builds-c749f2e6531ef8ff4b83c5babe7af739d5243aa6.tar.gz",
    url: "https://codeload.github.com/FFmpeg-Builds/FFmpeg-Builds/tar.gz/c749f2e6531ef8ff4b83c5babe7af739d5243aa6",
    sha256: "ab069bc6e1e6929c1693620ce5c1d183994b3695ddfecb2709af214833486f17",
  },
  {
    name: "openh264-1bca62311e447fd9c39fc93de2c4b96cd5ce971c.tar.gz",
    url: "https://codeload.github.com/cisco/openh264/tar.gz/1bca62311e447fd9c39fc93de2c4b96cd5ce971c",
    sha256: "2238d3e5956ef0d288dd43842a0220015cf72c4327d98684e8bc47ffa7cf5308",
  },
];

const cache = join(process.cwd(), "target", "relay-media-cache");
const output = join(process.cwd(), "target", "relay-media-sources");
await mkdir(cache, { recursive: true });
await mkdir(output, { recursive: true });
for (const source of sources) {
  const archive = join(cache, source.name);
  try {
    await access(archive);
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
    execFileSync(
      "curl",
      ["--fail", "--location", "--retry", "3", "--output", archive, source.url],
      { stdio: "inherit" },
    );
  }
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(archive)) hash.update(chunk);
  if (hash.digest("hex") !== source.sha256)
    throw new Error(`Source checksum mismatch for ${source.name}`);
  await copyFile(archive, join(output, source.name));
}
console.log(
  "Prepared pinned FFmpeg, OpenH264 and build recipe source archives.",
);
