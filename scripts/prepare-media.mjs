import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import {
  access,
  chmod,
  copyFile,
  mkdir,
  mkdtemp,
  rm,
  writeFile,
} from "node:fs/promises";
import { execFileSync } from "node:child_process";
import { basename, join } from "node:path";

// Immutable monthly BtbN builds. The checksums are from the upstream release.
const release =
  "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45";
const builds = {
  win32: {
    file: "ffmpeg-n9.1-7-gb19b76de55-win64-lgpl-9.1.zip",
    sha256: "b6542fbb6d391bab3c52f77210e2403b3804b90241c3099f8497d8f4ca772536",
    executable: "ffmpeg.exe",
  },
  linux: {
    file: "ffmpeg-n9.1-7-gb19b76de55-linux64-lgpl-9.1.tar.xz",
    sha256: "bf268ec74d429d326b1aabcce78012d463f383ada0a2d1c438f9343a753cb1d6",
    executable: "ffmpeg",
  },
};

const build = builds[process.platform];
if (!build || process.arch !== "x64")
  throw new Error("Bundled media builds require x64 Windows or Linux");
const cache = join(process.cwd(), "target", "relay-media-cache");
const output = join(process.cwd(), "src-tauri", "relay-runtime");
await mkdir(cache, { recursive: true });
await mkdir(output, { recursive: true });
const archive = join(cache, build.file);
try {
  await access(archive);
} catch (error) {
  if (error.code !== "ENOENT") throw error;
  execFileSync(
    "curl",
    [
      "--fail",
      "--location",
      "--retry",
      "3",
      "--output",
      archive,
      `${release}/${build.file}`,
    ],
    { stdio: "inherit" },
  );
}
const hash = createHash("sha256");
for await (const chunk of createReadStream(archive)) hash.update(chunk);
if (hash.digest("hex") !== build.sha256)
  throw new Error(
    "FFmpeg archive checksum mismatch. Remove the cached archive and retry.",
  );
const entries = execFileSync("tar", ["-tf", archive], {
  encoding: "utf8",
  maxBuffer: 8 * 1024 * 1024,
}).split(/\r?\n/);
const matches = entries.filter((entry) =>
  entry.endsWith(`/bin/${build.executable}`),
);
if (
  matches.length !== 1 ||
  matches[0].includes("..") ||
  matches[0].startsWith("/")
)
  throw new Error("Unexpected FFmpeg archive layout");
const staging = await mkdtemp(join(cache, "extract-"));
const executable = join(output, build.executable);
try {
  execFileSync("tar", ["-xf", archive, "-C", staging, matches[0]]);
  await copyFile(join(staging, matches[0]), executable);
} finally {
  await rm(staging, { recursive: true, force: true });
}
if (process.platform !== "win32") await chmod(executable, 0o755);
for (const [option, name] of [
  ["-L", "FFMPEG-LICENSE.txt"],
  ["-buildconf", "FFMPEG-BUILD.txt"],
]) {
  await writeFile(
    join(output, name),
    execFileSync(executable, [option], {
      encoding: "utf8",
      maxBuffer: 4 * 1024 * 1024,
      stdio: ["ignore", "pipe", "pipe"],
    }),
  );
}
console.log(`Prepared ${basename(executable)} from verified ${build.file}`);
