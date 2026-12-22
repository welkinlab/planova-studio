import { describe, expect, it } from "vitest";
import { invokeBackend, isTauriRuntime } from "./backend";
import type { BobEvalPayload, BobPresetTemplate, BobStatus, ScenePayload } from "../types";

describe("backend browser fallback adapter", () => {
  it("reports non-Tauri runtime in jsdom", () => {
    expect(isTauriRuntime()).toBe(false);
  });

  it("loads sample apartment and supports wall editing with undo/redo", async () => {
    const initial = await invokeBackend<ScenePayload>("load_sample_apartment");
    expect(initial.document.walls.length).toBeGreaterThanOrEqual(6);
    expect(initial.meshes.length).toBeGreaterThanOrEqual(8);

    const beforeCount = initial.document.walls.length;
    const afterAdd = await invokeBackend<ScenePayload>("add_wall", {
      args: { start_x: 0, start_y: 0, end_x: 2, end_y: 0, thickness_m: 0.2 },
    });
    expect(afterAdd.document.walls.length).toBe(beforeCount + 1);

    const afterUndo = await invokeBackend<ScenePayload>("undo_edit");
    expect(afterUndo.document.walls.length).toBe(beforeCount);

    const afterRedo = await invokeBackend<ScenePayload>("redo_edit");
    expect(afterRedo.document.walls.length).toBe(beforeCount + 1);
  });

  it("updates ceiling height and exposes 6 Bob furniture presets", async () => {
    await invokeBackend<ScenePayload>("load_sample_apartment");
    const raised = await invokeBackend<ScenePayload>("set_ceiling_height", { heightM: 3.2 });
    expect(raised.document.meta.default_ceiling_height_m).toBeCloseTo(3.2);

    const status = await invokeBackend<BobStatus>("bob_status");
    expect(status.available).toBe(true);
    expect(status.bundled).toBe(true);

    const presets = await invokeBackend<BobPresetTemplate[]>("bob_presets");
    expect(presets).toHaveLength(6);

    const evalRes = await invokeBackend<BobEvalPayload>("bob_eval_model", {
      args: { script: presets[0].script },
    });
    expect(evalRes.ok).toBe(true);
  });
});
