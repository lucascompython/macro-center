import { Channel, invoke } from "@tauri-apps/api/core";
import { confirm, message } from "@tauri-apps/plugin-dialog";
import type { MacroProjectData, MacroValue } from "$lib/types";

type Values = Record<string, MacroValue>;
type Update = { snapshot: Values } | { persistent: Values } | { stopped: true } | { error: string };
const prefix = "macro-center:persistent:";

// Keep the editor's existing per-origin storage. The worker reads its own
// in-memory values during execution, including when the window is hidden.
function loadPersistent(): Values {
  const values: Values = Object.create(null);
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (!key?.startsWith(prefix)) continue;
    try {
      values[key.slice(prefix.length)] = JSON.parse(localStorage.getItem(key)!);
    } catch {
      // Invalid stored values fall back to the project's defaults.
    }
  }
  return values;
}

export class MacroRunner {
  private generation = 0;
  private pending = Promise.resolve();

  constructor(
    private readonly onSnapshot: (values: Values) => void,
    private readonly onError: (message: string) => void,
    private readonly onStop: () => void,
    private readonly onArmed: () => void,
  ) {}

  start(project: MacroProjectData, imported = false, startup = false) {
    const generation = ++this.generation;
    // Snapshot the same JSON that Tauri receives. Editor proxies and UI-only
    // callbacks cannot be copied with structuredClone.
    let snapshot: MacroProjectData;
    try {
      snapshot = JSON.parse(JSON.stringify(project));
    } catch (error) {
      this.onError(`Could not prepare project: ${String(error)}`);
      this.onStop();
      return this.pending;
    }
    this.pending = this.pending
      .then(async () => {
        if (generation !== this.generation) return;
        if (imported) {
          const hasShell = (graph: Pick<MacroProjectData, "nodes">) =>
            graph.nodes.some((node) => node.type === "shellCommandNode");
          if (hasShell(snapshot) || snapshot.submacros?.some(hasShell)) {
            const accepted = await confirm(
              "This imported project contains shell commands that can run programs and change files with your permissions. Only run it if you trust its source.",
              { title: "Run imported commands?", kind: "warning", okLabel: "Run project" },
            );
            if (generation !== this.generation) return;
            if (!accepted) {
              this.onStop();
              return;
            }
          }
        }
        const report = await invoke<{ blocked: boolean; summary: string }>(
          "project_compatibility",
          { project: snapshot },
        );
        if (generation !== this.generation) return;
        if (report.blocked) {
          this.onError(report.summary);
          this.onStop();
          if (startup)
            await message(report.summary, { title: "Cannot arm this project", kind: "error" });
          return;
        }
        const updates = new Channel<Update>();
        let stopped = false;
        updates.onmessage = (update) => {
          if ("persistent" in update) {
            try {
              for (const name in update.persistent) {
                localStorage.setItem(prefix + name, JSON.stringify(update.persistent[name]));
              }
            } catch (error) {
              this.onError(String(error));
            }
          } else if (generation === this.generation) {
            if ("snapshot" in update) this.onSnapshot(update.snapshot);
            else if ("error" in update) this.onError(update.error);
            else {
              stopped = true;
              this.onStop();
            }
          }
        };
        await invoke("start_macros", { project: snapshot, persistent: loadPersistent(), updates });
        if (!stopped && generation === this.generation) this.onArmed();
      })
      .catch((error) => {
        if (generation === this.generation) {
          this.onError(String(error));
          this.onStop();
        }
      });
    return this.pending;
  }

  cleanup() {
    this.generation++;
    this.pending = this.pending
      .then(() => invoke<void>("stop_macros"))
      .catch((error) => {
        this.onError(String(error));
      });
    return this.pending;
  }
}
