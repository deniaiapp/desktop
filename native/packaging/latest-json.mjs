// Writes the `latest.json` of a release (the Tauri 2 updater format, which
// `updater.rs` reads) next to a signed installer:
//
//   node packaging/latest-json.mjs --channel canary --tag v1.0.0-canary.1 <installer>
//
// Canary artifacts get keys of their own. The canary feed is also read by Tauri
// builds, which would otherwise install the canary app next to themselves, over
// and over.

import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";

const KEYS = {
  canary: ["canary-windows-x86_64"],
  stable: ["windows-x86_64-nsis", "windows-x86_64"],
};

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { channel: { type: "string" }, tag: { type: "string" } },
});
const [installer] = positionals;
const keys = KEYS[values.channel];
if (!keys || !values.tag?.startsWith("v") || !installer) {
  console.error("usage: latest-json.mjs --channel canary|stable --tag v<version> <installer>");
  process.exit(1);
}

const platform = {
  signature: readFileSync(`${installer}.sig`, "utf8").trim(),
  url: `https://github.com/deniaiapp/desktop/releases/download/${values.tag}/${path.basename(installer)}`,
};
const latest = {
  version: values.tag.slice(1),
  notes: "",
  pub_date: new Date().toISOString(),
  platforms: Object.fromEntries(keys.map((key) => [key, platform])),
};
writeFileSync(
  path.join(path.dirname(installer), "latest.json"),
  `${JSON.stringify(latest, null, 2)}\n`,
);
