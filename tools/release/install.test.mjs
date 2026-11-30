// The install commands of the README (`install.ps1`, `install.sh`) against a manifest made as
// a release makes it: each must find the file for its platform, whatever the version. Run with
// `node --test tools/release/install.test.mjs`. A script whose shell this machine lacks is
// skipped.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(fileURLToPath(import.meta.url), "..", "..", "..");
const releases = "https://github.com/Aakshar-D/dots/releases/download";

/// A manifest as `release.mjs manifest` writes it (pretty-printed, signature before url), for
/// the version `v`, with the platforms `platforms` (name to file).
function manifestFile(v, platforms) {
  const entries = Object.fromEntries(
    Object.entries(platforms).map(([name, file]) => [
      name,
      { signature: "c2lnbmF0dXJl", url: `${releases}/v${v}/${file}` },
    ]),
  );
  const manifest = { version: v, notes: 'Notes with "quotes" and {braces}.', platforms: entries };
  const file = join(mkdtempSync(join(tmpdir(), "sage-install-")), "latest.json");
  writeFileSync(file, JSON.stringify(manifest, null, 2) + "\n");
  return file;
}

const all = (v) => ({
  "windows-x86_64": `Sage_${v}_x64-setup.exe`,
  "windows-aarch64": `Sage_${v}_arm64-setup.exe`,
  "darwin-aarch64": `Sage_${v}_universal.app.tar.gz`,
  "darwin-x86_64": `Sage_${v}_universal.app.tar.gz`,
});

/// Runs `command` as a dry run on the manifest `file`; undefined when the shell is missing.
function dryRun(command, args, file, env = {}) {
  const run = spawnSync(command, args, {
    cwd: root,
    encoding: "utf8",
    env: { ...process.env, SAGE_DRY_RUN: "1", SAGE_MANIFEST_FILE: file, ...env },
  });
  if (run.error?.code === "ENOENT") return undefined;
  return { status: run.status, out: `${run.stdout}${run.stderr}`.trim() };
}

test("the Mac command finds the app of whatever version is newest", (t) => {
  for (const v of ["0.5.4", "1.12.0"]) {
    const run = dryRun("sh", ["install.sh"], manifestFile(v, all(v)));
    if (!run) return t.skip("no sh here");
    assert.equal(run.status, 0, run.out);
    assert.equal(run.out, `Sage ${v}: ${releases}/v${v}/Sage_${v}_universal.app.tar.gz`);
  }
});

test("the Mac command installs nothing from a release without a Mac app, or from elsewhere", (t) => {
  const none = dryRun(
    "sh",
    ["install.sh"],
    manifestFile("0.5.4", { "windows-x86_64": "Sage_0.5.4_x64-setup.exe" }),
  );
  if (!none) return t.skip("no sh here");
  assert.notEqual(none.status, 0);
  assert.match(none.out, /has no Mac app/);

  const file = manifestFile("0.5.4", all("0.5.4"));
  const text = JSON.stringify({
    version: "0.5.4",
    platforms: {
      "darwin-aarch64": { signature: "x", url: "https://example.com/Sage.app.tar.gz" },
      "darwin-x86_64": { signature: "x", url: "https://example.com/Sage.app.tar.gz" },
    },
  });
  writeFileSync(file, text);
  const elsewhere = dryRun("sh", ["install.sh"], file);
  assert.notEqual(elsewhere.status, 0);
  assert.match(elsewhere.out, /outside https:\/\/github\.com\/Aakshar-D\/dots\/releases/);
});

const powershell = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "install.ps1"];

test("the Windows command finds the installer for the PC's processor", (t) => {
  const v = "1.12.0";
  const file = manifestFile(v, all(v));
  const x64 = dryRun("powershell", powershell, file, { SAGE_ARCH: "x64" });
  if (!x64) return t.skip("no powershell here");
  assert.equal(x64.status, 0, x64.out);
  assert.equal(x64.out, `Sage ${v}: ${releases}/v${v}/Sage_${v}_x64-setup.exe`);
  const arm = dryRun("powershell", powershell, file, { SAGE_ARCH: "arm64" });
  assert.equal(arm.out, `Sage ${v}: ${releases}/v${v}/Sage_${v}_arm64-setup.exe`);

  // A release without the ARM64 installer gives an ARM64 PC the x64 one, which runs there.
  const only = manifestFile(v, { "windows-x86_64": `Sage_${v}_x64-setup.exe` });
  const fallback = dryRun("powershell", powershell, only, { SAGE_ARCH: "arm64" });
  assert.equal(fallback.out, `Sage ${v}: ${releases}/v${v}/Sage_${v}_x64-setup.exe`);
});

test("the Windows command, run as the README gives it, leaves the PowerShell as it was", (t) => {
  const file = manifestFile("0.5.4", all("0.5.4"));
  const piped = [
    "-NoProfile",
    "-Command",
    'Get-Content -Raw install.ps1 | iex; "left: $ErrorActionPreference $($null -eq $manifest)"',
  ];
  const run = dryRun("powershell", piped, file, { SAGE_ARCH: "x64" });
  if (!run) return t.skip("no powershell here");
  assert.equal(run.status, 0, run.out);
  assert.match(run.out, /^Sage 0\.5\.4: \S+x64-setup\.exe\s+left: Continue True$/);
});

test("the Windows command runs nothing from outside this repository's releases", (t) => {
  const file = manifestFile("0.5.4", all("0.5.4"));
  writeFileSync(
    file,
    JSON.stringify({
      version: "0.5.4",
      platforms: { "windows-x86_64": { signature: "x", url: "https://example.com/setup.exe" } },
    }),
  );
  const run = dryRun("powershell", powershell, file, { SAGE_ARCH: "x64" });
  if (!run) return t.skip("no powershell here");
  assert.notEqual(run.status, 0);
  assert.match(run.out, /outside https:\/\/github\.com\/Aakshar-D\/dots\/releases/);
});

/// A stand-in for the installer: it starts a program that outlives it by `seconds`, as the
/// installer's last step starts Sage, and ends with `code`.
function standIn(code, seconds) {
  const file = join(mkdtempSync(join(tmpdir(), "sage-install-")), "setup.cmd");
  const lines = ["@echo off", `start "" /b ping -n ${seconds} 127.0.0.1 >nul`, `exit ${code}`];
  writeFileSync(file, lines.join("\r\n") + "\r\n");
  return file;
}

/// Runs the whole command, the install too, with `installer` in the installer's place.
function install(installer) {
  const v = "1.12.0";
  const env = { SAGE_ARCH: "x64", SAGE_DRY_RUN: "", SAGE_INSTALLER_FILE: installer };
  const started = Date.now();
  const run = dryRun("powershell", powershell, manifestFile(v, all(v)), env);
  return run && { ...run, seconds: (Date.now() - started) / 1000 };
}

test("the Windows command says Sage is installed when the installer ends, not when what it started ends", (t) => {
  if (process.platform !== "win32") return t.skip("the install itself needs Windows");
  const run = install(standIn(0, 40));
  if (!run) return t.skip("no powershell here");
  assert.equal(run.status, 0, run.out);
  assert.match(run.out, /The installer is open[\s\S]*Sage 1\.12\.0 is installed/);
  assert.ok(run.seconds < 25, `waited ${run.seconds} s: for the program the installer started`);
});

test("the Windows command says so when the installer was closed or failed", (t) => {
  if (process.platform !== "win32") return t.skip("the install itself needs Windows");
  const closed = install(standIn(1, 1));
  if (!closed) return t.skip("no powershell here");
  assert.notEqual(closed.status, 0);
  assert.match(closed.out, /closed before it finished, so Sage was not installed/);
  assert.doesNotMatch(closed.out, /is installed\./);

  const failed = install(standIn(3, 1));
  assert.notEqual(failed.status, 0);
  assert.match(failed.out, /The installer ended with code 3/);
});

test("the Mac command, cut short on its way through `curl ... | sh`, runs nothing", (t) => {
  const script = readFileSync(join(root, "install.sh"), "utf8");
  const file = manifestFile("0.5.4", all("0.5.4"));
  const env = { ...process.env, SAGE_DRY_RUN: "1", SAGE_MANIFEST_FILE: file };
  const piped = (input) => spawnSync("sh", [], { cwd: root, encoding: "utf8", env, input });
  const whole = piped(script);
  if (whole.error?.code === "ENOENT") return t.skip("no sh here");
  assert.match(whole.stdout, /^Sage 0\.5\.4: /, whole.stderr);
  // From the first line of `main` to the line before the one that calls it.
  const lines = script.split("\n");
  const first = lines.findIndex((line) => line.startsWith("main() {")) + 1;
  const last = lines.lastIndexOf("main");
  assert.ok(first > 0 && last > first, "install.sh no longer has `main() {` and a last `main`");
  for (let cut = first; cut <= last; cut += 7) {
    const run = piped(lines.slice(0, cut).join("\n") + "\n");
    assert.equal(run.stdout, "", `cut after line ${cut}, it still ran:\n${run.stdout}`);
  }
});

test("the Mac command, stopped half way through a replacement, puts the old Sage back", (t) => {
  const script = readFileSync(join(root, "install.sh"), "utf8");
  const cleanup = /^cleanup\(\) \{\n[\s\S]*?\n\}\n/m.exec(script)?.[0];
  assert.ok(cleanup, "install.sh no longer has `cleanup() {`");
  const dir = mkdtempSync(join(tmpdir(), "sage-install-")).replaceAll("\\", "/");
  mkdirSync(join(dir, "work"));
  mkdirSync(join(dir, "Apps", "Sage.app"), { recursive: true });
  writeFileSync(join(dir, "Apps", "Sage.app", "version"), "old");
  // The script's own steps up to the old Sage being set aside, then an end as Ctrl+C gives.
  const steps = [
    "set -eu",
    `work="${dir}/work"; target="${dir}/Apps"; name="Sage.app"; old=""`,
    cleanup,
    "trap cleanup EXIT",
    'mv "$target/$name" "$work/old.app"',
    'old="$work/old.app"',
    "exit 130",
  ];
  const run = spawnSync("sh", [], { encoding: "utf8", input: steps.join("\n") + "\n" });
  if (run.error?.code === "ENOENT") return t.skip("no sh here");
  assert.equal(run.status, 130, run.stderr);
  assert.equal(readFileSync(join(dir, "Apps", "Sage.app", "version"), "utf8"), "old");
  assert.equal(existsSync(join(dir, "work")), false, "the work folder was left behind");
});
