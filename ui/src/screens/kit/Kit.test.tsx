import { screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { KitPicks } from "@/api/types";
import { backend } from "@/test/backend";
import { sample } from "@/test/fixtures";
import { renderApp } from "@/test/render";

const FILE = "C:/shared/acme-eng.sage-kit.json";
const section = () => screen.findByRole("group", { name: "Team kit" });

/// Opens Settings → Account and the kit dialog behind the button `name`.
async function dialogOf(name: string) {
  const rendered = renderApp("/settings/account");
  await rendered.user.click(within(await section()).getByRole("button", { name }));
  return { user: rendered.user, dialog: await screen.findByRole("dialog") };
}

describe("Team kit, opening one", () => {
  it("installs nothing until the signer is trusted, and code only when allowed by name", async () => {
    const offer = sample.kitOffer;
    backend.on("dialog_open", () => FILE);
    backend.on("kit_open", () => offer);
    backend.on("kit_install", () => sample.kitInstalled);
    const { user, dialog } = await dialogOf("Open a kit");
    const install = within(dialog).getByRole("button", { name: "Install" });
    expect(install).toBeDisabled();

    await user.click(within(dialog).getByRole("button", { name: "Choose a kit file" }));
    // Who signed it, by the Sage ID, and that this signer is new for a team that has one.
    expect(await within(dialog).findByText(offer.signer_fingerprint)).toBeVisible();
    expect(within(dialog).getByText(/This signer is new/)).toBeVisible();
    expect(within(dialog).getByText(/Anyone can write any name/)).toBeVisible();
    // What it holds is there to read.
    const holds = within(dialog).getByRole("region", { name: "What the kit holds" });
    expect(within(holds).getByText(/release-notes \(1 files\)/)).toBeVisible();
    expect(within(holds).getByText(/github: https:\/\/api\.githubcopilot\.com\/mcp/)).toBeVisible();
    expect(backend.callsTo("kit_install")).toEqual([]);
    expect(install).toBeDisabled();

    await user.click(within(dialog).getByLabelText(/My admin read this Sage ID to me/));
    expect(install).toBeEnabled();
    await user.click(within(dialog).getByLabelText(/Allow app files/));
    await user.click(install);

    const result = await within(dialog).findByRole("region", { name: "Result" });
    expect(backend.callsTo("kit_install")).toEqual([
      {
        path: FILE,
        answer: {
          hash: offer.hash,
          signer_key: offer.signer_key,
          trust_signer: true,
          run: ["app:files"],
        },
      },
    ]);
    expect(within(result).getByRole("list", { name: "Installed" })).toHaveTextContent(
      "skill release-notes",
    );
    expect(within(result).getByRole("list", { name: "Waiting for you" })).toHaveTextContent(
      "app files",
    );
    expect(within(result).getByRole("list", { name: "Left out" })).toHaveTextContent(
      "yours was left as it is",
    );
    expect(within(result).getByText(/GITHUB_TOKEN/)).toBeVisible();
  });

  it("does not run code the person did not tick", async () => {
    backend.on("dialog_open", () => FILE);
    backend.on("kit_open", () => sample.kitOffer);
    backend.on("kit_install", () => sample.kitInstalled);
    const { user, dialog } = await dialogOf("Open a kit");
    await user.click(within(dialog).getByRole("button", { name: "Choose a kit file" }));
    await user.click(await within(dialog).findByLabelText(/My admin read this Sage ID to me/));
    await user.click(within(dialog).getByRole("button", { name: "Install" }));
    await within(dialog).findByRole("region", { name: "Result" });
    const [call] = backend.callsTo("kit_install");
    expect((call.answer as { run: string[] }).run).toEqual([]);
  });

  it("refuses a kit older than the installed one, whoever signed it", async () => {
    backend.on("dialog_open", () => FILE);
    backend.on("kit_open", () => ({ ...sample.kitOfferFirst, state: "older", last_seq: 5 }));
    const { user, dialog } = await dialogOf("Open a kit");
    await user.click(within(dialog).getByRole("button", { name: "Choose a kit file" }));
    expect(await within(dialog).findByText(/older than kit #5/)).toBeVisible();
    expect(within(dialog).getByText(/You said before that this signer is your admin/)).toBeVisible();
    expect(within(dialog).getByRole("button", { name: "Install" })).toBeDisabled();
  });

  it("shows why a file is no kit", async () => {
    backend.on("dialog_open", () => FILE);
    backend.on("kit_open", () => {
      throw { kind: "invalid", message: "the kit is not signed by the owner or an admin" };
    });
    const { user, dialog } = await dialogOf("Open a kit");
    await user.click(within(dialog).getByRole("button", { name: "Choose a kit file" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("not signed");
    expect(within(dialog).getByRole("button", { name: "Install" })).toBeDisabled();
  });
});

describe("Team kit, making one", () => {
  const skill = sample.library.find((item) => item.kind === "skill" && item.owner_id === null)!;
  const name = sample.kitDraft.leaks[0];

  it("saves only after the check, and a name of this PC only after a yes", async () => {
    backend.on("library_list", () => sample.library);
    // The core's answer: the name stays in the way until the picks let it through.
    backend.on("kit_draft", (args) => {
      const picks = args.picks as KitPicks;
      return {
        ...sample.kitDraft,
        problems: [],
        leaks: [{ ...name, allowed: picks.allowed.length > 0 }],
      };
    });
    backend.on("dialog_save", () => "C:/out/acme-eng");
    backend.on("kit_save", () => sample.kitSaved);
    const { user, dialog } = await dialogOf("Make a kit");
    const save = within(dialog).getByRole("button", { name: "Sign and save" });
    const check = within(dialog).getByRole("button", { name: "Check the kit" });
    // Nothing to check without a team id, nothing to save without a check.
    expect(check).toBeDisabled();
    expect(save).toBeDisabled();

    await user.type(within(dialog).getByPlaceholderText("acme-eng"), "acme-eng");
    const skills = await within(dialog).findByRole("group", { name: "Skills" });
    await user.click(await within(skills).findByLabelText(skill.name));
    await user.click(check);

    const found = await within(dialog).findByRole("list", {
      name: "What this kit would give away",
    });
    expect(found).toHaveTextContent("context house-rules holds this PC's user name: asha");
    expect(save).toBeDisabled();
    await user.click(within(found).getByLabelText(/Let it through/));
    expect(await within(dialog).findByText(/Nothing of this PC is in the kit/)).toBeVisible();
    expect(save).toBeEnabled();

    // A change after the check: the kit must be checked again before it is saved.
    await user.type(within(dialog).getByPlaceholderText(/What every sol/), "Ask first.");
    expect(save).toBeDisabled();
    await user.click(check);
    await within(dialog).findByText(/Nothing of this PC is in the kit/);
    await user.click(save);

    const saved = await within(dialog).findByRole("region", { name: "Saved" });
    expect(within(saved).getByText(sample.kitSaved.signer)).toBeVisible();
    const [call] = backend.callsTo("kit_save");
    expect(call.path).toBe("C:/out/acme-eng.sage-kit.json");
    expect(call.picks).toEqual({
      org_id: "acme-eng",
      skills: [{ name: skill.name, required: false }],
      plugins: [],
      apps: [],
      context: [{ name: "house-rules", required: false, text: "Ask first." }],
      env: [],
      sols: [],
      allowed: [{ place: name.place, kind: name.kind, shown: name.shown }],
    });
  });

  it("cannot let a secret through, and never shows it", async () => {
    backend.on("library_list", () => sample.library);
    backend.on("kit_draft", () => sample.kitDraft);
    const { user, dialog } = await dialogOf("Make a kit");
    await user.type(within(dialog).getByPlaceholderText("acme-eng"), "acme-eng");
    await user.click(within(dialog).getByRole("button", { name: "Check the kit" }));
    const found = await within(dialog).findByRole("list", {
      name: "What this kit would give away",
    });
    expect(found).toHaveTextContent("holds what reads as a secret");
    expect(found).toHaveTextContent("Take it out. Nothing lets this through.");
    // One box only: the name's. The secret has none.
    expect(within(found).getAllByRole("checkbox")).toHaveLength(1);
    expect(within(dialog).getByText("the Library has no skill named gone")).toBeVisible();
    expect(within(dialog).getByRole("button", { name: "Sign and save" })).toBeDisabled();
    expect(backend.callsTo("kit_save")).toEqual([]);
  });
});
