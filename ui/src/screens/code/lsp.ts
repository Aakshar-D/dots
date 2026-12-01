// Language help for the Code screen: completions, problems, hover and "go to definition" from
// a language server the app runs in the sol's folder. CodeMirror's client speaks the protocol;
// this file carries its messages to the app and back, and ties a session to its server.
import { languageServerExtensions, LSPClient, type Transport } from "@codemirror/lsp-client";
import type { Extension } from "@codemirror/state";

import { commands } from "@/api/commands";
import { onLspEvent } from "@/api/events";
import type { ServerInfo } from "@/api/types";

import { languageOf } from "./languages";

/// A folder or file path of this PC as the `file:` address a language server names it by.
export function fileUri(path: string): string {
  const parts = path.replace(/\\/g, "/").split("/").filter(Boolean);
  // A Windows drive keeps its colon; everything else is escaped.
  const escaped = parts.map((part, i) =>
    i === 0 && /^[A-Za-z]:$/.test(part) ? part : encodeURIComponent(part),
  );
  return `file:///${escaped.join("/")}`;
}

/// What the protocol calls the language of a file, by its name; null for a file no server of
/// ours reads.
export function protocolLanguage(path: string): string | null {
  const file = path.slice(path.lastIndexOf("/") + 1).toLowerCase();
  const ext = file.slice(file.lastIndexOf(".") + 1);
  if (ext === "jsx") return "javascriptreact";
  switch (languageOf(path)) {
    case "rust":
      return "rust";
    case "javascript":
      return "javascript";
    case "typescript":
      return "typescript";
    case "tsx":
      return "typescriptreact";
    case "python":
      return "python";
    case "go":
      return "go";
    default:
      return null;
  }
}

/// The server that reads the file `path`, among `servers`; null when none does.
export function serverFor(path: string, servers: ServerInfo[]): ServerInfo | null {
  const language = languageOf(path);
  return (language && servers.find((s) => s.languages.includes(language))) || null;
}

const DROPPED = "script, style, iframe, object, embed, link, meta, base, form";

/// The HTML of a hover or a completion's notes, with what could run or load something taken
/// out. A language server shows text from the project and its libraries: not ours to trust.
export function sanitizeHtml(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  for (const el of doc.body.querySelectorAll(DROPPED)) el.remove();
  for (const el of doc.body.querySelectorAll("*")) {
    for (const attr of [...el.attributes]) {
      const name = attr.name.toLowerCase();
      const value = attr.value.replace(/\s/g, "").toLowerCase();
      const address = name === "href" || name === "src" || name === "xlink:href";
      if (name.startsWith("on") || name === "style" || name === "srcdoc") {
        el.removeAttribute(attr.name);
      } else if (address && !/^(https?:|file:|#)/.test(value)) {
        el.removeAttribute(attr.name);
      }
    }
  }
  return doc.body.innerHTML;
}

/// A language server running for the screen.
export type HelpSession = {
  server: ServerInfo;
  /// What to add to the editor of the file `path` (relative to the sol's folder) to give it
  /// the server's help; null for a file the server does not read.
  extensionFor: (path: string) => Extension | null;
  /// Ends the server.
  stop: () => void;
};

/// Starts `server` in the folder `root` of the sol `dotId`. The app asks the person first, the
/// first time in a folder; a no rejects with kind `cancelled`. `onExit` is called when the
/// server ends by itself.
export async function startHelp(
  dotId: string,
  server: ServerInfo,
  root: string,
  onExit: () => void,
): Promise<HelpSession> {
  const handlers = new Set<(message: string) => void>();
  let id: string | null = null;
  // What the server says before its id is known here; it may be this one's first words.
  let early: { id: string; message: string }[] = [];
  let stopped = false;
  const unlisten = await onLspEvent((event) => {
    if (id === null) {
      if (event.kind === "message") early.push(event);
      return;
    }
    if (event.id !== id) return;
    if (event.kind === "message") {
      for (const handler of [...handlers]) handler(event.message);
    } else if (!stopped) {
      stopped = true;
      unlisten();
      client.disconnect();
      onExit();
    }
  });
  const transport: Transport = {
    send(message) {
      if (id === null || stopped) throw new Error("the language server is not running");
      commands.lspSend(id, message).catch(() => {});
    },
    subscribe: (handler) => void handlers.add(handler),
    unsubscribe: (handler) => void handlers.delete(handler),
  };
  const client = new LSPClient({
    rootUri: fileUri(root),
    // A server that is still reading a large project answers slowly at first.
    timeout: 10_000,
    sanitizeHTML: sanitizeHtml,
    extensions: languageServerExtensions(),
  });
  try {
    id = await commands.lspStart(dotId, server.id);
  } catch (e) {
    unlisten();
    throw e;
  }
  client.connect(transport);
  for (const event of early) {
    if (event.id === id) for (const handler of [...handlers]) handler(event.message);
  }
  early = [];

  return {
    server,
    extensionFor(path) {
      const language = protocolLanguage(path);
      if (!language || serverFor(path, [server]) === null) return null;
      return client.plugin(fileUri(`${root}/${path}`), language);
    },
    stop() {
      if (stopped) return;
      stopped = true;
      unlisten();
      client.disconnect();
      if (id !== null) commands.lspStop(id).catch(() => {});
    },
  };
}
