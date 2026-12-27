// Query OSV for the public crates pinned in Cargo.lock. This is an opt-in
// network operation. Review advisories before changing dependency versions.
import { readFile } from "node:fs/promises";
import { execFileSync } from "node:child_process";

const args = process.argv.slice(2);
if (
  args.length &&
  (args.length !== 2 ||
    args[0] !== "--target" ||
    !/^[a-zA-Z0-9_-]+$/.test(args[1]))
) {
  throw new Error("Usage: node scripts/audit-rust.mjs [--target TRIPLE]");
}
const target = args[1];
const scope = target
  ? new Set(
      execFileSync(
        "cargo",
        [
          "tree",
          "--workspace",
          "--all-features",
          "--locked",
          "--target",
          target,
          "--prefix",
          "none",
        ],
        { encoding: "utf8", maxBuffer: 32 * 1024 * 1024 },
      )
        .split("\n")
        .flatMap((line) => {
          const match = line.match(/^([\w-]+) v([^\s]+)/);
          return match ? [`${match[1]}@${match[2]}`] : [];
        }),
    )
  : null;

const lock = await readFile(new URL("../Cargo.lock", import.meta.url), "utf8");
const packages = [];
for (const block of lock.split("[[package]]").slice(1)) {
  const field = (name) =>
    block.match(new RegExp(`^${name} = "([^"]+)"`, "m"))?.[1];
  const name = field("name");
  const version = field("version");
  const source = field("source");
  if (!name || !version) throw new Error("Invalid Cargo.lock package");
  if (!source) continue;
  if (source !== "registry+https://github.com/rust-lang/crates.io-index") {
    throw new Error(`Review non-crates.io dependency separately: ${name}`);
  }
  packages.push({ package: { name, ecosystem: "crates.io" }, version });
}

async function request(url, options) {
  const response = await fetch(url, {
    ...options,
    signal: AbortSignal.timeout(30_000),
  });
  if (!response.ok)
    throw new Error(`OSV returned ${response.status} for ${url}`);
  return response.json();
}

const findings = [];
for (let offset = 0; offset < packages.length; offset += 100) {
  let queries = packages.slice(offset, offset + 100);
  while (queries.length) {
    const data = await request("https://api.osv.dev/v1/querybatch", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ queries }),
    });
    if (data.results?.length !== queries.length)
      throw new Error("Incomplete OSV response");
    const next = [];
    for (const [index, result] of data.results.entries()) {
      const query = queries[index];
      for (const vuln of result.vulns ?? []) {
        findings.push({
          name: query.package.name,
          version: query.version,
          id: vuln.id,
        });
      }
      if (result.next_page_token)
        next.push({ ...query, page_token: result.next_page_token });
    }
    queries = next;
  }
}
const details = new Map();
for (const id of new Set(findings.map((finding) => finding.id))) {
  const advisory = await request(
    `https://api.osv.dev/v1/vulns/${encodeURIComponent(id)}`,
  );
  details.set(id, advisory);
}
const active = findings.flatMap((finding) => {
  const advisory = details.get(finding.id);
  if (advisory.withdrawn) return [];
  const notices = advisory.affected
    ?.filter((item) => item.package?.name === finding.name)
    .map((item) => item.database_specific?.informational);
  const kind =
    notices?.length && notices.every((notice) => notice === "unmaintained")
      ? "unmaintained"
      : "vulnerability";
  return [
    {
      ...finding,
      kind,
      inScope: !scope || scope.has(`${finding.name}@${finding.version}`),
      summary: advisory.summary,
    },
  ];
});
console.log(
  JSON.stringify(
    {
      target: target ?? "all locked packages",
      checked: packages.length,
      findings: active,
    },
    null,
    2,
  ),
);
if (
  active.some((finding) => finding.kind === "vulnerability" && finding.inScope)
)
  process.exitCode = 1;
