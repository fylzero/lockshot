// Verifies that every installed @tauri-apps/* JS package matches the
// major.minor version of its corresponding Rust crate in src-tauri/Cargo.lock
// (the same check `tauri build` enforces during releases).

import { readFileSync } from "node:fs";

const root = new URL("..", import.meta.url);
const pkg = JSON.parse(readFileSync(new URL("package.json", root), "utf8"));
const cargoLock = readFileSync(new URL("src-tauri/Cargo.lock", root), "utf8");

const crates = new Map<string, string>();
for (const match of cargoLock.matchAll(/\[\[package\]\]\r?\nname = "([^"]+)"\r?\nversion = "([^"]+)"/g)) {
  crates.set(match[1], match[2]);
}

function majorMinor(version: string): string {
  const [major, minor] = version.split(".");
  return `${major}.${minor}`;
}

const deps = { ...pkg.dependencies, ...pkg.devDependencies };
const mismatches: string[] = [];

for (const name of Object.keys(deps)) {
  if (!name.startsWith("@tauri-apps/") || name === "@tauri-apps/cli") continue;
  const crateName = name === "@tauri-apps/api" ? "tauri" : name.replace("@tauri-apps/", "tauri-");
  const crateVersion = crates.get(crateName);
  if (!crateVersion) continue;

  const installedPkg = JSON.parse(readFileSync(new URL(`node_modules/${name}/package.json`, root), "utf8"));
  const jsVersion: string = installedPkg.version;

  if (majorMinor(jsVersion) !== majorMinor(crateVersion)) {
    mismatches.push(`${crateName} (v${crateVersion}) : ${name} (v${jsVersion})`);
  }
}

if (mismatches.length > 0) {
  console.error("Found version mismatched Tauri packages (major.minor must match):");
  for (const line of mismatches) console.error(`  ${line}`);
  process.exit(1);
}
