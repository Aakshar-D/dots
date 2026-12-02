import { useState } from "react";

import { Button } from "@/components/ui/button";

import { MakeKitDialog } from "./MakeKitDialog";
import { OpenKitDialog } from "./OpenKitDialog";

/// Settings → Account → Team kit (account kit spec §13 and §14): an admin makes a kit file
/// from their own skills, plugins, apps and sols; everyone else opens the file they were given.
export function KitSection() {
  const [dialog, setDialog] = useState<"make" | "open">();
  return (
    <fieldset aria-label="Team kit" className="flex max-w-3xl flex-col gap-3 rounded-lg border p-4">
      <legend className="px-1 text-sm font-semibold">Team kit</legend>
      <p className="text-xs text-muted-foreground">
        A kit carries a team's skills, plugins, apps, rules and sols from an admin to everyone
        else, as one signed file. It never holds a password, a key or a folder of the admin's PC.
      </p>
      <div className="flex flex-wrap gap-2">
        <Button type="button" size="sm" variant="outline" onClick={() => setDialog("open")}>
          Open a kit
        </Button>
        <Button type="button" size="sm" variant="outline" onClick={() => setDialog("make")}>
          Make a kit
        </Button>
      </div>
      {dialog === "make" && <MakeKitDialog onClose={() => setDialog(undefined)} />}
      {dialog === "open" && <OpenKitDialog onClose={() => setDialog(undefined)} />}
    </fieldset>
  );
}
