import { describe, expect, it } from "vitest";

import { languageLabel, languageOf, loadLanguage } from "./languages";

describe("a file's language", () => {
  it("comes from its extension, whatever its case and folder", () => {
    expect(languageOf("src/main.rs")).toBe("rust");
    expect(languageOf("ui/src/App.TSX")).toBe("tsx");
    expect(languageOf("a.b/notes.md")).toBe("markdown");
    expect(languageOf("deploy.yml")).toBe("yaml");
    expect(languageOf("script.ps1")).toBe("powershell");
  });

  it("comes from the whole name for files without a telling extension", () => {
    expect(languageOf("Dockerfile")).toBe("dockerfile");
    expect(languageOf("Cargo.lock")).toBe("toml");
    expect(languageOf(".env")).toBe("properties");
    expect(languageOf("config/.env.local")).toBe("properties");
  });

  it("is plain text when nothing tells", () => {
    expect(languageOf("LICENSE")).toBeNull();
    expect(languageOf("photo.xyz")).toBeNull();
    // The dot is in the folder's name, not the file's.
    expect(languageOf("v1.2/notes")).toBeNull();
    expect(languageLabel(null)).toBe("Plain text");
    expect(languageLabel("csharp")).toBe("C#");
  });

  it("loads a modern and an older language's support", async () => {
    expect(await loadLanguage("rust")).toBeTruthy();
    expect(await loadLanguage("toml")).toBeTruthy();
  });
});
