// Stamp only the CI checkout, before Cargo builds the unified CLI and desktop.
// Both workspaces compile CARGO_PKG_VERSION into their MCP and API responses.
import { readFileSync, writeFileSync } from 'node:fs';

const version = process.argv[2];
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$/.test(version)) {
  throw new Error('Expected release version without the leading v');
}

for (const dir of ['app/core-rs', 'app/desktop-tauri/src-tauri']) {
  const manifest = `${dir}/Cargo.toml`;
  const lock = `${dir}/Cargo.lock`;
  const toml = readFileSync(manifest, 'utf8');
  const packages = readFileSync(lock, 'utf8');
  const section = /^(\[(?:workspace\.)?package\]\r?\n(?:name = "whorl-desktop-tauri"\r?\n)?version = )"[^"]+"/m;
  const local = /^(name = "whorl-[^"]+"\r?\nversion = )"[^"]+"(?!\r?\nsource = )/gm;
  if (!section.test(toml) || !packages.match(local)) {
    throw new Error(`Missing Whorl version in ${dir}`);
  }
  writeFileSync(manifest, toml.replace(section, `$1"${version}"`));
  writeFileSync(lock, packages.replace(local, `$1"${version}"`));
}
