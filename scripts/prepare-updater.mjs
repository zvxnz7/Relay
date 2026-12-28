import {
  appendFileSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

/** Prepare the Tauri build overlay without storing a private key in Git. */
export function releaseUpdaterConfig(publicKey, base) {
  const key = publicKey?.trim() ?? "";
  const decoded = Buffer.from(key, "base64");
  const lines = decoded
    .toString("utf8")
    .replace(/\r?\n$/, "")
    .split(/\r?\n/);
  const rawKey = Buffer.from(lines[1] ?? "", "base64");
  if (
    !key ||
    decoded.toString("base64") !== key ||
    lines.length !== 2 ||
    !lines[0].startsWith("untrusted comment:") ||
    rawKey.length !== 42 ||
    rawKey.subarray(0, 2).toString("ascii") !== "Ed" ||
    rawKey.toString("base64") !== lines[1]
  ) {
    throw new Error(
      "The updater public key must contain the complete Tauri .pub file contents, not its path.",
    );
  }
  return {
    ...base,
    plugins: {
      ...base.plugins,
      updater: { ...base.plugins?.updater, pubkey: key },
    },
  };
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  try {
    const args = process.argv.slice(2);
    const githubEnv = args.includes("--github-env");
    const app = JSON.parse(
      readFileSync(
        new URL("../src-tauri/tauri.conf.json", import.meta.url),
        "utf8",
      ),
    );
    const configuredKey = app.plugins?.updater?.pubkey;
    const key = githubEnv
      ? configuredKey
      : process.env.RELAY_UPDATE_PUBLIC_KEY || configuredKey;
    const base = JSON.parse(
      readFileSync(
        new URL("../src-tauri/tauri.updater.conf.json", import.meta.url),
        "utf8",
      ),
    );
    const config = releaseUpdaterConfig(key, base);
    if (githubEnv) {
      if (!process.env.GITHUB_ENV)
        throw new Error("GITHUB_ENV is required in GitHub Actions.");
      appendFileSync(
        process.env.GITHUB_ENV,
        `RELAY_UPDATE_PUBLIC_KEY=${config.plugins.updater.pubkey}\n`,
      );
    }
    const output = resolve(
      args.find((arg) => arg !== "--github-env") ??
        "target/relay-updater.generated.conf.json",
    );
    mkdirSync(dirname(output), { recursive: true });
    writeFileSync(output, `${JSON.stringify(config, null, 2)}\n`);
    console.log("Prepared the Tauri updater build configuration.");
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  }
}
