import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { open as tauriOpen } from "@tauri-apps/plugin-dialog";
import type {
  BobEvalPayload,
  BobPresetTemplate,
  BobSceneRenderPayload,
  BobStatus,
  CadLegend,
  CadUnderlay,
  FurnitureProxy,
  InteriorDocument,
  MeshChunk,
  Opening,
  ScenePayload,
  Wall,
} from "../types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function pickDxfFile(): Promise<string | null> {
  if (!isTauriRuntime()) {
    throw new Error("当前为浏览器预览模式，请在桌面端导入本地 DXF/DWG 文件，或直接点击「体验样板房」");
  }
  const selected = await tauriOpen({
    multiple: false,
    filters: [{ name: "CAD 图纸 (DXF / DWG)", extensions: ["dxf", "dwg"] }],
  });
  return typeof selected === "string" ? selected : null;
}

/* ============================================================================
 * Browser-only interactive mock state (used solely when running `pnpm dev`
 * outside Tauri for UI preview / QA; desktop app always invokes Rust backend).
 * ========================================================================== */

function createBoxChunk(
  id: string,
  category: string,
  material_key: string,
  semantic_id: number,
  cx: number,
  cy: number,
  cz: number,
  sx: number,
  sy: number,
  sz: number,
  yawRad = 0
): MeshChunk {
  const hx = sx * 0.5;
  const hy = sy * 0.5;
  const hz = sz * 0.5;
  const ca = Math.cos(yawRad);
  const sa = Math.sin(yawRad);

  const faces: { n: [number, number, number]; v: [number, number, number][] }[] = [
    { n: [0, 0, 1], v: [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]] },
    { n: [0, 0, -1], v: [[-hx, hy, -hz], [hx, hy, -hz], [hx, -hy, -hz], [-hx, -hy, -hz]] },
    { n: [0, -1, 0], v: [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]] },
    { n: [0, 1, 0], v: [[hx, hy, -hz], [-hx, hy, -hz], [-hx, hy, hz], [hx, hy, hz]] },
    { n: [1, 0, 0], v: [[hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz], [hx, -hy, hz]] },
    { n: [-1, 0, 0], v: [[-hx, hy, -hz], [-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz]] },
  ];

  const positions: number[] = [];
  const normals: number[] = [];
  const uvs: number[] = [];
  const indices: number[] = [];
  let base = 0;

  for (const f of faces) {
    const rnx = f.n[0] * ca - f.n[1] * sa;
    const rny = f.n[0] * sa + f.n[1] * ca;
    const rnz = f.n[2];
    for (let k = 0; k < 4; k++) {
      const [lx, ly, lz] = f.v[k];
      positions.push(cx + lx * ca - ly * sa, cy + lx * sa + ly * ca, cz + lz);
      normals.push(rnx, rny, rnz);
      uvs.push(k === 1 || k === 2 ? 1 : 0, k >= 2 ? 1 : 0);
    }
    indices.push(base, base + 1, base + 2, base, base + 2, base + 3);
    base += 4;
  }

  return { element_id: id, category, material_key, semantic_id, positions, normals, uvs, indices };
}

function buildBrowserSamplePayload(): ScenePayload {
  const h = 2.85;
  const walls: Wall[] = [
    { id: "W-001", start: { x: -4.8, y: -3.4 }, end: { x: 4.8, y: -3.4 }, thickness_m: 0.24, height_m: h, role: "structural_column", is_structural: true, layer: "WALL_EXT", material_key: "wall_latex_pearl_white" },
    { id: "W-002", start: { x: 4.8, y: -3.4 }, end: { x: 4.8, y: 3.4 }, thickness_m: 0.24, height_m: h, role: "structural_column", is_structural: true, layer: "WALL_EXT", material_key: "wall_latex_pearl_white" },
    { id: "W-003", start: { x: 4.8, y: 3.4 }, end: { x: -4.8, y: 3.4 }, thickness_m: 0.24, height_m: h, role: "structural_column", is_structural: true, layer: "WALL_EXT", material_key: "wall_latex_pearl_white" },
    { id: "W-004", start: { x: -4.8, y: 3.4 }, end: { x: -4.8, y: -3.4 }, thickness_m: 0.24, height_m: h, role: "structural_column", is_structural: true, layer: "WALL_EXT", material_key: "wall_latex_pearl_white" },
    { id: "W-005", start: { x: -0.6, y: -3.4 }, end: { x: -0.6, y: 3.4 }, thickness_m: 0.16, height_m: h, role: "wall", is_structural: false, layer: "WALL_INT", material_key: "wall_latex_pearl_white" },
    { id: "W-006", start: { x: -4.8, y: 1.2 }, end: { x: -0.6, y: 1.2 }, thickness_m: 0.14, height_m: h, role: "wall", is_structural: false, layer: "WALL_INT", material_key: "wall_latex_pearl_white" },
  ];

  const openings: Opening[] = [
    { id: "O-001", kind: "window", center: { x: 2.1, y: -3.4 }, width_m: 2.8, depth_m: 0.24, sill_height_m: 0.55, height_m: 1.85, yaw_deg: 0, layer: "WINDOW" },
    { id: "O-002", kind: "window", center: { x: -2.7, y: -3.4 }, width_m: 2.0, depth_m: 0.24, sill_height_m: 0.75, height_m: 1.65, yaw_deg: 0, layer: "WINDOW" },
    { id: "O-003", kind: "door", center: { x: -0.6, y: 0.3 }, width_m: 0.16, depth_m: 0.88, sill_height_m: 0, height_m: 2.1, yaw_deg: 90, layer: "DOOR" },
  ];

  const furniture: FurnitureProxy[] = [
    { id: "F-001", label: "客厅三人布艺沙发", kind: "sofa", center: { x: 0.55, y: -1.1 }, size_m: [0.95, 2.55, 0.82], yaw_deg: 0, material_hint: "furn_sofa" },
    { id: "F-002", label: "客厅地毯", kind: "rug", center: { x: 1.9, y: -1.1 }, size_m: [2.4, 3.0, 0.02], yaw_deg: 0, material_hint: "furn_rug" },
    { id: "F-003", label: "客厅茶几", kind: "coffee_table", center: { x: 1.9, y: -1.1 }, size_m: [0.7, 1.3, 0.4], yaw_deg: 0, material_hint: "furn_table" },
    { id: "F-004", label: "悬浮电视柜", kind: "tv_cabinet", center: { x: 3.6, y: -1.1 }, size_m: [0.42, 2.3, 0.45], yaw_deg: 0, material_hint: "furn_cabinet" },
    { id: "F-005", label: "原木四人餐桌", kind: "dining_table", center: { x: 1.2, y: 1.7 }, size_m: [1.5, 0.85, 0.75], yaw_deg: 0, material_hint: "furn_table" },
    { id: "F-006", label: "主卧双人床", kind: "bed_double", center: { x: -3.2, y: -1.2 }, size_m: [1.85, 2.1, 0.92], yaw_deg: 0, material_hint: "furn_bed" },
    { id: "F-007", label: "主卧通顶衣柜", kind: "wardrobe", center: { x: -2.7, y: 0.78 }, size_m: [2.6, 0.6, 2.6], yaw_deg: 0, material_hint: "furn_cabinet" },
  ];

  const doc: InteriorDocument = {
    meta: { name: "现代样板房（一室一厅）", default_ceiling_height_m: h, north_angle_deg: 0, origin_offset_m: [0, 0] },
    rooms: [],
    walls,
    openings,
    furniture,
    cameras: [],
    sun: { azimuth_deg: 158, altitude_deg: 28, color_temp_k: 5200 },
  };

  const underlay: CadUnderlay = {
    wall_lines: walls.flatMap((w) => [w.start.x, w.start.y, w.end.x, w.end.y]),
    opening_lines: [0.7, -3.4, 3.5, -3.4, -3.7, -3.4, -1.7, -3.4],
    furniture_lines: [],
    other_lines: [],
    snap_points: walls.flatMap((w) => [w.start.x, w.start.y, w.end.x, w.end.y]),
  };

  const legends: CadLegend[] = [
    {
      id: "L-01",
      block_name: "SOFA_3S",
      layer: "FURN",
      category: "furniture",
      suggested_label: "客厅三人沙发",
      count: 1,
      size_m: [2.55, 0.95],
      instance_centers: [[0.55, -1.1]],
      preview_lines: [10, 15, 90, 15, 90, 15, 90, 55, 90, 55, 10, 55, 10, 55, 10, 15],
      preview_viewbox: [100, 70],
    },
    {
      id: "L-02",
      block_name: "BED_2P",
      layer: "FURN",
      category: "furniture",
      suggested_label: "主卧双人床",
      count: 1,
      size_m: [1.85, 2.1],
      instance_centers: [[-3.2, -1.2]],
      preview_lines: [15, 10, 85, 10, 85, 10, 85, 90, 85, 90, 15, 90, 15, 90, 15, 10],
      preview_viewbox: [100, 100],
    },
  ];

  return {
    report: null,
    document: doc,
    meshes: rebuildBrowserMeshes(doc),
    cad_underlay: underlay,
    legends,
  };
}

function rebuildBrowserMeshes(doc: InteriorDocument): MeshChunk[] {
  const h = doc.meta.default_ceiling_height_m;
  const chunks: MeshChunk[] = [
    createBoxChunk("FLOOR-001", "floor", "floor_oak_herringbone", 2, 0, 0, -0.07, 9.84, 7.04, 0.14),
    createBoxChunk("CEILING-001", "ceiling", "wall_latex_pearl_white", 3, 0, 0, h + 0.07, 9.84, 7.04, 0.14),
  ];
  for (const w of doc.walls) {
    const dx = w.end.x - w.start.x;
    const dy = w.end.y - w.start.y;
    const len = Math.hypot(dx, dy);
    const yaw = Math.atan2(dy, dx);
    chunks.push(
      createBoxChunk(
        w.id,
        w.role ?? "wall",
        w.material_key,
        1,
        (w.start.x + w.end.x) * 0.5,
        (w.start.y + w.end.y) * 0.5,
        h * 0.5,
        len,
        w.thickness_m,
        h,
        yaw
      )
    );
  }
  for (const f of doc.furniture) {
    chunks.push(
      createBoxChunk(
        f.id,
        f.kind === "rug" ? "rug" : "furniture",
        f.material_hint,
        10,
        f.center.x,
        f.center.y,
        f.size_m[2] * 0.5,
        f.size_m[0],
        f.size_m[1],
        f.size_m[2]
      )
    );
  }
  return chunks;
}

const BROWSER_PRESETS: BobPresetTemplate[] = [
  {
    id: "walnut_coffee_table",
    name: "现代胡桃木圆角茶几",
    category: "客厅家具",
    description: "1.20×0.65×0.42m 倒角胡桃木桌面配圆柱桌腿",
    default_material: "walnut",
    script: `w = 1.20\nd = 0.65\nh = 0.42\ncoffee_table = box(w, d, 0.042, z0=h-0.042) | bevel(vertical, 0.08, segs=8) | mat("walnut")`,
  },
  {
    id: "wabi_side_table",
    name: "侘寂柱形石材边几",
    category: "软装边几",
    description: "Ø0.48×0.52m 雕塑感圆柱边几，适合沙发旁或床头",
    default_material: "marble",
    script: `side_table = cyl(0.24, 0.50, z0=0, segs=48) | mat("marble")`,
  },
  {
    id: "brass_floor_lamp",
    name: "极简黄铜落地灯",
    category: "室内灯具",
    description: "高 1.62m 大理石底座 + 黄铜立杆 + 柔光灯罩",
    default_material: "brass",
    script: `lamp = cyl(0.16, 0.04, z0=0) | add(cyl(0.012, 1.4, z0=0.04)) | mat("brass")`,
  },
  {
    id: "oak_dining_table",
    name: "原木极简餐桌",
    category: "餐厅家具",
    description: "1.60×0.85×0.75m 橡木圆角长餐桌",
    default_material: "wood",
    script: `dining_table = box(1.60, 0.85, 0.04, z0=0.71) | bevel(vertical, 0.06, segs=8) | mat("wood")`,
  },
  {
    id: "lounge_chair",
    name: "中古休闲单椅",
    category: "客厅单椅",
    description: "0.72×0.74×0.78m 实木框架配柔和米白布艺坐垫",
    default_material: "fabric",
    script: `seat = box(0.62, 0.60, 0.13, z0=0.40) | bevel(all, 0.035, segs=4) | mat("fabric")`,
  },
  {
    id: "minimal_desk",
    name: "极简学习书桌",
    category: "书房家具",
    description: "1.40×0.65×0.75m 悬挑桌面带抽屉盒",
    default_material: "wood",
    script: `study_desk = box(1.40, 0.65, 0.036, z0=0.714) | mat("wood")`,
  },
];

let browserState: ScenePayload | null = null;
const browserHistory: InteriorDocument[] = [];
const browserFuture: InteriorDocument[] = [];

export async function invokeBackend<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauriRuntime()) {
    return tauriInvoke<T>(cmd, args);
  }

  // Browser preview adapter
  switch (cmd) {
    case "load_default_dxf":
      throw new Error("请点击左上角「导入图纸」或点击下方「先体验样板房」");
    case "load_sample_apartment":
      browserState = buildBrowserSamplePayload();
      browserHistory.length = 0;
      browserFuture.length = 0;
      return browserState as unknown as T;
    case "set_ceiling_height": {
      if (!browserState) throw new Error("请先加载户型");
      const heightM = Number(args?.heightM ?? 2.85);
      browserHistory.push(structuredClone(browserState.document));
      browserState.document.meta.default_ceiling_height_m = heightM;
      for (const w of browserState.document.walls) w.height_m = heightM;
      browserState = { ...browserState, meshes: rebuildBrowserMeshes(browserState.document) };
      return browserState as unknown as T;
    }
    case "add_wall": {
      if (!browserState) throw new Error("请先加载户型");
      const a = args?.args as Record<string, number>;
      browserHistory.push(structuredClone(browserState.document));
      browserState.document.walls.push({
        id: `W-${String(browserState.document.walls.length + 1).padStart(3, "0")}`,
        start: { x: a.start_x, y: a.start_y },
        end: { x: a.end_x, y: a.end_y },
        thickness_m: a.thickness_m,
        height_m: browserState.document.meta.default_ceiling_height_m,
        role: "wall",
        is_structural: false,
        layer: "manual",
        material_key: "wall_latex_pearl_white",
      });
      browserState = { ...browserState, meshes: rebuildBrowserMeshes(browserState.document) };
      return browserState as unknown as T;
    }
    case "delete_element": {
      if (!browserState) throw new Error("请先加载户型");
      const id = String(args?.elementId ?? "");
      browserHistory.push(structuredClone(browserState.document));
      browserState.document.walls = browserState.document.walls.filter((w) => w.id !== id);
      browserState = { ...browserState, meshes: rebuildBrowserMeshes(browserState.document) };
      return browserState as unknown as T;
    }
    case "undo_edit": {
      if (!browserState || browserHistory.length === 0) return browserState as unknown as T;
      browserFuture.push(structuredClone(browserState.document));
      browserState.document = browserHistory.pop()!;
      browserState = { ...browserState, meshes: rebuildBrowserMeshes(browserState.document) };
      return browserState as unknown as T;
    }
    case "redo_edit": {
      if (!browserState || browserFuture.length === 0) return browserState as unknown as T;
      browserHistory.push(structuredClone(browserState.document));
      browserState.document = browserFuture.pop()!;
      browserState = { ...browserState, meshes: rebuildBrowserMeshes(browserState.document) };
      return browserState as unknown as T;
    }
    case "bob_status": {
      const st: BobStatus = {
        available: true,
        bundled: true,
        binary_path: "Planova Studio.app/Contents/MacOS/bob",
        version: "bob 1.1.1",
        devices: ["cpu 14 threads", "metal Apple M4 Pro (ray tracing)"],
        supports_gpu: true,
        install_hint: "",
      };
      return st as unknown as T;
    }
    case "bob_presets":
      return BROWSER_PRESETS as unknown as T;
    case "bob_eval_model": {
      const res: BobEvalPayload = {
        ok: true,
        elapsed_ms: 48,
        error: null,
        parts: {
          preview_model: {
            faces: 284,
            watertight: true,
            volume: 0.042,
            bbox_min: [-0.6, -0.32, 0],
            bbox_max: [0.6, 0.32, 0.42],
            boundary_edges: 0,
            non_manifold_edges: 0,
          },
        },
        warnings: [],
        log: [],
        render_stats: "preview mode",
        glb_base64: null,
        preview_data_url: null,
      };
      return res as unknown as T;
    }
    case "bob_render_scene": {
      const payload: BobSceneRenderPayload = {
        image_data_url: "",
        elapsed_ms: 0,
        render_stats: "桌面端可运行完整 Metal GPU 光追",
        pipe_script: "",
        warnings: [],
        saved_path: null,
      };
      return payload as unknown as T;
    }
    default:
      throw new Error(`浏览器预览暂不支持命令 ${cmd}，请在 Tauri 桌面端使用`);
  }
}
