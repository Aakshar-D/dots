// The events the Rust side emits (apps/dots-app/src/events.rs and tray.rs). Payloads are
// parsed with their schemas before a handler sees them.
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { z } from "zod";

import * as T from "./types";
import type {
  LspEvent,
  RuntimeEvent,
  Status,
  TerminalEvent,
  UpdateNote,
  VoiceEvent,
} from "./types";

// Runtime events are tagged by `type`, voice events by `kind`.
const Typed = z.union([
  z.object({ type: z.string() }).transform((t) => t.type),
  z.object({ kind: z.string() }).transform((t) => t.kind),
]);

function parse<S extends z.ZodType>(event: string, schema: S, payload: unknown) {
  const parsed = schema.safeParse(payload);
  if (parsed.success) return parsed.data;
  // The log names the type that arrived, when the payload has one: a newer core can send a
  // type this UI has no schema for, and the issues alone do not say which.
  const typed = Typed.safeParse(payload);
  const of = typed.success ? ` of type "${typed.data}"` : "";
  console.error(`event "${event}"${of} in a shape this UI does not know`, parsed.error.issues);
  return undefined;
}

/// Every runtime event, among them `org_updated` when an org's status, policy or values may
/// have changed (a join, an Update, a Refresh, its timer, a remove). `onInvalid` is called for
/// an event in a shape this UI does not know: the caller cannot patch its caches from it, so it
/// should refetch, as after `onLagged`.
export function onRuntimeEvent(
  handler: (event: RuntimeEvent) => void,
  onInvalid: () => void,
): Promise<UnlistenFn> {
  return listen("runtime", (e) => {
    const event = parse("runtime", T.RuntimeEvent, e.payload);
    if (event) handler(event);
    else onInvalid();
  });
}

/// What the terminals of the Code screen print, and their ends (apps/dots-app/src/terminal.rs).
export function onTerminalEvent(handler: (event: TerminalEvent) => void): Promise<UnlistenFn> {
  return listen("terminal", (e) => {
    const event = parse("terminal", T.TerminalEvent, e.payload);
    if (event) handler(event);
  });
}

/// The messages of the language servers of the Code screen, and their ends.
export function onLspEvent(handler: (event: LspEvent) => void): Promise<UnlistenFn> {
  return listen("lsp", (e) => {
    const event = parse("lsp", T.LspEvent, e.payload);
    if (event) handler(event);
  });
}

/// Events were dropped; refetch everything.
export function onLagged(handler: () => void): Promise<UnlistenFn> {
  return listen("runtime-lagged", () => handler());
}

/// The tray asks for a route, e.g. "/inbox".
export function onNavigate(handler: (path: string) => void): Promise<UnlistenFn> {
  return listen("navigate", (e) => {
    const path = parse("navigate", z.string(), e.payload);
    if (path !== undefined) handler(path);
  });
}

/// The status changed outside the UI (the tray paused or resumed schedules).
export function onStatus(handler: (status: Status) => void): Promise<UnlistenFn> {
  return listen("status", (e) => {
    const status = parse("status", T.Status, e.payload);
    if (status) handler(status);
  });
}

/// Everything Open Dot's voice tells the UI (apps/dots-app/src/voice). `onInvalid` is called
/// for an event in a shape this UI does not know: the caller should read `voice_status` again.
export function onVoice(
  handler: (event: VoiceEvent) => void,
  onInvalid: () => void,
): Promise<UnlistenFn> {
  return listen("voice", (e) => {
    const event = parse("voice", T.VoiceEvent, e.payload);
    if (event) handler(event);
    else onInvalid();
  });
}

/// The update strip changed: an update is ready, a wait began or ended, an install began.
export function onUpdate(handler: (note: UpdateNote) => void): Promise<UnlistenFn> {
  return listen("update", (e) => {
    const note = parse("update", T.UpdateNote, e.payload);
    if (note) handler(note);
  });
}
