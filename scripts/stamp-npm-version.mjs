#!/usr/bin/env node
// Writes one version into the six npm manifests. The committed value is 0.0.0
// because the release tag is the only thing that knows the real number, so
// nothing in the tree has to be kept in step with [workspace.package].version.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const PLATFORMS = ["darwin-arm64", "darwin-x64", "linux-arm64", "linux-x64", "win32-x64"];

const version = process.argv[2];

if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(version ?? "")) {
  process.stderr.write("usage: stamp-npm-version.mjs <version>\n");
  process.exit(2);
}

const npm = join(dirname(dirname(fileURLToPath(import.meta.url))), "packaging", "npm");

function rewrite(path, edit) {
  const manifest = JSON.parse(readFileSync(path, "utf8"));
  edit(manifest);
  writeFileSync(path, `${JSON.stringify(manifest, null, 2)}\n`);
}

rewrite(join(npm, "kargo", "package.json"), (manifest) => {
  manifest.version = version;

  for (const platform of PLATFORMS) {
    const dependency = `@kargobuild/kargo-${platform}`;
    if (!(dependency in manifest.optionalDependencies)) {
      process.stderr.write(`stamp-npm-version: ${dependency} is not an optional dependency\n`);
      process.exit(1);
    }
    manifest.optionalDependencies[dependency] = version;
  }
});

for (const platform of PLATFORMS) {
  rewrite(join(npm, "platforms", platform, "package.json"), (manifest) => {
    manifest.version = version;
  });
}

process.stdout.write(`stamped ${version} into 6 manifests\n`);
