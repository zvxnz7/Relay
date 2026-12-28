import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

// Draft releases can produce GitHub API asset URLs. Relay's updater accepts
// only release download URLs for its configured repository.
const [directory, repository, tag] = process.argv.slice(2);
if (
  !directory ||
  !/^[\w-]+\/[\w.-]+$/.test(repository ?? "") ||
  !/^v\d+\.\d+\.\d+$/.test(tag ?? "")
) {
  throw new Error("Expected a directory, repository and version tag");
}
const path = join(directory, "latest.json");
const manifest = JSON.parse(readFileSync(path, "utf8"));
const version = tag.slice(1);
if (manifest.version !== version) throw new Error("Manifest version mismatch");
const files = {
  "linux-x86_64": `Relay_${version}_amd64.AppImage`,
  "linux-x86_64-appimage": `Relay_${version}_amd64.AppImage`,
  "windows-x86_64": `Relay_${version}_x64-setup.exe`,
  "windows-x86_64-nsis": `Relay_${version}_x64-setup.exe`,
};
for (const [platform, entry] of Object.entries(manifest.platforms)) {
  const file = files[platform];
  if (!file) throw new Error(`Unexpected platform: ${platform}`);
  const signature = readFileSync(join(directory, file + ".sig"), "utf8").trim();
  if (!signature || entry.signature.trim() !== signature)
    throw new Error(`Signature mismatch for ${platform}`);
  entry.url = `https://github.com/${repository}/releases/download/${tag}/${file}`;
}
if (
  !manifest.platforms["linux-x86_64"] ||
  !manifest.platforms["windows-x86_64"]
)
  throw new Error("Both desktop platforms are required");
writeFileSync(path, JSON.stringify(manifest, null, 2) + "\n");
