// Which language a file is, by its name, and the editor's support for it. Each language's
// code loads when a file of that language is first opened.
import type { Extension } from "@codemirror/state";
import type { StreamParser } from "@codemirror/language";

type Language = { label: string; load: () => Promise<Extension> };

/// A language the editor colours with one of CodeMirror's older stream modes.
function stream(label: string, parser: () => Promise<StreamParser<unknown>>): Language {
  return {
    label,
    load: async () => {
      const [{ StreamLanguage }, mode] = await Promise.all([
        import("@codemirror/language"),
        parser(),
      ]);
      return StreamLanguage.define(mode);
    },
  };
}

const javascript = (label: string, config: { jsx?: boolean; typescript?: boolean }): Language => ({
  label,
  load: async () => (await import("@codemirror/lang-javascript")).javascript(config),
});

const clike = (label: string, name: "c" | "cpp" | "java" | "csharp" | "kotlin"): Language =>
  stream(label, async () => (await import("@codemirror/legacy-modes/mode/clike"))[name]);

const LANGUAGES = {
  javascript: javascript("JavaScript", { jsx: true }),
  typescript: javascript("TypeScript", { typescript: true }),
  tsx: javascript("TypeScript JSX", { jsx: true, typescript: true }),
  rust: { label: "Rust", load: async () => (await import("@codemirror/lang-rust")).rust() },
  python: { label: "Python", load: async () => (await import("@codemirror/lang-python")).python() },
  json: { label: "JSON", load: async () => (await import("@codemirror/lang-json")).json() },
  markdown: {
    label: "Markdown",
    load: async () => (await import("@codemirror/lang-markdown")).markdown(),
  },
  html: { label: "HTML", load: async () => (await import("@codemirror/lang-html")).html() },
  css: { label: "CSS", load: async () => (await import("@codemirror/lang-css")).css() },
  yaml: { label: "YAML", load: async () => (await import("@codemirror/lang-yaml")).yaml() },
  toml: stream("TOML", async () => (await import("@codemirror/legacy-modes/mode/toml")).toml),
  shell: stream("Shell", async () => (await import("@codemirror/legacy-modes/mode/shell")).shell),
  powershell: stream(
    "PowerShell",
    async () => (await import("@codemirror/legacy-modes/mode/powershell")).powerShell,
  ),
  go: stream("Go", async () => (await import("@codemirror/legacy-modes/mode/go")).go),
  c: clike("C", "c"),
  cpp: clike("C++", "cpp"),
  java: clike("Java", "java"),
  csharp: clike("C#", "csharp"),
  kotlin: clike("Kotlin", "kotlin"),
  sql: stream("SQL", async () => (await import("@codemirror/legacy-modes/mode/sql")).standardSQL),
  xml: stream("XML", async () => (await import("@codemirror/legacy-modes/mode/xml")).xml),
  ruby: stream("Ruby", async () => (await import("@codemirror/legacy-modes/mode/ruby")).ruby),
  lua: stream("Lua", async () => (await import("@codemirror/legacy-modes/mode/lua")).lua),
  dockerfile: stream(
    "Dockerfile",
    async () => (await import("@codemirror/legacy-modes/mode/dockerfile")).dockerFile,
  ),
  properties: stream(
    "Properties",
    async () => (await import("@codemirror/legacy-modes/mode/properties")).properties,
  ),
  diff: stream("Diff", async () => (await import("@codemirror/legacy-modes/mode/diff")).diff),
} satisfies Record<string, Language>;

export type LanguageId = keyof typeof LANGUAGES;

const BY_EXTENSION: Record<string, LanguageId> = {
  js: "javascript",
  jsx: "javascript",
  mjs: "javascript",
  cjs: "javascript",
  ts: "typescript",
  mts: "typescript",
  cts: "typescript",
  tsx: "tsx",
  rs: "rust",
  py: "python",
  pyi: "python",
  json: "json",
  jsonc: "json",
  md: "markdown",
  markdown: "markdown",
  html: "html",
  htm: "html",
  vue: "html",
  svelte: "html",
  css: "css",
  yaml: "yaml",
  yml: "yaml",
  toml: "toml",
  sh: "shell",
  bash: "shell",
  zsh: "shell",
  ps1: "powershell",
  psm1: "powershell",
  go: "go",
  c: "c",
  h: "c",
  cc: "cpp",
  cpp: "cpp",
  hpp: "cpp",
  java: "java",
  cs: "csharp",
  kt: "kotlin",
  kts: "kotlin",
  sql: "sql",
  xml: "xml",
  svg: "xml",
  rb: "ruby",
  lua: "lua",
  ini: "properties",
  properties: "properties",
  env: "properties",
  diff: "diff",
  patch: "diff",
};

/// Files known by their whole name, lower case.
const BY_NAME: Record<string, LanguageId> = {
  dockerfile: "dockerfile",
  "cargo.lock": "toml",
  ".gitconfig": "properties",
  ".editorconfig": "properties",
  ".bashrc": "shell",
  ".zshrc": "shell",
};

/// The language of the file `name` (its last path part counts), or null for plain text.
export function languageOf(name: string): LanguageId | null {
  const file = name.slice(name.lastIndexOf("/") + 1).toLowerCase();
  const known = BY_NAME[file];
  if (known) return known;
  // `.env`, `.env.local`: the part after the first dot of a dot file.
  if (file.startsWith(".env")) return "properties";
  const dot = file.lastIndexOf(".");
  if (dot < 0) return null;
  return BY_EXTENSION[file.slice(dot + 1)] ?? null;
}

/// What the status line calls the language.
export function languageLabel(id: LanguageId | null): string {
  return id ? LANGUAGES[id].label : "Plain text";
}

/// The editor's support for the language; its code is fetched on the first call.
export function loadLanguage(id: LanguageId): Promise<Extension> {
  return LANGUAGES[id].load();
}
