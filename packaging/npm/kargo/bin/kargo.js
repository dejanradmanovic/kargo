#!/usr/bin/env node
"use strict";

const { spawn } = require("node:child_process");
const { constants } = require("node:os");

const PACKAGES = {
  "darwin arm64": "@kargobuild/kargo-darwin-arm64",
  "darwin x64": "@kargobuild/kargo-darwin-x64",
  "linux arm64": "@kargobuild/kargo-linux-arm64",
  "linux x64": "@kargobuild/kargo-linux-x64",
  "win32 x64": "@kargobuild/kargo-win32-x64",
};

// crates/kargo-cli/src/signals.rs handles SIGTERM and nothing else, so a
// supervisor's stop request has to reach the binary rather than stop here.
const FORWARDED = ["SIGINT", "SIGTERM", "SIGHUP", "SIGBREAK"].filter(
  (signal) => signal in constants.signals
);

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
  let binary;
  let found;
  try {
    binary = require.resolve(`${pkg}/bin/${exe}`);
    found = require(`${pkg}/package.json`).version;
  } catch {
    fail(
      `${pkg} is not installed.\n` +
        "  It is an optional dependency, so --no-optional and --omit=optional skip it.\n" +
        "  Reinstall with optional dependencies enabled, or install the binary directly:\n" +
        "  https://kargo.build/getting-started/installation.html"
    );
  }

  // Node resolves by walking up node_modules, so a hoisted copy from another
  // install can answer instead of the pinned optional dependency.
  const expected = require("../package.json").version;
  if (found !== expected) {
    fail(
      `${pkg} is ${found}, but this launcher is ${expected}.\n` +
        `  Resolved: ${binary}\n` +
        "  A copy from another install is shadowing the pinned one. Reinstall\n" +
        "  @kargobuild/kargo, or deduplicate the tree with `npm dedupe`."
    );
  }

  return binary;
}

// Nothing in the binary's own path says it was installed by npm, and
// `self update` has to refuse rather than replace a file the next
// `npm install` reverts. See kargo-ops/src/install_channel.rs.
const child = spawn(resolveBinary(), process.argv.slice(2), {
  stdio: "inherit",
  env: { ...process.env, KARGO_INSTALLED_BY: "npm" },
});

for (const signal of FORWARDED) {
  process.on(signal, () => {
    if (child.exitCode === null && child.signalCode === null) {
      try {
        child.kill(signal);
      } catch {
        // The child can exit between that check and here, and Windows rejects
        // console signals it cannot deliver. Keep waiting for it either way.
      }
    }
  });
}

child.on("error", (error) => fail(error.message));

child.on("exit", (code, signal) => {
  for (const forwarded of FORWARDED) {
    process.removeAllListeners(forwarded);
  }

  // Exiting 1 on a signal would make Ctrl+C read as a build failure to whatever
  // is watching the status, and would lose which signal stopped the build.
  if (signal) {
    process.kill(process.pid, signal);

    // Re-raising is only fatal while the disposition still is, and Node ignores
    // some signals with no way to reset that from JS. Returning here would then
    // drain the loop and exit 0, reporting a signalled build as a success.
    const number = constants.signals[signal];
    process.exit(number === undefined ? 1 : 128 + number);
  }

  process.exit(code === null ? 1 : code);
});
