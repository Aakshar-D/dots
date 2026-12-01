import { waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { ServerInfo } from "@/api/types";
import { backend } from "@/test/backend";

import { fileUri, protocolLanguage, sanitizeHtml, serverFor, startHelp } from "./lsp";

const RUST: ServerInfo = { id: "rust", name: "rust-analyzer", languages: ["rust"], found: true };
const TS: ServerInfo = {
  id: "typescript",
  name: "TypeScript language server",
  languages: ["javascript", "typescript", "tsx"],
  found: false,
};

describe("a file's address for a language server", () => {
  it("keeps a Windows drive and escapes the rest", () => {
    expect(fileUri("C:\\work\\my app")).toBe("file:///C:/work/my%20app");
    expect(fileUri("C:/work/app/src/main.rs")).toBe("file:///C:/work/app/src/main.rs");
    expect(fileUri("/Users/ann/app/a#b.rs")).toBe("file:///Users/ann/app/a%23b.rs");
    // A doubled or trailing slash makes no empty part.
    expect(fileUri("/Users/ann//app/")).toBe("file:///Users/ann/app");
  });
});

describe("the server of a file", () => {
  it("is found by the file's language", () => {
    expect(serverFor("src/main.rs", [TS, RUST])).toBe(RUST);
    expect(serverFor("ui/App.tsx", [TS, RUST])).toBe(TS);
    expect(serverFor("README.md", [TS, RUST])).toBeNull();
    expect(serverFor("LICENSE", [TS, RUST])).toBeNull();
  });

  it("is told the file's language by the protocol's own names", () => {
    expect(protocolLanguage("a/main.rs")).toBe("rust");
    expect(protocolLanguage("a.ts")).toBe("typescript");
    expect(protocolLanguage("a.tsx")).toBe("typescriptreact");
    expect(protocolLanguage("a.mjs")).toBe("javascript");
    expect(protocolLanguage("a.JSX")).toBe("javascriptreact");
    expect(protocolLanguage("a.py")).toBe("python");
    expect(protocolLanguage("a.go")).toBe("go");
    expect(protocolLanguage("a.md")).toBeNull();
  });
});

describe("what a language server shows", () => {
  it("loses what could run or load something, and keeps its text", () => {
    const clean = sanitizeHtml(
      '<p onclick="steal()">Adds <code>a</code> to <b style="x">b</b>.</p>' +
        "<script>steal()</script><iframe src=\"https://x\"></iframe>" +
        '<a href="javascript:steal()">bad</a><a href="https://docs.rs/x">docs</a>' +
        '<img src="data:text/html,x" onerror="steal()">',
    );
    expect(clean).not.toMatch(/script|iframe|onclick|onerror|javascript:|style=|data:/i);
    expect(clean).toContain("<code>a</code>");
    expect(clean).toContain('<a href="https://docs.rs/x">docs</a>');
    expect(clean).toContain("<a>bad</a>");
  });
});

/// A started session of rust-analyzer for the sol `d1`, and what the core was sent.
async function start(onExit = vi.fn()) {
  backend.on("lsp_start", () => "L1");
  backend.on("lsp_send", () => null);
  backend.on("lsp_stop", () => null);
  const session = await startHelp("d1", RUST, "C:/work/app", onExit);
  const sent = () => backend.callsTo("lsp_send").map((a) => JSON.parse(a.message as string));
  return { session, sent, onExit };
}

describe("language help", () => {
  it("starts the server for the sol and greets it with the folder", async () => {
    const { sent } = await start();
    expect(backend.callsTo("lsp_start")).toEqual([{ dotId: "d1", server: "rust" }]);
    await waitFor(() => expect(sent()).toHaveLength(1));
    const [hello] = sent();
    expect(hello.method).toBe("initialize");
    expect(hello.params.rootUri).toBe("file:///C:/work/app");
    expect(backend.callsTo("lsp_send")[0]!.id).toBe("L1");
  });

  it("hears its own server and no other", async () => {
    const { sent } = await start();
    await waitFor(() => expect(sent()).toHaveLength(1));
    const { id } = sent()[0];
    const answer = JSON.stringify({ jsonrpc: "2.0", id, result: { capabilities: {} } });
    // Another server's answer with the same number is not this one's.
    backend.emit("lsp", { kind: "message", id: "other", message: answer });
    await new Promise((r) => setTimeout(r, 50));
    expect(sent()).toHaveLength(1);
    backend.emit("lsp", { kind: "message", id: "L1", message: answer });
    // Greeted back, the client says it is ready.
    await waitFor(() => expect(sent().some((m) => m.method === "initialized")).toBe(true));
  });

  it("gives an editor its help for a file the server reads, and none for another", async () => {
    const { session } = await start();
    expect(session.extensionFor("src/main.rs")).toBeTruthy();
    expect(session.extensionFor("README.md")).toBeNull();
    expect(session.extensionFor("ui/App.tsx")).toBeNull();
  });

  it("ends the server when stopped, once", async () => {
    const { session, onExit } = await start();
    session.stop();
    session.stop();
    await waitFor(() => expect(backend.callsTo("lsp_stop")).toEqual([{ id: "L1" }]));
    // Its end, told afterwards, is no news.
    backend.emit("lsp", { kind: "exit", id: "L1" });
    expect(onExit).not.toHaveBeenCalled();
  });

  it("says when the server ended by itself", async () => {
    const { onExit } = await start();
    backend.emit("lsp", { kind: "exit", id: "other" });
    expect(onExit).not.toHaveBeenCalled();
    backend.emit("lsp", { kind: "exit", id: "L1" });
    expect(onExit).toHaveBeenCalledTimes(1);
    backend.emit("lsp", { kind: "exit", id: "L1" });
    expect(onExit).toHaveBeenCalledTimes(1);
    // Nothing is left to stop.
    expect(backend.callsTo("lsp_stop")).toHaveLength(0);
  });

  it("starts nothing when the person says no", async () => {
    backend.on("lsp_start", () => {
      throw { kind: "cancelled", message: "no language server was started" };
    });
    await expect(startHelp("d1", RUST, "C:/work/app", vi.fn())).rejects.toMatchObject({
      kind: "cancelled",
    });
    expect(backend.callsTo("lsp_send")).toHaveLength(0);
  });
});
