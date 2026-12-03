#!/usr/bin/env node
"use strict";

const { spawnSync } = require("node:child_process");

const PACKAGES = {
  "darwin arm64": "@kargobuild/kargo-darwin-arm64",
  "darwin x64": "@kargobuild/kargo-darwin-x64",
  "linux arm64": "@kargobuild/kargo-linux-arm64",
  "linux x64": "@kargobuild/kargo-linux-x64",
  "win32 x64": "@kargobuild/kargo-win32-x64",
};

function fail(message) {
  process.stderr.write(`kargo: ${message}\n`);
  process.exit(1);
}

function resolveBinary() {
  const host = `${process.platform} ${process.arch}`;
  const pkg = PACKAGES[host];

  if (pkg === undefined) {
    fail(
      `no prebuilt binary for ${host}.\n` +
        "  Supported: " +
        Object.keys(PACKAGES).join(", ") +
        ".\n" +
        "  Build from source instead: https://kargo.build/getting-started/installation.html"
    );
  }

  const exe = process.platform === "win32" ? "kargo.exe" : "kargo";
  try {
    return require.resolve(`${pkg}/bin/${exe}`);
  } catch {
    fail(
      `${pkg} is not installed.\n` +
        "  It is an optional dependency, so --no-optional and --omit=optional skip it.\n" +
        "  Reinstall with optional dependencies enabled, or install the binary directly:\n" +
        "  https://kargo.build/getting-started/installation.html"
    );
  }
}

const result = spawnSync(resolveBinary(), process.argv.slice(2), { stdio: "inherit" });

if (result.error) {
  fail(result.error.message);
}

// Report the child's death faithfully: exiting 1 on a signal would make Ctrl+C
// look like a build failure to a CI runner reading the exit status.
if (result.signal) {
  process.kill(process.pid, result.signal);
}

process.exit(result.status === null ? 1 : result.status);
