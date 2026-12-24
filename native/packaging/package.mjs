// Builds the Windows x64 installer of the native app with cargo-packager (NSIS).
//
//   DENI_AI_CLIENT_ID=<oauth client> node packaging/package.mjs --channel canary
//
// Needs: cargo install cargo-packager --version 0.11.8 --locked
// Writes to target/packages: the installer, named the way the update feed and the
// Tauri releases name it (`<name>_<version>_windows_x64-setup.exe`).
//
// The installer signature (minisign) and `latest.json` are made by the release
// workflow; see `.github/workflows/release-native-canary.yml`.

import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";

const native = path.resolve(import.meta.dirname, "..");
const repo = path.resolve(native, "..");
const TARGET = "x86_64-pc-windows-msvc";

// Identifiers, names and the publisher are the Tauri app's, so that the installer
// finds its folder and registry keys. Executable names differ per channel because
// the installer closes the running app by its executable name.
const CHANNELS = {
  stable: {
    identifier: "app.deniai.desktop",
    productName: "Deni AI",
    executable: "deni-ai-desktop",
    asset: "Deni.AI",
  },
  canary: {
    identifier: "app.deniai.desktop.canary",
    productName: "Deni AI Canary",
    executable: "deni-ai-desktop-canary",
    asset: "Deni.AI.Canary",
  },
};

function fail(message) {
  console.error(message);
  process.exit(1);
}

function run(command, args, env = {}) {
  const { status, error } = spawnSync(command, args, {
    cwd: native,
    env: { ...process.env, ...env },
    stdio: "inherit",
  });
  if (error) fail(`${command}: ${error.message}`);
  if (status !== 0) fail(`${command} exited with ${status}`);
}

const { values } = parseArgs({ options: { channel: { type: "string", default: "canary" } } });
const channel = CHANNELS[values.channel];
if (!channel) fail(`--channel is one of ${Object.keys(CHANNELS).join(", ")}`);
if (process.platform !== "win32") fail("Only the Windows installer can be built so far.");
if (!process.env.DENI_AI_CLIENT_ID?.trim()) {
  fail("DENI_AI_CLIENT_ID is not set: nobody could sign in to this build.");
}

const version = readFileSync(path.join(native, "Cargo.toml"), "utf8").match(
  /^version = "([^"]+)"/m,
)[1];
if (values.channel === "stable" && version.includes("-")) {
  fail(`${version} is a pre-release: it cannot be packaged as stable`);
}

run("cargo", ["build", "--release", "--locked", "-p", "deni-ai", "--target", TARGET], {
  DENI_AI_CHANNEL: values.channel,
  // The C runtime goes into the executable: a clean Windows does not have it.
  RUSTFLAGS: "-C target-feature=+crt-static",
});

const packages = path.join(native, "target", "packages");
const staging = path.join(packages, "staging");
rmSync(packages, { recursive: true, force: true });
mkdirSync(staging, { recursive: true });
copyFileSync(
  path.join(native, "target", TARGET, "release", "deni-ai.exe"),
  path.join(staging, `${channel.executable}.exe`),
);

const config = path.join(staging, "packager.json");
writeFileSync(
  config,
  JSON.stringify(
    {
      name: channel.executable,
      productName: channel.productName,
      version,
      identifier: channel.identifier,
      publisher: "deniai",
      description: channel.productName,
      copyright: "Deni AI contributors, MIT License",
      homepage: "https://deniai.app",
      icons: [path.join(repo, "src-tauri", "icons", "icon.ico")],
      binariesDir: staging,
      binaries: [{ path: channel.executable, main: true }],
      targetTriple: TARGET,
      outDir: staging,
      formats: ["nsis"],
      nsis: {
        installMode: "currentUser",
        installerIcon: path.join(repo, "src-tauri", "icons", "icon.ico"),
        languages: ["English", "Japanese"],
        appdataPaths: ["$APPDATA\\$IDENTIFIER"],
        preinstallSection: readFileSync(
          path.join(native, "packaging", "uninstall.nsh"),
          "utf8",
        ),
      },
    },
    null,
    2,
  ),
);
run("cargo", ["packager", "--config", config]);

const installer = path.join(packages, `${channel.asset}_${version}_windows_x64-setup.exe`);
renameSync(path.join(staging, `${channel.executable}_${version}_x64-setup.exe`), installer);
rmSync(staging, { recursive: true, force: true });
console.log(installer);
