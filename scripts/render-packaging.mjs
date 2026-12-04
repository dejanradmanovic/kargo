#!/usr/bin/env node
// Renders the Homebrew formula and the Scoop manifest for one release.
//
// Every platform fact lives in the templates, not here: this substitutes
// {{version}} and {{sha256:<asset>}}, looking each asset up in the release's own
// sha256sums.txt. Adding a target means editing a template and nothing else.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// `to` may itself carry {{version}}: winget keys its manifests by version in the
// path rather than overwriting one file.
const TEMPLATES = [
  { from: "homebrew/kargo.rb.tmpl", to: "homebrew/Formula/kargo.rb" },
  { from: "scoop/kargo.json.tmpl", to: "scoop/bucket/kargo.json" },
  { from: "snap/snapcraft.yaml.tmpl", to: "snap/snap/snapcraft.yaml" },
  { from: "aur/PKGBUILD.tmpl", to: "aur/PKGBUILD" },
  { from: "aur/.SRCINFO.tmpl", to: "aur/.SRCINFO" },
  {
    from: "winget/KargoBuild.Kargo.yaml.tmpl",
    to: "winget/manifests/k/KargoBuild/Kargo/{{version}}/KargoBuild.Kargo.yaml",
  },
  {
    from: "winget/KargoBuild.Kargo.installer.yaml.tmpl",
    to: "winget/manifests/k/KargoBuild/Kargo/{{version}}/KargoBuild.Kargo.installer.yaml",
  },
  {
    from: "winget/KargoBuild.Kargo.locale.en-US.yaml.tmpl",
    to: "winget/manifests/k/KargoBuild/Kargo/{{version}}/KargoBuild.Kargo.locale.en-US.yaml",
  },
];

const [version, sumsPath, outDir] = process.argv.slice(2);

if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(version ?? "")) {
  process.stderr.write("usage: render-packaging.mjs <version> <sha256sums.txt> <out-dir>\n");
  process.exit(2);
}

function fail(message) {
  process.stderr.write(`render-packaging: ${message}\n`);
  process.exit(1);
}

const sums = new Map();
for (const line of readFileSync(sumsPath, "utf8").split("\n")) {
  const match = line.match(/^([0-9a-f]{64})\s+\*?(\S+)$/);
  if (match) {
    sums.set(match[2], match[1]);
  }
}

if (sums.size === 0) {
  fail(`${sumsPath} contained no checksum lines`);
}

const packaging = join(dirname(dirname(fileURLToPath(import.meta.url))), "packaging");

// Rendered in full before anything is written: a half-written output directory
// is one a later step could push as if it were complete.
const outputs = TEMPLATES.map(({ from, to }) => {
  const sum = (asset) => {
    const found = sums.get(asset);
    if (found === undefined) {
      fail(`${from} wants ${asset}, which is not in ${sumsPath}`);
    }
    return found;
  };

  // winget manifests carry the checksum in upper case, as every manifest already
  // in winget-pkgs does; the others use the lower case from sha256sums.txt.
  const rendered = readFileSync(join(packaging, from), "utf8")
    .replaceAll("{{version}}", version)
    .replace(/\{\{sha256:([^}]+)\}\}/g, (_, asset) => sum(asset))
    .replace(/\{\{sha256upper:([^}]+)\}\}/g, (_, asset) => sum(asset).toUpperCase());

  const leftover = rendered.match(/\{\{[^}]+\}\}/);
  if (leftover) {
    fail(`${from} left ${leftover[0]} unsubstituted`);
  }

  return { to: to.replaceAll("{{version}}", version), rendered };
});

for (const { to, rendered } of outputs) {
  const target = join(outDir, to);
  mkdirSync(dirname(target), { recursive: true });
  writeFileSync(target, rendered);
  process.stdout.write(`rendered ${to}\n`);
}
