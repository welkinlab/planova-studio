import React, { useEffect, useMemo, useRef, useState } from "react";
import { invokeBackend, isTauriRuntime, pickDxfFile } from "./api/backend";
import {
  InteriorViewport,
  type ActiveTool,
  type MeasureReadout,
  type ViewportOptions,
} from "./viewport/InteriorViewport";
import { Minimap } from "./components/Minimap";
import { LegendGallery } from "./components/LegendGallery";
import { BobPanel } from "./components/BobPanel";
import {
  BOB_QUALITIES,
  BOB_STYLES,
  RenderPanel,
  type RenderHistoryItem,
} from "./components/RenderPanel";
import { CommandPalette, type CommandItem } from "./components/CommandPalette";
import {
  IconCamera,
  IconChevronDown,
  IconChevronRight,
  IconCopy,
  IconCube,
  IconDoor,
  IconDownload,
  IconFolderOpen,
  IconFrame,
  IconGrid,
  IconHome,
  IconMaximize,
  IconPanelLeft,
  IconPanelRight,
  IconPlan,
  IconPointer,
  IconRedo,
  IconRotateCw,
  IconRuler,
  IconSearch,
  IconSparkles,
  IconSun,
  IconTarget,
  IconTrash,
  IconUndo,
  IconWalk,
  IconWall,
  IconWindow,
  IconX,
} from "./components/Icons";
import type {
  BobPlacedModel,
  BobPresetTemplate,
  BobSceneRenderPayload,
  BobStatus,
  CadLegend,
  CameraLiveState,
  ExportedPass,
  ScenePayload,
} from "./types";

type WorkspaceView = "3d" | "plan" | "legends";
type LeftTab = "layers" | "items";
type RightTab = "camera" | "bob" | "render";

const FOCAL_PRESETS = [
  { mm: 16, tag: "超广" },
  { mm: 20, tag: "广角" },
  { mm: 24, tag: "常用" },
  { mm: 28, tag: "自然" },
  { mm: 35, tag: "人眼" },
  { mm: 50, tag: "特写" },
];
const CEILING_PRESETS = [2.6, 2.85, 3.2];
const WALL_THICK_PRESETS = [0.12, 0.2, 0.24];
const SUN_PRESETS = [
  { label: "清晨", az: 110, alt: 22 },
  { label: "正午", az: 175, alt: 58 },
  { label: "午后", az: 158, alt: 28 },
  { label: "黄昏", az: 225, alt: 14 },
];
const STYLE_PRESETS = [
  "奶油原木风（Cream & Natural Wood）",
  "现代极简（Modern Minimalist）",
  "侘寂微水泥（Wabi-Sabi Microcement）",
  "中古风（Mid-Century Modern）",
  "意式轻奢（Italian Quiet Luxury）",
];

const FURNITURE_KIND_ZH: Record<string, string> = {
  sofa: "沙发",
  l_shaped_sofa: "转角沙发",
  coffee_table: "茶几",
  tv_cabinet: "电视柜",
  bed_double: "双人床",
  bed_single: "单人床",
  nightstand: "床头柜",
  wardrobe: "衣柜",
  dining_table: "餐桌",
  desk: "书桌",
  kitchen_counter: "橱柜",
  fridge: "冰箱",
  toilet: "座便器",
  vanity: "洗手台",
  shower: "淋浴间",
  curtain: "窗帘",
  rug: "地毯",
  bay_window_bench: "飘窗台",
  generic_box: "家具构件",
};

const PRESET_PLACEHOLDER_SPEC: Record<string, { size: [number, number, number]; color: number }> = {
  walnut_coffee_table: { size: [1.2, 0.65, 0.42], color: 0x8b6240 },
  wabi_side_table: { size: [0.48, 0.48, 0.52], color: 0xd8d2c7 },
  brass_floor_lamp: { size: [0.36, 0.36, 1.62], color: 0xd4a44a },
  oak_dining_table: { size: [1.6, 0.85, 0.75], color: 0xb99265 },
  lounge_chair: { size: [0.72, 0.74, 0.78], color: 0xc9c2b4 },
  minimal_desk: { size: [1.4, 0.65, 0.75], color: 0xbfa07a },
};

const TOOL_DEFAULTS: Record<string, { sill: number; height: number; hint: string }> = {
  draw_wall: {
    sill: 0,
    height: 2.85,
    hint: "点击起点与终点画墙 · 自动对齐端点 · Esc 退出",
  },
  draw_door: {
    sill: 0.0,
    height: 2.1,
    hint: "沿墙点击门洞两端自动开洞 · Esc 退出",
  },
  draw_window: {
    sill: 0.85,
    height: 1.55,
    hint: "沿墙点击窗洞两端生成窗框与玻璃 · Esc 退出",
  },
  draw_sliding: {
    sill: 0.02,
    height: 2.35,
    hint: "沿墙点击推拉门两端 · Esc 退出",
  },
  measure: {
    sill: 0,
    height: 0,
    hint: "点击任意两点测量净距 · 右键或 Esc 清除",
  },
  delete: {
    sill: 0,
    height: 0,
    hint: "点击墙体、门窗或摆件即可删除 · ⌘Z 撤销",
  },
};

export const App: React.FC = () => {
  const viewportHostRef = useRef<HTMLDivElement | null>(null);
  const vpRef = useRef<InteriorViewport | null>(null);
  const toastTimerRef = useRef<number | null>(null);

  const [sceneData, setSceneData] = useState<ScenePayload | null>(null);
  const [startupDone, setStartupDone] = useState(false);
  const [toastMsg, setToastMsg] = useState<string>("");
  const [toolHint, setToolHint] = useState<string | null>(null);
  const [camLive, setCamLive] = useState<CameraLiveState | null>(null);
  const [measureReadout, setMeasureReadout] = useState<MeasureReadout | null>(null);

  // Panels & overlays
  const [viewMode, setViewMode] = useState<WorkspaceView>("3d");
  const [leftTab, setLeftTab] = useState<LeftTab>("layers");
  const [rightTab, setRightTab] = useState<RightTab>("camera");
  const [leftOpen, setLeftOpen] = useState(true);
  const [rightOpen, setRightOpen] = useState(true);
  const [showProDisplay, setShowProDisplay] = useState(false);
  const [showProCamera, setShowProCamera] = useState(false);
  const [showFrameGuide, setShowFrameGuide] = useState(false);
  const [cmdOpen, setCmdOpen] = useState(false);
  const [lightboxImage, setLightboxImage] = useState<{ label: string; dataUrl: string } | null>(
    null
  );
  const [itemSearch, setItemSearch] = useState("");
  const [activeCamPreset, setActiveCamPreset] = useState<string>("birdeye");

  // Bob engine & placed models state
  const [bobStatus, setBobStatus] = useState<BobStatus | null>(null);
  const [bobPresets, setBobPresets] = useState<BobPresetTemplate[]>([]);
  const [placedModels, setPlacedModels] = useState<BobPlacedModel[]>([]);
  const [selectedModelId, setSelectedModelId] = useState<string | null>(null);
  const [useGpu, setUseGpu] = useState<boolean>(true);
  const bobGlbCacheRef = useRef<Map<string, ArrayBuffer>>(new Map());

  // Unified Render state (Local Bob + AI 4-pass)
  const [renderMode, setRenderMode] = useState<"bob" | "ai">("bob");
  const [bobStyle, setBobStyle] = useState<string>("interior_daylight");
  const [bobQuality, setBobQuality] = useState<string>("fast");
  const [renderingBob, setRenderingBob] = useState<boolean>(false);
  const [bobRender, setBobRender] = useState<BobSceneRenderPayload | null>(null);
  const [renderHistory, setRenderHistory] = useState<RenderHistoryItem[]>([]);

  const [roomName, setRoomName] = useState("客厅");
  const [stylePreset, setStylePreset] = useState(STYLE_PRESETS[0]);
  const [userPrompt, setUserPrompt] = useState(
    "午后柔和自然光透过窗户洒在地板上，室内氛围温馨高级"
  );
  const [passes, setPasses] = useState<ExportedPass[]>([]);
  const [savedDir, setSavedDir] = useState<string | null>(null);
  const [exportingPasses, setExportingPasses] = useState(false);

  const [opts, setOpts] = useState<ViewportOptions>({
    focalLengthMm: 24,
    twoPointPerspective: true,
    shiftY: 0,
    eyeHeightM: 1.25,
    sunAzimuthDeg: 158,
    sunAltitudeDeg: 28,
    enableAo: true,
    showEdges: true,
    showCeiling: false,
    autoHideBackWalls: true,
    showFurniture: true,
    showCadUnderlay: true,
    cadUnderlayOpacity: 0.78,
    xrayWalls: false,
    showStructureColor: false,
    cameraMode: "orbit",
    activeTool: "navigate",
    drawWallThicknessM: 0.24,
    drawOpeningSillM: 0.85,
    drawOpeningHeightM: 1.55,
    ceilingHeightM: 2.85,
  });

  const optsRef = useRef(opts);
  optsRef.current = opts;
  const sceneDataRef = useRef(sceneData);
  sceneDataRef.current = sceneData;
  const selectedModelIdRef = useRef(selectedModelId);
  selectedModelIdRef.current = selectedModelId;
  const placedModelsRef = useRef(placedModels);
  placedModelsRef.current = placedModels;

  const notify = (msg: string, sticky = false) => {
    setToastMsg(msg);
    if (toastTimerRef.current) {
      window.clearTimeout(toastTimerRef.current);
      toastTimerRef.current = null;
    }
    if (!sticky && msg) {
      toastTimerRef.current = window.setTimeout(() => setToastMsg(""), 3600);
    }
  };

  const applyPayload = (payload: ScenePayload, reloadUnderlay = false) => {
    setSceneData(payload);
    vpRef.current?.loadMeshes(payload.meshes, payload.document.walls);
    if (reloadUnderlay && payload.cad_underlay) {
      vpRef.current?.loadCadUnderlay(payload.cad_underlay);
    }
  };

  useEffect(() => {
    invokeBackend<BobStatus>("bob_status")
      .then((st) => {
        setBobStatus(st);
        setUseGpu(st.supports_gpu);
      })
      .catch(() => setBobStatus(null));

    invokeBackend<BobPresetTemplate[]>("bob_presets")
      .then((list) => setBobPresets(list))
      .catch(() => {});
  }, []);

  const handleRemovePlacedModel = (id: string) => {
    vpRef.current?.removeBobModel(id);
    bobGlbCacheRef.current.delete(id);
    setPlacedModels((prev) => prev.filter((m) => m.id !== id));
    setSelectedModelId((cur) => (cur === id ? null : cur));
    notify("已移除摆件");
  };

  const handleUpdatePlacedTransform = (
    id: string,
    posCad: [number, number, number],
    yawDeg: number,
    scale: number
  ) => {
    vpRef.current?.updateBobModelTransform(id, posCad, yawDeg, scale);
    setPlacedModels((prev) =>
      prev.map((m) => (m.id === id ? { ...m, position_cad: posCad, yaw_deg: yawDeg, scale } : m))
    );
  };

  const handleDuplicatePlacedModel = async (source: BobPlacedModel) => {
    const newId = `bob-${Date.now().toString(36)}`;
    const copyPos: [number, number, number] = [
      Number((source.position_cad[0] + 0.45).toFixed(2)),
      Number((source.position_cad[1] + 0.45).toFixed(2)),
      source.position_cad[2],
    ];
    const cloned: BobPlacedModel = {
      ...source,
      id: newId,
      position_cad: copyPos,
    };
    const cachedGlb = bobGlbCacheRef.current.get(source.id);
    if (cachedGlb) {
      const dupBuf = cachedGlb.slice(0);
      bobGlbCacheRef.current.set(newId, dupBuf);
      await vpRef.current?.upsertBobGlbModel(
        newId,
        dupBuf.slice(0),
        cloned.position_cad,
        cloned.yaw_deg,
        cloned.scale
      );
    } else {
      vpRef.current?.upsertBobPlaceholderModel(
        newId,
        [1.1, 0.65, 0.45],
        0x9c7853,
        cloned.position_cad,
        cloned.yaw_deg,
        cloned.scale
      );
    }
    setPlacedModels((prev) => [cloned, ...prev]);
    setSelectedModelId(newId);
    notify(`已复制「${source.name}」`);
  };

  useEffect(() => {
    if (!viewportHostRef.current) return;
    let lastUiSync = 0;

    const vp = new InteriorViewport(viewportHostRef.current, optsRef.current, {
      onCameraUpdate: (state) => {
        const now = performance.now();
        if (now - lastUiSync > 80) {
          lastUiSync = now;
          setCamLive(state);
        }
      },
      onToolHint: (hint) => setToolHint(hint),
      onMeasureUpdate: (readout) => setMeasureReadout(readout),
      onSelectBobModel: (id) => {
        setSelectedModelId(id);
        if (id) {
          setRightTab("bob");
        }
      },
      onDragBobModel: (id, posCad) => {
        setPlacedModels((prev) =>
          prev.map((m) => (m.id === id ? { ...m, position_cad: posCad } : m))
        );
      },
      onDrawWall: async (start, end) => {
        try {
          const payload = await invokeBackend<ScenePayload>("add_wall", {
            args: {
              start_x: start[0],
              start_y: start[1],
              end_x: end[0],
              end_y: end[1],
              thickness_m: optsRef.current.drawWallThicknessM,
            },
          });
          applyPayload(payload);
          notify(`已添加墙体（共 ${payload.document.walls.length} 段）`);
        } catch (e) {
          notify(`添加墙体失败: ${String(e)}`);
        }
      },
      onDrawOpening: async (kind, start, end) => {
        try {
          const payload = await invokeBackend<ScenePayload>("add_opening", {
            args: {
              kind,
              start_x: start[0],
              start_y: start[1],
              end_x: end[0],
              end_y: end[1],
              sill_height_m: optsRef.current.drawOpeningSillM,
              height_m: optsRef.current.drawOpeningHeightM,
            },
          });
          applyPayload(payload);
          notify(`已添加门窗（共 ${payload.document.openings.length} 个）`);
        } catch (e) {
          notify(`添加门窗失败: ${String(e)}`);
        }
      },
      onDeleteElement: async (elementId) => {
        if (elementId.startsWith("bob-")) {
          handleRemovePlacedModel(elementId);
          return;
        }
        try {
          const payload = await invokeBackend<ScenePayload>("delete_element", { elementId });
          applyPayload(payload);
          notify(`已删除 ${elementId}`);
        } catch (e) {
          notify(`删除失败: ${String(e)}`);
        }
      },
    });
    vpRef.current = vp;

    let cancelled = false;
    invokeBackend<ScenePayload>("load_default_dxf")
      .then((payload) => {
        if (cancelled) return;
        setSceneData(payload);
        vp.loadMeshes(payload.meshes, payload.document.walls);
        if (payload.cad_underlay) {
          vp.loadCadUnderlay(payload.cad_underlay);
        }
        vp.resetBirdEyeView();
      })
      .catch(() => {
        // Stay cleanly on empty stage without error noise
      })
      .finally(() => {
        if (!cancelled) setStartupDone(true);
      });

    const onShortcut = async (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCmdOpen((v) => !v);
        return;
      }
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        const cmd = e.shiftKey ? "redo_edit" : "undo_edit";
        try {
          const payload = await invokeBackend<ScenePayload>(cmd);
          if (payload) {
            applyPayload(payload);
            notify(e.shiftKey ? "已重做" : "已撤销");
          }
        } catch {
          // ignore
        }
        return;
      }
      if (e.key === "Tab" && sceneDataRef.current) {
        e.preventDefault();
        setLeftOpen((l) => {
          const next = !l;
          setRightOpen(next);
          return next;
        });
        return;
      }
      const k = e.key.toLowerCase();
      if (e.key === "Escape") {
        setLightboxImage(null);
        setCmdOpen(false);
        setSelectedModelId(null);
        vpRef.current?.selectBobModel(null);
        patchOpts({ activeTool: "navigate" });
        setToolHint(null);
      } else if ((e.key === "Backspace" || e.key === "Delete") && selectedModelIdRef.current) {
        e.preventDefault();
        handleRemovePlacedModel(selectedModelIdRef.current);
      } else if (k === "r" && selectedModelIdRef.current) {
        e.preventDefault();
        const cur = placedModelsRef.current.find((m) => m.id === selectedModelIdRef.current);
        if (cur) {
          const delta = e.shiftKey ? -45 : 45;
          handleUpdatePlacedTransform(
            cur.id,
            cur.position_cad,
            (cur.yaw_deg + delta + 360) % 360,
            cur.scale
          );
        }
      } else if (k === "f" && sceneDataRef.current) {
        jumpCameraPreset("birdeye");
      } else if (k === "v") {
        selectTool("navigate");
      } else if (k === "w" && optsRef.current.cameraMode !== "walk") {
        selectTool("draw_wall");
      } else if (k === "n" && optsRef.current.cameraMode !== "walk") {
        selectTool("draw_window");
      } else if (k === "d" && optsRef.current.cameraMode !== "walk") {
        selectTool("draw_door");
      } else if (k === "m" && optsRef.current.cameraMode !== "walk") {
        selectTool("measure");
      } else if (k === "x" && optsRef.current.cameraMode !== "walk") {
        selectTool("delete");
      } else if (e.key === "[") {
        setLeftOpen((v) => !v);
      } else if (e.key === "]") {
        setRightOpen((v) => !v);
      } else if (e.key === "0") {
        switchWorkspaceView("plan");
      } else if (e.key === "1") {
        jumpCameraPreset("birdeye");
      } else if (e.key === "2") {
        jumpCameraPreset("living");
      } else if (e.key === "3") {
        jumpCameraPreset("bedroom");
      }
    };
    window.addEventListener("keydown", onShortcut);

    return () => {
      cancelled = true;
      window.removeEventListener("keydown", onShortcut);
      vp.dispose();
      vpRef.current = null;
    };
  }, []);

  const patchOpts = (partial: Partial<ViewportOptions>) => {
    vpRef.current?.updateOptions(partial);
    setOpts((prev) => ({ ...prev, ...partial }));
  };

  const switchWorkspaceView = (next: WorkspaceView) => {
    setViewMode(next);
    if (next === "plan") {
      vpRef.current?.setTopDownPlanView();
      setActiveCamPreset("plan");
      patchOpts({
        cameraMode: "orbit",
        showCeiling: false,
        showCadUnderlay: true,
      });
    } else if (next === "3d") {
      if (activeCamPreset === "plan") {
        vpRef.current?.resetBirdEyeView();
        setActiveCamPreset("birdeye");
        patchOpts({ cameraMode: "orbit", showCeiling: false, activeTool: "navigate" });
        setToolHint(null);
      }
    }
  };

  const jumpCameraPreset = (preset: "birdeye" | "plan" | "living" | "bedroom" | "walk") => {
    setViewMode(preset === "plan" ? "plan" : "3d");
    setActiveCamPreset(preset);
    if (preset === "plan") {
      vpRef.current?.setTopDownPlanView();
      patchOpts({ cameraMode: "orbit", showCeiling: false, showCadUnderlay: true });
    } else if (preset === "birdeye") {
      vpRef.current?.resetBirdEyeView();
      patchOpts({ cameraMode: "orbit", showCeiling: false, activeTool: "navigate" });
      setToolHint(null);
    } else if (preset === "living") {
      const furn = sceneDataRef.current?.document.furniture ?? [];
      const sofa = furn.find((f) => f.kind === "sofa" || f.kind === "l_shaped_sofa");
      const table = furn.find((f) => f.kind === "coffee_table");
      const target = table?.center ?? sofa?.center ?? { x: 1.5, y: -1.0 };
      const camX = target.x - 1.6;
      const camY = target.y - 1.8;
      vpRef.current?.teleportToCadPoint(camX, camY, target.x, target.y, 20);
      setRoomName("客厅");
      patchOpts({
        cameraMode: "walk",
        showCeiling: true,
        focalLengthMm: 20,
        activeTool: "navigate",
        showCadUnderlay: false,
      });
      setToolHint(null);
    } else if (preset === "bedroom") {
      const furn = sceneDataRef.current?.document.furniture ?? [];
      const bed = furn.find((f) => f.kind === "bed_double" || f.kind === "bed_single");
      const target = bed?.center ?? { x: -2.8, y: -1.0 };
      const camX = target.x + 1.8;
      const camY = target.y + 1.2;
      vpRef.current?.teleportToCadPoint(camX, camY, target.x, target.y, 20);
      setRoomName("主卧");
      patchOpts({
        cameraMode: "walk",
        showCeiling: true,
        focalLengthMm: 20,
        activeTool: "navigate",
        showCadUnderlay: false,
      });
      setToolHint(null);
    } else {
      patchOpts({
        cameraMode: "walk",
        showCeiling: true,
        activeTool: "navigate",
      });
      setToolHint(null);
    }
  };

  const selectTool = (tool: ActiveTool) => {
    const isPlanDrawing =
      tool === "draw_wall" ||
      tool === "draw_door" ||
      tool === "draw_window" ||
      tool === "draw_sliding";
    setViewMode(isPlanDrawing ? "plan" : "3d");
    const def = TOOL_DEFAULTS[tool];
    const patch: Partial<ViewportOptions> = { activeTool: tool };
    if (isPlanDrawing) {
      vpRef.current?.setTopDownPlanView();
      setActiveCamPreset("plan");
      patch.cameraMode = "orbit";
      patch.showCadUnderlay = true;
      patch.showCeiling = false;
      if (def && (tool === "draw_door" || tool === "draw_window" || tool === "draw_sliding")) {
        patch.drawOpeningSillM = def.sill;
        patch.drawOpeningHeightM = def.height;
      }
    } else if (tool === "measure" && optsRef.current.cameraMode === "walk") {
      vpRef.current?.resetBirdEyeView();
      setActiveCamPreset("birdeye");
      patch.cameraMode = "orbit";
    }
    patchOpts(patch);
    setToolHint(tool !== "navigate" ? def?.hint ?? null : null);
  };

  const applyVisualPreset = (mode: "white" | "xray" | "structure") => {
    if (mode === "white") {
      patchOpts({ xrayWalls: false, showStructureColor: false });
    } else if (mode === "xray") {
      patchOpts({ xrayWalls: true, showCadUnderlay: true, showStructureColor: false });
    } else {
      patchOpts({ showStructureColor: true, xrayWalls: false });
    }
  };

  const handleOpenDxf = async () => {
    try {
      const selected = await pickDxfFile();
      if (!selected) return;
      notify("正在解析图纸...", true);
      const payload = await invokeBackend<ScenePayload>("import_dxf", { path: selected });
      applyPayload(payload, true);
      vpRef.current?.resetBirdEyeView();
      setViewMode("3d");
      setActiveCamPreset("birdeye");
      setLeftOpen(true);
      setRightOpen(true);
      notify(`已载入 ${payload.document.meta.name}`);
    } catch (e) {
      notify(String(e));
    }
  };

  const handleLoadSample = async () => {
    try {
      const payload = await invokeBackend<ScenePayload>("load_sample_apartment");
      applyPayload(payload, true);
      vpRef.current?.resetBirdEyeView();
      setViewMode("3d");
      setActiveCamPreset("birdeye");
      setLeftOpen(true);
      setRightOpen(true);
      notify("已加载现代一室一厅样板房");
    } catch (e) {
      notify(`加载示例户型失败: ${String(e)}`);
    }
  };

  const handleCeilingHeight = async (heightM: number) => {
    try {
      const payload = await invokeBackend<ScenePayload>("set_ceiling_height", { heightM });
      applyPayload(payload);
      patchOpts({ ceilingHeightM: heightM });
    } catch (e) {
      notify(String(e));
    }
  };

  const handleUndo = async () => {
    try {
      const payload = await invokeBackend<ScenePayload>("undo_edit");
      if (payload) {
        applyPayload(payload);
        notify("已撤销");
      }
    } catch {
      // ignore
    }
  };

  const handleRedo = async () => {
    try {
      const payload = await invokeBackend<ScenePayload>("redo_edit");
      if (payload) {
        applyPayload(payload);
        notify("已重做");
      }
    } catch {
      // ignore
    }
  };

  const handleLocateLegend = (legend: CadLegend) => {
    setViewMode("3d");
    setActiveCamPreset("walk");
    if (legend.instance_centers.length > 0) {
      const [cx, cy] = legend.instance_centers[0];
      vpRef.current?.teleportToCadPoint(cx, cy - 2.0, cx, cy, 24);
      patchOpts({
        cameraMode: "walk",
        showCeiling: false,
        showCadUnderlay: true,
        activeTool: "navigate",
      });
      notify(`定位至 ${legend.suggested_label}（共 ${legend.count} 处）`);
    }
  };

  const handleRunBobRender = async () => {
    if (!vpRef.current) return;
    if (viewMode === "legends") setViewMode("3d");
    const cam = vpRef.current.getCameraPreset(roomName);
    const q = BOB_QUALITIES.find((x) => x.id === bobQuality) ?? BOB_QUALITIES[0];
    setRightOpen(true);
    setRightTab("render");
    setRenderMode("bob");
    setRenderingBob(true);
    notify("正在本地光追渲染...", true);
    try {
      const saveTag = `bob-${new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19)}`;
      const res = await invokeBackend<BobSceneRenderPayload>("bob_render_scene", {
        args: {
          camera_pos_cad: cam.position,
          camera_target_cad: cam.target,
          focal_length_mm: cam.focal_length_mm,
          sun: {
            azimuth_deg: opts.sunAzimuthDeg,
            altitude_deg: opts.sunAltitudeDeg,
            color_temp_k: 5200,
          },
          show_ceiling: opts.showCeiling,
          show_furniture: opts.showFurniture,
          width: q.width,
          height: q.height,
          spp: q.spp,
          use_gpu: useGpu,
          style_mode: bobStyle,
          placed_models: placedModels.map((m) => ({
            id: m.id,
            name: m.name,
            script: m.script,
            position_cad: m.position_cad,
            yaw_deg: m.yaw_deg,
            scale: m.scale,
            material_preset: m.material_preset,
          })),
          save_tag: saveTag,
        },
      });
      setBobRender(res);
      if (res.image_data_url) {
        const styleLabel = BOB_STYLES.find((s) => s.id === bobStyle)?.label ?? "光追";
        setRenderHistory((prev) =>
          [{ id: `${Date.now()}`, label: `${styleLabel} · ${res.elapsed_ms}ms`, payload: res }, ...prev].slice(0, 8)
        );
      }
      notify(
        res.elapsed_ms > 0 ? `光追出图完成（${res.elapsed_ms}ms）` : res.render_stats ?? "渲染就绪"
      );
    } catch (e) {
      notify(`光追失败: ${String(e)}`);
    } finally {
      setRenderingBob(false);
    }
  };

  const handleExportPasses = async () => {
    if (!vpRef.current) return;
    if (viewMode === "legends") setViewMode("3d");
    setExportingPasses(true);
    setSavedDir(null);
    setRightOpen(true);
    setRightTab("render");
    setRenderMode("ai");
    try {
      const res = await vpRef.current.exportPasses(1536, 1024);
      setPasses(res);
      const tag = `shot-${new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19)}`;
      const saved = await invokeBackend<{ output_dir: string; prompt: string }>("save_passes", {
        args: {
          tag,
          room_name: roomName,
          style_preset: stylePreset,
          user_prompt: userPrompt,
          camera: vpRef.current.getCameraPreset(roomName),
          sun: {
            azimuth_deg: opts.sunAzimuthDeg,
            altitude_deg: opts.sunAltitudeDeg,
            color_temp_k: 5200,
          },
          passes: res.map((p) => ({
            filename: p.filename,
            bytes: Array.from(p.bytes),
          })),
        },
      });
      setSavedDir(saved.output_dir);
      notify("已导出 4 通道参照图与 Prompt");
    } catch (e) {
      notify(`导出失败: ${String(e)}`);
    } finally {
      setExportingPasses(false);
    }
  };

  const handlePrimaryRenderClick = () => {
    setRightOpen(true);
    setRightTab("render");
    if (bobStatus?.available && sceneData) {
      handleRunBobRender();
    } else if (sceneData) {
      handleExportPasses();
    }
  };

  const filteredFurniture = useMemo(() => {
    const list = sceneData?.document.furniture ?? [];
    const q = itemSearch.trim().toLowerCase();
    if (!q) return list;
    return list.filter((f) => {
      const zh = FURNITURE_KIND_ZH[f.kind] ?? f.kind;
      return (
        f.id.toLowerCase().includes(q) ||
        f.label.toLowerCase().includes(q) ||
        zh.toLowerCase().includes(q)
      );
    });
  }, [sceneData, itemSearch]);

  const commandItems = useMemo<CommandItem[]>(
    () => [
      { id: "open-dxf", group: "文件", label: "打开 CAD 图纸 (.dxf / .dwg)", keywords: "import cad dxf dwg", action: handleOpenDxf },
      { id: "sample", group: "文件", label: "加载示例户型（现代一室一厅）", keywords: "sample demo room", action: handleLoadSample },
      { id: "cam-bird", group: "视角", label: "鸟瞰全景 / 居中适配", shortcut: "1 / F", action: () => jumpCameraPreset("birdeye") },
      { id: "cam-plan", group: "视角", label: "顶视平面绘制", shortcut: "0", action: () => jumpCameraPreset("plan") },
      { id: "cam-living", group: "视角", label: "客厅人视角", shortcut: "2", action: () => jumpCameraPreset("living") },
      { id: "cam-bed", group: "视角", label: "主卧人视角", shortcut: "3", action: () => jumpCameraPreset("bedroom") },
      { id: "cam-walk", group: "视角", label: "WASD 室内漫游", action: () => jumpCameraPreset("walk") },
      { id: "tool-nav", group: "工具", label: "浏览与选中移动", shortcut: "V", action: () => selectTool("navigate") },
      { id: "tool-wall", group: "工具", label: "画墙", shortcut: "W", action: () => selectTool("draw_wall") },
      { id: "tool-win", group: "工具", label: "画窗", shortcut: "N", action: () => selectTool("draw_window") },
      { id: "tool-door", group: "工具", label: "画门", shortcut: "D", action: () => selectTool("draw_door") },
      { id: "tool-slide", group: "工具", label: "画推拉门", action: () => selectTool("draw_sliding") },
      { id: "tool-measure", group: "工具", label: "3D 尺子测距", shortcut: "M", action: () => selectTool("measure") },
      { id: "tool-del", group: "工具", label: "删除构件", shortcut: "X", action: () => selectTool("delete") },
      { id: "render-bob", group: "出图", label: "Bob 本地光追出图", keywords: "raytrace metal render", action: handleRunBobRender },
      { id: "render-ai", group: "出图", label: "导出 AI 4通道参照图", keywords: "clay depth lineart segment", action: handleExportPasses },
      { id: "tab-bob", group: "面板", label: "打开家具摆件库", action: () => { setRightOpen(true); setRightTab("bob"); } },
      { id: "zen-mode", group: "布局", label: "切换全屏 3D（收放双侧栏）", shortcut: "Tab", action: () => { setLeftOpen((l) => { const n = !l; setRightOpen(n); return n; }); } },
      { id: "vis-white", group: "显示", label: "视觉模式：白模效果", action: () => applyVisualPreset("white") },
      { id: "vis-xray", group: "显示", label: "视觉模式：透视看图", action: () => applyVisualPreset("xray") },
      { id: "vis-struct", group: "显示", label: "视觉模式：6 类构造核查", action: () => applyVisualPreset("structure") },
    ],
    [bobStatus, sceneData, bobStyle, bobQuality, useGpu, placedModels, roomName, stylePreset, userPrompt]
  );

  const ceilingH = sceneData?.document.meta.default_ceiling_height_m ?? 2.85;
  const isDrawingTool =
    opts.activeTool === "draw_wall" ||
    opts.activeTool === "draw_door" ||
    opts.activeTool === "draw_window" ||
    opts.activeTool === "draw_sliding";
  const effectiveLeftOpen = Boolean(sceneData) && leftOpen;
  const effectiveRightOpen = Boolean(sceneData) && rightOpen;
  const activeVisualMode = opts.showStructureColor
    ? "structure"
    : opts.xrayWalls
    ? "xray"
    : "white";
  const selectedModel = placedModels.find((m) => m.id === selectedModelId) ?? null;

  const footerMouseHint = useMemo(() => {
    if (selectedModel) return "拖动地面移动摆件（按住 Shift 取消吸附）· R 旋转 45° · Del 删除";
    if (opts.activeTool === "measure") return "左键点击两点测量距离 · 右键或 Esc 清除";
    if (opts.activeTool === "delete") return "左键点击墙体、门窗或摆件删除 · ⌘Z 撤销";
    if (isDrawingTool) return "左键定起点与终点（Shift 正交）· 右键取消 · ⌘Z 撤销";
    if (opts.cameraMode === "walk") return "WASD 移动 · 左键拖动环顾 · Shift 加速";
    return "左键旋转 · 右键平移 · 滚轮缩放 · 点击摆件可拖动";
  }, [selectedModel, opts.activeTool, opts.cameraMode, isDrawingTool]);

  return (
    <div className="studio-shell">
      {/* Precision 3-Zone Topbar */}
      <header className="topbar">
        <div className="top-left">
          <div className="brand">
            <span className="brand-mark" />
            <strong>Planova</strong>
          </div>
          {sceneData && (
            <span className="doc-pill" title={sceneData.document.meta.name}>
              {sceneData.document.meta.name}
            </span>
          )}
          <button className="btn-ghost" onClick={handleOpenDxf} title="导入 DXF / DWG 图纸">
            <IconFolderOpen size={14} />
            <span>打开图纸</span>
          </button>
          {sceneData && (
            <div className="icon-group">
              <button className="btn-icon" onClick={handleUndo} title="撤销 (⌘Z)">
                <IconUndo size={14} />
              </button>
              <button className="btn-icon" onClick={handleRedo} title="重做 (⇧⌘Z)">
                <IconRedo size={14} />
              </button>
            </div>
          )}
        </div>

        {/* Center Spatial Mode Switcher */}
        <nav className="mode-switcher">
          <button
            className={viewMode === "3d" ? "active" : ""}
            onClick={() => switchWorkspaceView("3d")}
          >
            <IconCube size={14} />
            <span>3D 空间</span>
          </button>
          <button
            className={viewMode === "plan" ? "active" : ""}
            onClick={() => switchWorkspaceView("plan")}
          >
            <IconPlan size={14} />
            <span>平面绘制</span>
          </button>
          <button
            className={viewMode === "legends" ? "active" : ""}
            disabled={!sceneData}
            onClick={() => switchWorkspaceView("legends")}
          >
            <IconGrid size={14} />
            <span>图例库{sceneData ? ` (${sceneData.legends.length})` : ""}</span>
          </button>
        </nav>

        <div className="top-right">
          <button
            className="btn-cmd"
            onClick={() => setCmdOpen(true)}
            title="快速命令面板 (⌘K)"
          >
            <IconSearch size={13} />
            <span>命令</span>
            <kbd>⌘K</kbd>
          </button>
          {sceneData && (
            <div className="icon-group">
              <button
                className={leftOpen ? "btn-icon active" : "btn-icon"}
                onClick={() => setLeftOpen((v) => !v)}
                title="左侧面板 ([)"
              >
                <IconPanelLeft size={14} />
              </button>
              <button
                className={!leftOpen && !rightOpen ? "btn-icon active" : "btn-icon"}
                onClick={() => {
                  const next = !(leftOpen || rightOpen);
                  setLeftOpen(next);
                  setRightOpen(next);
                }}
                title="全屏 3D 画布 (Tab)"
              >
                <IconMaximize size={13} />
              </button>
              <button
                className={rightOpen ? "btn-icon active" : "btn-icon"}
                onClick={() => setRightOpen((v) => !v)}
                title="右侧面板 (])"
              >
                <IconPanelRight size={14} />
              </button>
            </div>
          )}
          <button
            className="btn btn-amber"
            disabled={!sceneData || renderingBob || exportingPasses}
            onClick={handlePrimaryRenderClick}
          >
            <IconSparkles size={14} />
            <span>{renderingBob ? "光追中..." : "光追出图"}</span>
          </button>
        </div>
      </header>

      <div
        className="workspace"
        style={{
          gridTemplateColumns: `${effectiveLeftOpen ? "var(--left-panel-w)" : "0px"} 1fr ${
            effectiveRightOpen ? "var(--right-panel-w)" : "0px"
          }`,
        }}
      >
        {/* Left Inspector */}
        <aside className={effectiveLeftOpen ? "sidebar left" : "sidebar left collapsed"}>
          <div className="panel-tabs cols-2">
            <button
              className={leftTab === "layers" ? "active" : ""}
              onClick={() => setLeftTab("layers")}
            >
              画面显示
            </button>
            <button
              className={leftTab === "items" ? "active" : ""}
              onClick={() => setLeftTab("items")}
            >
              空间清单 ({(sceneData?.document.furniture.length ?? 0) + placedModels.length})
            </button>
          </div>

          {leftTab === "layers" ? (
            <div className="panel-scroll">
              {/* 1-Click Visual Display Presets */}
              <section className="panel-sec">
                <h3>显示模式</h3>
                <div className="quick-3-row">
                  <button
                    className={activeVisualMode === "white" ? "chip active" : "chip"}
                    onClick={() => applyVisualPreset("white")}
                  >
                    白模效果
                  </button>
                  <button
                    className={activeVisualMode === "xray" ? "chip active" : "chip"}
                    onClick={() => applyVisualPreset("xray")}
                  >
                    透视看图
                  </button>
                  <button
                    className={activeVisualMode === "structure" ? "chip active" : "chip"}
                    onClick={() => applyVisualPreset("structure")}
                  >
                    结构核查
                  </button>
                </div>
                {opts.showStructureColor && (
                  <div className="struct-legend-grid">
                    <span><i style={{ background: "#d9534f" }} />剪力墙/柱</span>
                    <span><i style={{ background: "#9333ea" }} />烟道立管</span>
                    <span><i style={{ background: "#0ea5e9" }} />飘窗构造</span>
                    <span><i style={{ background: "#64748b" }} />空调机位</span>
                    <span><i style={{ background: "#f59e0b" }} />顶面结构梁</span>
                    <span><i style={{ background: "#10b981" }} />门窗过梁</span>
                  </div>
                )}
              </section>

              <section className="panel-sec">
                <h3>空间高度</h3>
                <label className="slider-row">
                  <span>室内层高</span>
                  <strong>{ceilingH.toFixed(2)} m</strong>
                  <input
                    type="range"
                    min={2.4}
                    max={3.8}
                    step={0.05}
                    value={ceilingH}
                    onChange={(e) => handleCeilingHeight(parseFloat(e.target.value))}
                  />
                </label>
                <div className="quick-3-row">
                  {CEILING_PRESETS.map((h) => (
                    <button
                      key={h}
                      className={Math.abs(ceilingH - h) < 0.03 ? "chip active" : "chip"}
                      onClick={() => handleCeilingHeight(h)}
                    >
                      {h.toFixed(2)}m
                    </button>
                  ))}
                </div>
              </section>

              <section className="panel-sec">
                <h3>图层开关</h3>
                <div className="toggle-list">
                  <label className="toggle-row">
                    <span>显示家具</span>
                    <input
                      type="checkbox"
                      checked={opts.showFurniture}
                      onChange={(e) => patchOpts({ showFurniture: e.target.checked })}
                    />
                  </label>
                  <label className="toggle-row">
                    <span>显示屋顶</span>
                    <input
                      type="checkbox"
                      checked={opts.showCeiling}
                      onChange={(e) => patchOpts({ showCeiling: e.target.checked })}
                    />
                  </label>
                  <label className="toggle-row">
                    <span>CAD 平面底图</span>
                    <input
                      type="checkbox"
                      checked={opts.showCadUnderlay}
                      onChange={(e) => patchOpts({ showCadUnderlay: e.target.checked })}
                    />
                  </label>
                </div>

                {opts.showCadUnderlay && (
                  <label className="slider-row">
                    <span>底图清晰度</span>
                    <strong>{Math.round(opts.cadUnderlayOpacity * 100)}%</strong>
                    <input
                      type="range"
                      min={0.15}
                      max={1.0}
                      step={0.05}
                      value={opts.cadUnderlayOpacity}
                      onChange={(e) => patchOpts({ cadUnderlayOpacity: parseFloat(e.target.value) })}
                    />
                  </label>
                )}
              </section>

              <section className="panel-sec">
                <button
                  className="collapse-toggle"
                  onClick={() => setShowProDisplay((v) => !v)}
                  aria-expanded={showProDisplay}
                >
                  <span className="collapse-title">专业显示选项</span>
                  {showProDisplay ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
                </button>

                {showProDisplay && (
                  <div className="collapse-body">
                    <div className="toggle-list">
                      <label className="toggle-row">
                        <span>环境光遮蔽 (GTAO)</span>
                        <input
                          type="checkbox"
                          checked={opts.enableAo}
                          onChange={(e) => patchOpts({ enableAo: e.target.checked })}
                        />
                      </label>
                      <label className="toggle-row">
                        <span>建筑描边线</span>
                        <input
                          type="checkbox"
                          checked={opts.showEdges}
                          onChange={(e) => patchOpts({ showEdges: e.target.checked })}
                        />
                      </label>
                      <label className="toggle-row">
                        <span>室内自动隐藏近墙</span>
                        <input
                          type="checkbox"
                          checked={opts.autoHideBackWalls}
                          onChange={(e) => patchOpts({ autoHideBackWalls: e.target.checked })}
                        />
                      </label>
                    </div>
                  </div>
                )}
              </section>
            </div>
          ) : (
            <div className="panel-scroll">
              <div className="panel-sec">
                <input
                  className="text-input"
                  value={itemSearch}
                  onChange={(e) => setItemSearch(e.target.value)}
                  placeholder="搜索家具、摆件或编号..."
                />

                {placedModels.length > 0 && (
                  <>
                    <h3>已放入摆件 ({placedModels.length})</h3>
                    <div className="item-list">
                      {placedModels.map((m) => (
                        <div
                          key={m.id}
                          className={m.id === selectedModelId ? "item-row selected" : "item-row"}
                          onClick={() => {
                            setSelectedModelId(m.id);
                            vpRef.current?.selectBobModel(m.id);
                            setRightTab("bob");
                          }}
                        >
                          <span className="item-id amber">BOB</span>
                          <span className="item-name">{m.name}</span>
                          <button
                            className="icon-tiny"
                            onClick={(e) => {
                              e.stopPropagation();
                              handleRemovePlacedModel(m.id);
                            }}
                            title="移除"
                          >
                            <IconX size={12} />
                          </button>
                        </div>
                      ))}
                    </div>
                  </>
                )}

                <h3>户型原有家具 ({filteredFurniture.length})</h3>
                <div className="item-list">
                  {filteredFurniture.length === 0 ? (
                    <div className="empty-hint">无匹配家具</div>
                  ) : (
                    filteredFurniture.map((f) => (
                      <div
                        key={f.id}
                        className="item-row"
                        onClick={() => {
                          setViewMode("3d");
                          setActiveCamPreset("walk");
                          vpRef.current?.teleportToCadPoint(
                            f.center.x,
                            f.center.y - 2.2,
                            f.center.x,
                            f.center.y
                          );
                          patchOpts({
                            cameraMode: "walk",
                            showCeiling: true,
                            activeTool: "navigate",
                          });
                        }}
                      >
                        <span className="item-id">{f.id}</span>
                        <span className="item-name">
                          {f.label && f.label !== f.kind
                            ? f.label
                            : FURNITURE_KIND_ZH[f.kind] ?? f.kind}
                        </span>
                        <span className="item-dim">
                          {f.size_m[0].toFixed(1)}×{f.size_m[1].toFixed(1)}m
                        </span>
                      </div>
                    ))
                  )}
                </div>
              </div>
            </div>
          )}
        </aside>

        {/* Center 3D Viewport Stage */}
        <main className="viewport-stage">
          <div ref={viewportHostRef} className="viewport-canvas" />

          {/* Clean, Minimal Full-Canvas Start Choices (No tutorials, no clutter) */}
          {startupDone && !sceneData && viewMode !== "legends" && (
            <div className="start-hub">
              <button className="start-card primary" onClick={handleOpenDxf}>
                <div className="start-card-icon blue">
                  <IconFolderOpen size={22} />
                </div>
                <strong>打开 CAD 图纸</strong>
                <span>支持 .dxf / .dwg 施工图</span>
              </button>
              <button className="start-card" onClick={handleLoadSample}>
                <div className="start-card-icon amber">
                  <IconHome size={22} />
                </div>
                <strong>现代一室一厅样板房</strong>
                <span>直接打开内置 3D 户型</span>
              </button>
            </div>
          )}

          {/* Optional 3:2 Composition Frame Guide */}
          {showFrameGuide && viewMode !== "legends" && (
            <div className="frame-guide-overlay">
              <div className="frame-guide-box">
                <span className="frame-guide-tag">3:2 取景框</span>
              </div>
            </div>
          )}

          {/* Live 3D Ruler Floating Dimension Readout */}
          {measureReadout && viewMode !== "legends" && (
            <div
              className="measure-badge"
              style={{
                left: `${measureReadout.screenPos[0]}px`,
                top: `${measureReadout.screenPos[1]}px`,
              }}
            >
              <strong>{measureReadout.distanceM.toFixed(2)} m</strong>
              {measureReadout.distanceM > 0.05 && (
                <span>
                  ΔX {measureReadout.dxM.toFixed(2)} · ΔY {measureReadout.dyM.toFixed(2)}
                </span>
              )}
            </div>
          )}

          {/* Top Non-Overlapping HUD Row */}
          {viewMode !== "legends" && (sceneData || toastMsg) && (
            <div className="hud-top-row">
              {sceneData ? (
                <div className="hud-cam-bar">
                  <button
                    className={activeCamPreset === "birdeye" ? "active" : ""}
                    onClick={() => jumpCameraPreset("birdeye")}
                    title="鸟瞰全景 (1 / F)"
                  >
                    鸟瞰
                  </button>
                  <button
                    className={activeCamPreset === "plan" ? "active" : ""}
                    onClick={() => jumpCameraPreset("plan")}
                    title="顶视平面 (0)"
                  >
                    顶视
                  </button>
                  <button
                    className={activeCamPreset === "living" ? "active" : ""}
                    onClick={() => jumpCameraPreset("living")}
                    title="客厅视角 (2)"
                  >
                    客厅
                  </button>
                  <button
                    className={activeCamPreset === "bedroom" ? "active" : ""}
                    onClick={() => jumpCameraPreset("bedroom")}
                    title="主卧视角 (3)"
                  >
                    主卧
                  </button>
                  <button
                    className={activeCamPreset === "walk" ? "active" : ""}
                    onClick={() => jumpCameraPreset("walk")}
                    title="室内漫游 (WASD)"
                  >
                    <IconWalk size={13} />
                    <span>漫游</span>
                  </button>
                  <span className="hud-divider" />
                  <button
                    className={showFrameGuide ? "active" : ""}
                    onClick={() => setShowFrameGuide((v) => !v)}
                    title="3:2 出图取景框"
                  >
                    <IconFrame size={13} />
                    <span>3:2</span>
                  </button>
                </div>
              ) : (
                <div />
              )}

              {toastMsg && <div className="hud-status">{toastMsg}</div>}
            </div>
          )}

          {/* Bottom-Center Floating Tool Dock + Contextual Popovers */}
          {sceneData && viewMode !== "legends" && (
            <div className="floating-dock-wrap">
              {/* Direct Selected Bob Furniture Action Bar */}
              {selectedModel && opts.activeTool === "navigate" && (
                <div className="selection-bar">
                  <span className="selection-title">{selectedModel.name}</span>
                  <span className="hud-divider" />
                  <button
                    className="sel-btn"
                    onClick={() =>
                      handleUpdatePlacedTransform(
                        selectedModel.id,
                        selectedModel.position_cad,
                        (selectedModel.yaw_deg + 45) % 360,
                        selectedModel.scale
                      )
                    }
                    title="旋转 45° (R)"
                  >
                    <IconRotateCw size={13} />
                    <span>旋转</span>
                  </button>
                  <button
                    className="sel-btn"
                    onClick={() => handleDuplicatePlacedModel(selectedModel)}
                    title="复制一份"
                  >
                    <IconCopy size={13} />
                    <span>复制</span>
                  </button>
                  <button
                    className="sel-btn"
                    onClick={() => {
                      const [cx, cy] = selectedModel.position_cad;
                      vpRef.current?.teleportToCadPoint(cx, cy - 2.0, cx, cy, 24);
                      patchOpts({ cameraMode: "walk", showCeiling: false });
                    }}
                    title="拉近查看"
                  >
                    <IconTarget size={13} />
                    <span>聚焦</span>
                  </button>
                  <button
                    className="sel-btn danger"
                    onClick={() => handleRemovePlacedModel(selectedModel.id)}
                    title="删除 (Delete)"
                  >
                    <IconTrash size={13} />
                    <span>删除</span>
                  </button>
                </div>
              )}

              {toolHint && <div className="hud-tool-banner">{toolHint}</div>}

              {isDrawingTool && (
                <div className="dock-popover">
                  {opts.activeTool === "draw_wall" ? (
                    <div className="popover-row">
                      <span>墙厚</span>
                      {WALL_THICK_PRESETS.map((t) => (
                        <button
                          key={t}
                          className={
                            opts.drawWallThicknessM === t ? "mini-chip active" : "mini-chip"
                          }
                          onClick={() => patchOpts({ drawWallThicknessM: t })}
                        >
                          {Math.round(t * 1000)}mm
                        </button>
                      ))}
                    </div>
                  ) : (
                    <div className="popover-row">
                      <span>离地 {opts.drawOpeningSillM.toFixed(2)}m</span>
                      <input
                        type="range"
                        min={0}
                        max={1.5}
                        step={0.05}
                        value={opts.drawOpeningSillM}
                        onChange={(e) =>
                          patchOpts({ drawOpeningSillM: parseFloat(e.target.value) })
                        }
                      />
                      <span>洞高 {opts.drawOpeningHeightM.toFixed(2)}m</span>
                      <input
                        type="range"
                        min={0.6}
                        max={2.6}
                        step={0.05}
                        value={opts.drawOpeningHeightM}
                        onChange={(e) =>
                          patchOpts({ drawOpeningHeightM: parseFloat(e.target.value) })
                        }
                      />
                    </div>
                  )}
                </div>
              )}

              <div className="floating-dock">
                <button
                  className={opts.activeTool === "navigate" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("navigate")}
                  title="浏览与拖动摆件 (V)"
                >
                  <IconPointer size={14} />
                  <span>浏览</span>
                  <kbd>V</kbd>
                </button>
                <span className="hud-divider" />
                <button
                  className={opts.activeTool === "draw_wall" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("draw_wall")}
                  title="画墙 (W)"
                >
                  <IconWall size={14} />
                  <span>画墙</span>
                  <kbd>W</kbd>
                </button>
                <button
                  className={opts.activeTool === "draw_window" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("draw_window")}
                  title="画窗 (N)"
                >
                  <IconWindow size={14} />
                  <span>画窗</span>
                  <kbd>N</kbd>
                </button>
                <button
                  className={opts.activeTool === "draw_door" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("draw_door")}
                  title="画门 (D)"
                >
                  <IconDoor size={14} />
                  <span>画门</span>
                  <kbd>D</kbd>
                </button>
                <button
                  className={opts.activeTool === "draw_sliding" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("draw_sliding")}
                  title="推拉门"
                >
                  <span>推拉门</span>
                </button>
                <span className="hud-divider" />
                <button
                  className={opts.activeTool === "measure" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("measure")}
                  title="3D 尺子测距 (M)"
                >
                  <IconRuler size={14} />
                  <span>测距</span>
                  <kbd>M</kbd>
                </button>
                <button
                  className={
                    opts.activeTool === "delete" ? "dock-btn danger active" : "dock-btn danger"
                  }
                  onClick={() => selectTool("delete")}
                  title="删除构件 (X)"
                >
                  <IconTrash size={14} />
                  <span>删除</span>
                  <kbd>X</kbd>
                </button>
              </div>
            </div>
          )}

          {/* Bottom-Right Collapsible Minimap */}
          {sceneData && viewMode !== "legends" && (
            <Minimap
              doc={sceneData.document}
              camera={camLive}
              onTeleport={(x, y) => {
                setViewMode("3d");
                setActiveCamPreset("walk");
                vpRef.current?.teleportToCadPoint(x, y);
                patchOpts({
                  cameraMode: "walk",
                  showCeiling: true,
                  activeTool: "navigate",
                });
              }}
            />
          )}

          {/* Full CAD Legend Cutout Gallery */}
          {viewMode === "legends" && sceneData && (
            <LegendGallery
              legends={sceneData.legends}
              onLocateLegend={handleLocateLegend}
              onClose={() => setViewMode("3d")}
            />
          )}
        </main>

        {/* Right Contextual Inspector */}
        <aside className={effectiveRightOpen ? "sidebar right" : "sidebar right collapsed"}>
          <div className="panel-tabs cols-3">
            <button
              className={rightTab === "camera" ? "active" : ""}
              onClick={() => setRightTab("camera")}
            >
              视角光照
            </button>
            <button
              className={rightTab === "bob" ? "active" : ""}
              onClick={() => setRightTab("bob")}
            >
              模型摆件{placedModels.length > 0 ? ` (${placedModels.length})` : ""}
            </button>
            <button
              className={rightTab === "render" ? "active" : ""}
              onClick={() => setRightTab("render")}
            >
              渲染出图
            </button>
          </div>

          {rightTab === "camera" ? (
            <div className="panel-scroll">
              <section className="panel-sec">
                <div className="sec-head-row">
                  <h3>镜头焦段</h3>
                  <span className="sec-meta">
                    <IconCamera size={12} /> {opts.focalLengthMm}mm
                  </span>
                </div>
                <div className="focal-grid">
                  {FOCAL_PRESETS.map((fp) => (
                    <button
                      key={fp.mm}
                      className={opts.focalLengthMm === fp.mm ? "focal-chip active" : "focal-chip"}
                      onClick={() => patchOpts({ focalLengthMm: fp.mm })}
                    >
                      <strong>{fp.tag}</strong>
                      <span>{fp.mm}mm</span>
                    </button>
                  ))}
                </div>
              </section>

              <section className="panel-sec">
                <div className="sec-head-row">
                  <h3>自然阳光</h3>
                  <span className="sec-meta">
                    <IconSun size={12} /> {opts.sunAzimuthDeg}° / {opts.sunAltitudeDeg}°
                  </span>
                </div>
                <div className="sun-presets">
                  {SUN_PRESETS.map((sp) => {
                    const active =
                      opts.sunAzimuthDeg === sp.az && opts.sunAltitudeDeg === sp.alt;
                    return (
                      <button
                        key={sp.label}
                        className={active ? "chip active" : "chip"}
                        onClick={() =>
                          patchOpts({ sunAzimuthDeg: sp.az, sunAltitudeDeg: sp.alt })
                        }
                      >
                        {sp.label}
                      </button>
                    );
                  })}
                </div>
              </section>

              <section className="panel-sec">
                <button
                  className="collapse-toggle"
                  onClick={() => setShowProCamera((v) => !v)}
                  aria-expanded={showProCamera}
                >
                  <span className="collapse-title">专业摄影与光照微调</span>
                  {showProCamera ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
                </button>

                {showProCamera && (
                  <div className="collapse-body">
                    <label className="toggle-row">
                      <span>两点透视（墙线垂直）</span>
                      <input
                        type="checkbox"
                        checked={opts.twoPointPerspective}
                        onChange={(e) => patchOpts({ twoPointPerspective: e.target.checked })}
                      />
                    </label>
                    {opts.twoPointPerspective && (
                      <label className="slider-row">
                        <span>竖向镜头移轴</span>
                        <strong>{Math.round(opts.shiftY * 100)}%</strong>
                        <input
                          type="range"
                          min={-0.3}
                          max={0.3}
                          step={0.01}
                          value={opts.shiftY}
                          onChange={(e) => patchOpts({ shiftY: parseFloat(e.target.value) })}
                        />
                      </label>
                    )}
                    <label className="slider-row">
                      <span>机位眼高</span>
                      <strong>{opts.eyeHeightM.toFixed(2)} m</strong>
                      <input
                        type="range"
                        min={0.8}
                        max={1.8}
                        step={0.05}
                        value={opts.eyeHeightM}
                        onChange={(e) => patchOpts({ eyeHeightM: parseFloat(e.target.value) })}
                      />
                    </label>
                    <label className="slider-row">
                      <span>太阳方位角</span>
                      <strong>{opts.sunAzimuthDeg}°</strong>
                      <input
                        type="range"
                        min={0}
                        max={360}
                        step={2}
                        value={opts.sunAzimuthDeg}
                        onChange={(e) => patchOpts({ sunAzimuthDeg: parseFloat(e.target.value) })}
                      />
                    </label>
                    <label className="slider-row">
                      <span>太阳高度角</span>
                      <strong>{opts.sunAltitudeDeg}°</strong>
                      <input
                        type="range"
                        min={6}
                        max={80}
                        step={2}
                        value={opts.sunAltitudeDeg}
                        onChange={(e) => patchOpts({ sunAltitudeDeg: parseFloat(e.target.value) })}
                      />
                    </label>
                  </div>
                )}
              </section>
            </div>
          ) : rightTab === "bob" ? (
            <BobPanel
              status={bobStatus}
              presets={bobPresets}
              placedModels={placedModels}
              selectedModelId={selectedModelId}
              useGpu={useGpu}
              getDropPointCad={() => vpRef.current?.getFloorDropPointCad() ?? [0, 0]}
              onSelectModel={(id) => {
                setSelectedModelId(id);
                vpRef.current?.selectBobModel(id);
              }}
              onPlaceGlbModel={async (model, glbBytes, presetId) => {
                if (glbBytes) {
                  bobGlbCacheRef.current.set(model.id, glbBytes.slice(0));
                  await vpRef.current?.upsertBobGlbModel(
                    model.id,
                    glbBytes,
                    model.position_cad,
                    model.yaw_deg,
                    model.scale
                  );
                } else if (!isTauriRuntime()) {
                  const spec = (presetId && PRESET_PLACEHOLDER_SPEC[presetId]) || {
                    size: [1.0, 0.65, 0.5] as [number, number, number],
                    color: 0x9c7853,
                  };
                  vpRef.current?.upsertBobPlaceholderModel(
                    model.id,
                    spec.size,
                    spec.color,
                    model.position_cad,
                    model.yaw_deg,
                    model.scale
                  );
                }
                setPlacedModels((prev) => [model, ...prev]);
                setSelectedModelId(model.id);
              }}
              onUpdatePlacedTransform={handleUpdatePlacedTransform}
              onRemovePlacedModel={handleRemovePlacedModel}
              onFocusCadPoint={(cx, cy) => {
                setViewMode("3d");
                setActiveCamPreset("walk");
                vpRef.current?.teleportToCadPoint(cx, cy - 2.0, cx, cy, 24);
                patchOpts({
                  cameraMode: "walk",
                  showCeiling: false,
                  activeTool: "navigate",
                });
              }}
              onOpenLightbox={(img) => setLightboxImage(img)}
              onStatusMsg={(msg) => notify(msg)}
            />
          ) : (
            <RenderPanel
              bobStatus={bobStatus}
              renderMode={renderMode}
              onChangeRenderMode={setRenderMode}
              useGpu={useGpu}
              onChangeUseGpu={setUseGpu}
              renderingBob={renderingBob}
              bobStyle={bobStyle}
              onChangeBobStyle={setBobStyle}
              bobQuality={bobQuality}
              onChangeBobQuality={setBobQuality}
              bobRender={bobRender}
              renderHistory={renderHistory}
              onSelectHistoryRender={(item) => setBobRender(item.payload)}
              onRunBobRender={handleRunBobRender}
              roomName={roomName}
              onChangeRoomName={setRoomName}
              stylePreset={stylePreset}
              stylePresets={STYLE_PRESETS}
              onChangeStylePreset={setStylePreset}
              userPrompt={userPrompt}
              onChangeUserPrompt={setUserPrompt}
              exportingPasses={exportingPasses}
              passes={passes}
              savedDir={savedDir}
              onExportPasses={handleExportPasses}
              onOpenLightbox={(img) => setLightboxImage(img)}
            />
          )}
        </aside>
      </div>

      {/* Pro Bottom Status Bar (quiet, context-sensitive like Blender / Rhino / VS Code) */}
      {sceneData && (
        <footer className="statusbar">
          <span className="status-left">{footerMouseHint}</span>
          <span className="status-right">
            <span>{sceneData.document.walls.length} 墙</span>
            <span>{sceneData.document.openings.length} 门窗</span>
            <span>{sceneData.document.furniture.length + placedModels.length} 家具</span>
            <span className="status-sep">·</span>
            <span>Tab 全屏</span>
          </span>
        </footer>
      )}

      {/* Pro Command Palette (⌘K) */}
      <CommandPalette open={cmdOpen} items={commandItems} onClose={() => setCmdOpen(false)} />

      {/* Fullscreen Lightbox */}
      {lightboxImage && (
        <div className="lightbox-backdrop" onClick={() => setLightboxImage(null)}>
          <div className="lightbox-box" onClick={(e) => e.stopPropagation()}>
            <div className="lightbox-top">
              <strong>{lightboxImage.label}</strong>
              <div className="lightbox-actions">
                <a
                  className="btn-ghost"
                  href={lightboxImage.dataUrl}
                  download={`planova-${Date.now()}.png`}
                >
                  <IconDownload size={13} />
                  <span>保存图片</span>
                </a>
                <button className="btn-ghost" onClick={() => setLightboxImage(null)}>
                  <IconX size={14} />
                  <span>关闭</span>
                </button>
              </div>
            </div>
            <img src={lightboxImage.dataUrl} alt={lightboxImage.label} />
          </div>
        </div>
      )}
    </div>
  );
};
