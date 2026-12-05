import type { CommandError, ProjectKind, ProjectSummary, TemplateId } from "../bindings";

/** Result of a backend call, flattened so stores never touch `status`. */
export type Outcome<T> = { ok: true; data: T } | { ok: false; error: CommandError };

export type Raw<T> = { status: "ok"; data: T } | { status: "error"; error: CommandError };

/** Unwraps a bindings result; thrown runtime errors become a CommandError too. */
export async function call<T>(p: Promise<Raw<T>>): Promise<Outcome<T>> {
  try {
    const r = await p;
    return r.status === "ok" ? { ok: true, data: r.data } : { ok: false, error: r.error };
  } catch (e) {
    return { ok: false, error: { message: e instanceof Error ? e.message : String(e), fieldErrors: [] } };
  }
}

export const TEMPLATE_LABELS: Record<TemplateId, string> = {
  "tauri-vue": "Rust + Tauri 2 + Vue 3 + TypeScript",
  godot: "Godot 4 + GDScript",
  existing: "Imported folder",
};

/** The New Project dialog's choices, in order. */
export const KIND_LABELS: Record<ProjectKind, { name: string; stack: string; hint: string }> = {
  app: {
    name: "App",
    stack: "Rust + Tauri 2 + Vue 3 + TypeScript",
    hint: "A desktop app with windows, forms and lists.",
  },
  threeGame: {
    name: "three.js game",
    stack: "three.js + Tauri 2 + Vue 3 + TypeScript",
    hint: "A 3D game in a full-window canvas, with a game loop, keyboard input and a model loader.",
  },
  godotGame: {
    name: "Godot game",
    stack: "Godot 4 + GDScript",
    hint: "A 2D or 3D game made with the Godot engine. Needs Godot 4.3 or newer.",
  },
};

/** What a project card or header says the project is. */
export function projectLabel(p: Pick<ProjectSummary, "kind" | "templateId">): string {
  return p.kind === "threeGame" ? KIND_LABELS.threeGame.stack : TEMPLATE_LABELS[p.templateId];
}
