import React, { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  InteriorViewport,
  type ActiveTool,
  type CameraMode,
  type ViewportOptions,
} from "./viewport/InteriorViewport";
import { Minimap } from "./components/Minimap";
import { LegendGallery } from "./components/LegendGallery";
import { BobPanel } from "./components/BobPanel";
import type {
  BobPlacedModel,
  CadLegend,
  CameraLiveState,
  ExportedPass,
  ScenePayload,
} from "./types";

type WorkspaceView = "3d" | "plan" | "legends";
type LeftTab = "layers" | "items";
type RightTab = "camera" | "bob" | "render";

const FOCAL_PRESETS = [16, 20, 24, 28, 35, 50];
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

const TOOL_DEFAULTS: Record<string, { sill: number; height: number; hint: string }> = {
  draw_wall: {
    sill: 0,
    height: 2.85,
    hint: "补画墙体：点击起点和终点（自动吸附 CAD 端点与正交 · 右键平移 · Esc 退出）",
  },
  draw_door: {
    sill: 0.0,
    height: 2.1,
    hint: "补画房门：沿墙点击门洞左右两点（自动挖洞并补齐过梁）",
  },
  draw_window: {
    sill: 0.85,
    height: 1.55,
    hint: "补画窗户：沿墙点击窗洞左右两点（自动挖洞并生成窗框玻璃）",
  },
  draw_sliding: {
    sill: 0.02,
    height: 2.35,
    hint: "补画推拉门：沿墙点击左右两点",
  },
  delete: {
    sill: 0,
    height: 0,
    hint: "删除模式：悬停任意墙体或门窗，点击左键删除（Cmd/Ctrl+Z 可撤销）",
  },
};

export const App: React.FC = () => {
  const viewportHostRef = useRef<HTMLDivElement | null>(null);
  const vpRef = useRef<InteriorViewport | null>(null);

  const [sceneData, setSceneData] = useState<ScenePayload | null>(null);
  const [statusMsg, setStatusMsg] = useState<string>("正在载入默认 T3 图纸...");
  const [toolHint, setToolHint] = useState<string | null>(null);
  const [camLive, setCamLive] = useState<CameraLiveState | null>(null);
  const [passes, setPasses] = useState<ExportedPass[]>([]);
  const [savedDir, setSavedDir] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);

  // Clean workspace & panel layout state
  const [viewMode, setViewMode] = useState<WorkspaceView>("3d");
  const [leftTab, setLeftTab] = useState<LeftTab>("layers");
  const [rightTab, setRightTab] = useState<RightTab>("camera");
  const [leftOpen, setLeftOpen] = useState(true);
  const [rightOpen, setRightOpen] = useState(true);
  const [showFrameGuide, setShowFrameGuide] = useState(false);
  const [lightboxImage, setLightboxImage] = useState<{ label: string; dataUrl: string } | null>(
    null
  );
  const [itemSearch, setItemSearch] = useState("");
  const [activeCamPreset, setActiveCamPreset] = useState<string>("birdeye");

  const [roomName, setRoomName] = useState("客厅");
  const [stylePreset, setStylePreset] = useState(STYLE_PRESETS[0]);
  const [userPrompt, setUserPrompt] = useState(
    "午后柔和自然光透过窗户洒在地板上，室内氛围温馨高级"
  );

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
    cadUnderlayOpacity: 0.85,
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

  const applyPayload = (payload: ScenePayload, reloadUnderlay = false) => {
    setSceneData(payload);
    vpRef.current?.loadMeshes(payload.meshes, payload.document.walls);
    if (reloadUnderlay && payload.cad_underlay) {
      vpRef.current?.loadCadUnderlay(payload.cad_underlay);
    }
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
      onDrawWall: async (start, end) => {
        try {
          const payload = await invoke<ScenePayload>("add_wall", {
            args: {
              start_x: start[0],
              start_y: start[1],
              end_x: end[0],
              end_y: end[1],
              thickness_m: optsRef.current.drawWallThicknessM,
            },
          });
          applyPayload(payload);
          setStatusMsg(`已补画墙体（当前 ${payload.document.walls.length} 段墙）`);
        } catch (e) {
          setStatusMsg(`补画墙体失败: ${String(e)}`);
        }
      },
      onDrawOpening: async (kind, start, end) => {
        try {
          const payload = await invoke<ScenePayload>("add_opening", {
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
          setStatusMsg(`已补画门窗（当前 ${payload.document.openings.length} 个门窗）`);
        } catch (e) {
          setStatusMsg(`补画门窗失败: ${String(e)}`);
        }
      },
      onDeleteElement: async (elementId) => {
        try {
          const payload = await invoke<ScenePayload>("delete_element", { elementId });
          applyPayload(payload);
          setStatusMsg(`已删除 ${elementId}（Cmd/Ctrl+Z 可撤销）`);
        } catch (e) {
          setStatusMsg(`删除失败: ${String(e)}`);
        }
      },
    });
    vpRef.current = vp;

    let cancelled = false;
    invoke<ScenePayload>("load_default_dxf")
      .then((payload) => {
        if (cancelled) return;
        setSceneData(payload);
        vp.loadMeshes(payload.meshes, payload.document.walls);
        if (payload.cad_underlay) {
          vp.loadCadUnderlay(payload.cad_underlay);
        }
        vp.resetBirdEyeView();
        setStatusMsg(
          `${payload.document.walls.length} 墙体 · ${payload.document.openings.length} 门窗 · ${payload.document.furniture.length} 家具 · ${payload.legends.length} 图例`
        );
      })
      .catch((err) => {
        if (!cancelled) setStatusMsg(`加载异常: ${String(err)}`);
      });

    const onShortcut = async (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        const cmd = e.shiftKey ? "redo_edit" : "undo_edit";
        const payload = await invoke<ScenePayload>(cmd);
        applyPayload(payload);
        setStatusMsg(e.shiftKey ? "已重做" : "已撤销");
        return;
      }
      const k = e.key.toLowerCase();
      if (e.key === "Escape" || k === "v") {
        patchOpts({ activeTool: "navigate" });
        setToolHint(null);
      } else if (k === "w" && optsRef.current.cameraMode !== "walk") {
        selectTool("draw_wall");
      } else if (k === "n" && optsRef.current.cameraMode !== "walk") {
        selectTool("draw_window");
      } else if (k === "d" && optsRef.current.cameraMode !== "walk") {
        selectTool("draw_door");
      } else if (k === "x" && optsRef.current.cameraMode !== "walk") {
        selectTool("delete");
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
    setOpts((prev) => {
      const next = { ...prev, ...partial };
      vpRef.current?.updateOptions(partial);
      return next;
    });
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
    } else if (preset === "living") {
      vpRef.current?.teleportToCadPoint(0.2, -2.1, -0.2, 1.8, 20);
      setRoomName("客厅");
      patchOpts({
        cameraMode: "walk",
        showCeiling: true,
        focalLengthMm: 20,
        activeTool: "navigate",
        showCadUnderlay: false,
      });
    } else if (preset === "bedroom") {
      vpRef.current?.teleportToCadPoint(-2.3, -0.1, -4.1, 2.2, 20);
      setRoomName("主卧");
      patchOpts({
        cameraMode: "walk",
        showCeiling: true,
        focalLengthMm: 20,
        activeTool: "navigate",
        showCadUnderlay: false,
      });
    } else {
      patchOpts({
        cameraMode: "walk",
        showCeiling: true,
        activeTool: "navigate",
      });
    }
  };

  const selectTool = (tool: ActiveTool) => {
    setViewMode(tool === "navigate" ? "3d" : "plan");
    const def = TOOL_DEFAULTS[tool];
    const patch: Partial<ViewportOptions> = { activeTool: tool };
    if (tool !== "navigate") {
      patch.showCadUnderlay = true;
      patch.showCeiling = false;
      if (optsRef.current.cameraMode === "walk") {
        vpRef.current?.setTopDownPlanView();
        setActiveCamPreset("plan");
        patch.cameraMode = "orbit";
      }
      if (def) {
        if (tool === "draw_door" || tool === "draw_window" || tool === "draw_sliding") {
          patch.drawOpeningSillM = def.sill;
          patch.drawOpeningHeightM = def.height;
        }
        setToolHint(def.hint);
      }
    } else {
      setToolHint(null);
    }
    patchOpts(patch);
  };

  const handleOpenDxf = async () => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "CAD 图纸 (DXF / DWG)", extensions: ["dxf", "dwg"] }],
      });
      if (typeof selected !== "string") return;
      setStatusMsg("正在解析 DXF...");
      const payload = await invoke<ScenePayload>("import_dxf", { path: selected });
      applyPayload(payload, true);
      vpRef.current?.resetBirdEyeView();
      setViewMode("3d");
      setActiveCamPreset("birdeye");
      setStatusMsg(
        `已导入 ${payload.document.meta.name} · ${payload.document.walls.length} 墙 · ${payload.document.openings.length} 门窗 · ${payload.legends.length} 图例`
      );
    } catch (e) {
      setStatusMsg(`导入失败: ${String(e)}`);
    }
  };

  const handleCeilingHeight = async (heightM: number) => {
    try {
      const payload = await invoke<ScenePayload>("set_ceiling_height", { heightM });
      applyPayload(payload);
      patchOpts({ ceilingHeightM: heightM });
    } catch (e) {
      setStatusMsg(String(e));
    }
  };

  const handleUndo = async () => {
    const payload = await invoke<ScenePayload>("undo_edit");
    applyPayload(payload);
    setStatusMsg("已撤销");
  };

  const handleRedo = async () => {
    const payload = await invoke<ScenePayload>("redo_edit");
    applyPayload(payload);
    setStatusMsg("已重做");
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
      setStatusMsg(`定位至图例 ${legend.id} [${legend.suggested_label}]（共 ${legend.count} 处）`);
    }
  };

  const handleExportPasses = async () => {
    if (!vpRef.current) return;
    if (viewMode === "legends") setViewMode("3d");
    setExporting(true);
    setSavedDir(null);
    setRightOpen(true);
    setRightTab("render");
    try {
      const res = await vpRef.current.exportPasses(1536, 1024);
      setPasses(res);
      const tag = `shot-${new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19)}`;
      const saved = await invoke<{ output_dir: string; prompt: string }>("save_passes", {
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
      setStatusMsg(`已导出 4 通道参照图 + Prompt`);
    } catch (e) {
      setStatusMsg(`导出失败: ${String(e)}`);
    } finally {
      setExporting(false);
    }
  };

  const filteredFurniture = useMemo(() => {
    const list = sceneData?.document.furniture ?? [];
    const q = itemSearch.trim().toLowerCase();
    if (!q) return list;
    return list.filter(
      (f) =>
        f.id.toLowerCase().includes(q) ||
        f.kind.toLowerCase().includes(q) ||
        f.label.toLowerCase().includes(q)
    );
  }, [sceneData, itemSearch]);

  const ceilingH = sceneData?.document.meta.default_ceiling_height_m ?? 2.85;
  const isDrawingTool = opts.activeTool !== "navigate" && opts.activeTool !== "delete";

  return (
    <div className="studio-shell">
      {/* Slim, calm 3-zone Topbar */}
      <header className="topbar">
        <div className="top-left">
          <div className="brand">
            <span className="brand-mark" />
            <strong>Planova</strong>
          </div>
          <span className="doc-pill" title={sceneData?.document.meta.name}>
            {sceneData?.document.meta.name ?? "未加载图纸"}
          </span>
          <button className="btn-ghost" onClick={handleOpenDxf} title="导入新的 T3 DXF 图纸">
            导入 DXF
          </button>
          <div className="icon-group">
            <button className="btn-icon" onClick={handleUndo} title="撤销 (Cmd/Ctrl+Z)">
              ↶
            </button>
            <button className="btn-icon" onClick={handleRedo} title="重做 (Cmd/Ctrl+Shift+Z)">
              ↷
            </button>
          </div>
        </div>

        {/* Center Primary Mode Switcher */}
        <nav className="mode-switcher">
          <button
            className={viewMode === "3d" ? "active" : ""}
            onClick={() => switchWorkspaceView("3d")}
          >
            3D 白模
          </button>
          <button
            className={viewMode === "plan" ? "active" : ""}
            onClick={() => switchWorkspaceView("plan")}
          >
            顶视绘墙
          </button>
          <button
            className={viewMode === "legends" ? "active" : ""}
            onClick={() => switchWorkspaceView("legends")}
          >
            CAD 图例 ({sceneData?.legends.length ?? 0})
          </button>
        </nav>

        <div className="top-right">
          <div className="icon-group">
            <button
              className={leftOpen ? "btn-icon active" : "btn-icon"}
              onClick={() => setLeftOpen((v) => !v)}
              title="折叠 / 展开左侧面板"
            >
              ◧
            </button>
            <button
              className={rightOpen ? "btn-icon active" : "btn-icon"}
              onClick={() => setRightOpen((v) => !v)}
              title="折叠 / 展开右侧面板"
            >
              ◨
            </button>
          </div>
          <button
            className="btn btn-primary"
            disabled={exporting}
            onClick={handleExportPasses}
          >
            {exporting ? "渲染通道中..." : "导出 AI 参照图"}
          </button>
        </div>
      </header>

      <div
        className="workspace"
        style={{
          gridTemplateColumns: `${leftOpen ? "244px" : "0px"} 1fr ${rightOpen ? "282px" : "0px"}`,
        }}
      >
        {/* Left Collapsible Inspector */}
        <aside className={leftOpen ? "sidebar left" : "sidebar left collapsed"}>
          <div className="panel-tabs">
            <button
              className={leftTab === "layers" ? "active" : ""}
              onClick={() => setLeftTab("layers")}
            >
              图层与显示
            </button>
            <button
              className={leftTab === "items" ? "active" : ""}
              onClick={() => setLeftTab("items")}
            >
              构件 ({sceneData?.document.furniture.length ?? 0})
            </button>
          </div>

          {leftTab === "layers" ? (
            <div className="panel-scroll">
              <section className="panel-sec">
                <h3>CAD 底图衬底</h3>
                <div className="toggle-list">
                  <label className="toggle-row">
                    <span>显示 CAD 底图</span>
                    <input
                      type="checkbox"
                      checked={opts.showCadUnderlay}
                      onChange={(e) => patchOpts({ showCadUnderlay: e.target.checked })}
                    />
                  </label>
                  <label className="toggle-row">
                    <span>墙体半透明透视</span>
                    <input
                      type="checkbox"
                      checked={opts.xrayWalls}
                      onChange={(e) => patchOpts({ xrayWalls: e.target.checked })}
                    />
                  </label>
                </div>
                {opts.showCadUnderlay && (
                  <label className="slider-row">
                    <span>底图浓度</span>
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
                <h3>白模结构与质感</h3>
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
                <div className="toggle-list">
                  <label className="toggle-row">
                    <span>建筑构造着色 (6类核查)</span>
                    <input
                      type="checkbox"
                      checked={opts.showStructureColor}
                      onChange={(e) => patchOpts({ showStructureColor: e.target.checked })}
                    />
                  </label>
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
                    <span>家具体块代理</span>
                    <input
                      type="checkbox"
                      checked={opts.showFurniture}
                      onChange={(e) => patchOpts({ showFurniture: e.target.checked })}
                    />
                  </label>
                  <label className="toggle-row">
                    <span>显示顶板</span>
                    <input
                      type="checkbox"
                      checked={opts.showCeiling}
                      onChange={(e) => patchOpts({ showCeiling: e.target.checked })}
                    />
                  </label>
                  <label className="toggle-row">
                    <span>室内自动藏近墙</span>
                    <input
                      type="checkbox"
                      checked={opts.autoHideBackWalls}
                      onChange={(e) => patchOpts({ autoHideBackWalls: e.target.checked })}
                    />
                  </label>
                </div>
                {opts.showStructureColor && (
                  <div className="struct-legend-grid">
                    <span><i style={{ background: "#d9534f" }} />构造柱/剪力墙</span>
                    <span><i style={{ background: "#9333ea" }} />烟道/包立管</span>
                    <span><i style={{ background: "#0ea5e9" }} />飘窗台+顶板</span>
                    <span><i style={{ background: "#64748b" }} />室外空调板</span>
                    <span><i style={{ background: "#f59e0b" }} />顶面结构梁</span>
                    <span><i style={{ background: "#10b981" }} />门窗过梁</span>
                  </div>
                )}
              </section>

              <section className="panel-sec">
                <h3>快捷键提示</h3>
                <div className="kbd-hints">
                  <div><kbd>0</kbd> 顶视绘墙 · <kbd>1</kbd> 鸟瞰</div>
                  <div><kbd>2</kbd> 客厅 · <kbd>3</kbd> 主卧</div>
                  <div><kbd>W</kbd> 画墙 · <kbd>N</kbd> 画窗 · <kbd>D</kbd> 画门</div>
                  <div><kbd>X</kbd> 删除 · <kbd>Esc</kbd> 回到浏览</div>
                </div>
              </section>
            </div>
          ) : rightTab === "bob" ? (
            <BobPanel
              sunAzimuthDeg={opts.sunAzimuthDeg}
              sunAltitudeDeg={opts.sunAltitudeDeg}
              showCeiling={opts.showCeiling}
              showFurniture={opts.showFurniture}
              getCameraPreset={() => vpRef.current?.getCameraPreset(roomName) ?? null}
              onPlaceGlbModel={async (model: BobPlacedModel, glbBytes: ArrayBuffer) => {
                await vpRef.current?.upsertBobGlbModel(
                  model.id,
                  glbBytes,
                  model.position_cad,
                  model.yaw_deg,
                  model.scale
                );
              }}
              onUpdatePlacedTransform={(id, posCad, yawDeg, scale) => {
                vpRef.current?.updateBobModelTransform(id, posCad, yawDeg, scale);
              }}
              onRemovePlacedModel={(id) => {
                vpRef.current?.removeBobModel(id);
              }}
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
              onStatusMsg={(msg) => setStatusMsg(msg)}
            />
          ) : (
            <div className="panel-scroll">
              <div className="panel-sec">
                <input
                  className="text-input"
                  value={itemSearch}
                  onChange={(e) => setItemSearch(e.target.value)}
                  placeholder="筛选家具或洁具..."
                />
                <div className="item-list">
                  {filteredFurniture.map((f) => (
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
                      <span className="item-name">{f.kind}</span>
                      <span className="item-dim">
                        {f.size_m[0].toFixed(1)}×{f.size_m[1].toFixed(1)}m
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          )}
        </aside>

        {/* Center 3D Viewport Stage */}
        <main className="viewport-stage">
          <div ref={viewportHostRef} className="viewport-canvas" />

          {/* Optional 3:2 Composition Frame Guide */}
          {showFrameGuide && viewMode !== "legends" && (
            <div className="frame-guide-overlay">
              <div className="frame-guide-box">
                <span className="frame-guide-tag">3:2 出图取景参考框 (1536×1024)</span>
              </div>
            </div>
          )}

          {/* Top-Left Floating Camera Preset Pill */}
          {viewMode !== "legends" && (
            <div className="hud-cam-bar">
              <button
                className={activeCamPreset === "birdeye" ? "active" : ""}
                onClick={() => jumpCameraPreset("birdeye")}
              >
                鸟瞰
              </button>
              <button
                className={activeCamPreset === "plan" ? "active" : ""}
                onClick={() => jumpCameraPreset("plan")}
              >
                顶视
              </button>
              <button
                className={activeCamPreset === "living" ? "active" : ""}
                onClick={() => jumpCameraPreset("living")}
              >
                客厅
              </button>
              <button
                className={activeCamPreset === "bedroom" ? "active" : ""}
                onClick={() => jumpCameraPreset("bedroom")}
              >
                主卧
              </button>
              <button
                className={activeCamPreset === "walk" ? "active" : ""}
                onClick={() => jumpCameraPreset("walk")}
              >
                漫游 WASD
              </button>
              <span className="hud-divider" />
              <button
                className={showFrameGuide ? "active" : ""}
                onClick={() => setShowFrameGuide((v) => !v)}
                title="显示 3:2 出图构图裁切框"
              >
                3:2 框
              </button>
            </div>
          )}

          {/* Contextual Tool Hint Banner */}
          {toolHint && viewMode !== "legends" && (
            <div className="hud-tool-banner">{toolHint}</div>
          )}

          {/* Bottom-Center Floating Tool Dock (with contextual parameter popover) */}
          {viewMode !== "legends" && (
            <div className="floating-dock-wrap">
              {isDrawingTool && (
                <div className="dock-popover">
                  {opts.activeTool === "draw_wall" ? (
                    <div className="popover-row">
                      <span>墙厚</span>
                      {WALL_THICK_PRESETS.map((t) => (
                        <button
                          key={t}
                          className={opts.drawWallThicknessM === t ? "mini-chip active" : "mini-chip"}
                          onClick={() => patchOpts({ drawWallThicknessM: t })}
                        >
                          {Math.round(t * 1000)}mm
                        </button>
                      ))}
                    </div>
                  ) : (
                    <div className="popover-row">
                      <span>底高 {opts.drawOpeningSillM.toFixed(2)}m</span>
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
                >
                  浏览
                </button>
                <span className="hud-divider" />
                <button
                  className={opts.activeTool === "draw_wall" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("draw_wall")}
                >
                  + 补画墙
                </button>
                <button
                  className={opts.activeTool === "draw_window" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("draw_window")}
                >
                  + 补画窗
                </button>
                <button
                  className={opts.activeTool === "draw_door" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("draw_door")}
                >
                  + 补画门
                </button>
                <button
                  className={opts.activeTool === "draw_sliding" ? "dock-btn active" : "dock-btn"}
                  onClick={() => selectTool("draw_sliding")}
                >
                  + 推拉门
                </button>
                <span className="hud-divider" />
                <button
                  className={
                    opts.activeTool === "delete" ? "dock-btn danger active" : "dock-btn danger"
                  }
                  onClick={() => selectTool("delete")}
                >
                  删除
                </button>
              </div>
            </div>
          )}

          {/* Subtle Bottom-Left Status Pill */}
          {viewMode !== "legends" && <div className="hud-status">{statusMsg}</div>}

          {/* Bottom-Right Collapsible Minimap with Live FOV Cone */}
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

        {/* Right Collapsible Inspector */}
        <aside className={rightOpen ? "sidebar right" : "sidebar right collapsed"}>
          <div className="panel-tabs">
            <button
              className={rightTab === "camera" ? "active" : ""}
              onClick={() => setRightTab("camera")}
            >
              相机光影
            </button>
            <button
              className={rightTab === "bob" ? "active" : ""}
              onClick={() => setRightTab("bob")}
            >
              Bob 光追
            </button>
            <button
              className={rightTab === "render" ? "active" : ""}
              onClick={() => setRightTab("render")}
            >
              AI 参照 ({passes.length})
            </button>
          </div>

          {rightTab === "camera" ? (
            <div className="panel-scroll">
              <section className="panel-sec">
                <h3>室内摄影镜头</h3>
                <div className="focal-row">
                  {FOCAL_PRESETS.map((mm) => (
                    <button
                      key={mm}
                      className={opts.focalLengthMm === mm ? "chip active" : "chip"}
                      onClick={() => patchOpts({ focalLengthMm: mm })}
                    >
                      {mm}mm
                    </button>
                  ))}
                </div>
                <label className="toggle-row">
                  <span>两点透视（竖线保持垂直）</span>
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
                  <span>人视机位高度</span>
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
              </section>

              <section className="panel-sec">
                <h3>太阳光照时段</h3>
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
                <label className="slider-row">
                  <span>方位角</span>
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
                  <span>高度角</span>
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
              </section>
            </div>
          ) : rightTab === "bob" ? (
            <BobPanel
              sunAzimuthDeg={opts.sunAzimuthDeg}
              sunAltitudeDeg={opts.sunAltitudeDeg}
              showCeiling={opts.showCeiling}
              showFurniture={opts.showFurniture}
              getCameraPreset={() => vpRef.current?.getCameraPreset(roomName) ?? null}
              onPlaceGlbModel={async (model: BobPlacedModel, glbBytes: ArrayBuffer) => {
                await vpRef.current?.upsertBobGlbModel(
                  model.id,
                  glbBytes,
                  model.position_cad,
                  model.yaw_deg,
                  model.scale
                );
              }}
              onUpdatePlacedTransform={(id, posCad, yawDeg, scale) => {
                vpRef.current?.updateBobModelTransform(id, posCad, yawDeg, scale);
              }}
              onRemovePlacedModel={(id) => {
                vpRef.current?.removeBobModel(id);
              }}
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
              onStatusMsg={(msg) => setStatusMsg(msg)}
            />
          ) : (
            <div className="panel-scroll">
              <section className="panel-sec">
                <h3>生图提示词配置</h3>
                <label className="field-label">当前房间</label>
                <input
                  className="text-input"
                  value={roomName}
                  onChange={(e) => setRoomName(e.target.value)}
                  placeholder="如：客厅、主卧"
                />
                <label className="field-label">家装风格</label>
                <select
                  className="text-input"
                  value={stylePreset}
                  onChange={(e) => setStylePreset(e.target.value)}
                >
                  {STYLE_PRESETS.map((s) => (
                    <option key={s} value={s}>
                      {s}
                    </option>
                  ))}
                </select>
                <label className="field-label">补充描述</label>
                <textarea
                  className="text-input"
                  rows={3}
                  value={userPrompt}
                  onChange={(e) => setUserPrompt(e.target.value)}
                  placeholder="补充材质、软装与灯光氛围..."
                />
                <button
                  className="btn btn-primary full-width"
                  disabled={exporting}
                  onClick={handleExportPasses}
                >
                  {exporting ? "正在渲染 4 通道..." : "按当前机位生成 4 通道"}
                </button>
              </section>

              <section className="panel-sec">
                <h3>通道预览（点击放大）</h3>
                {passes.length === 0 ? (
                  <div className="empty-hint">
                    选好室内构图后点击上方按钮，自动导出 Clay / Depth / Lineart / Segment 四张像素对齐参照图。
                  </div>
                ) : (
                  <div className="pass-grid">
                    {passes.map((p) => (
                      <div
                        key={p.name}
                        className="pass-card"
                        onClick={() => setLightboxImage({ label: p.label, dataUrl: p.dataUrl })}
                        title="点击全屏查看大图"
                      >
                        <img src={p.dataUrl} alt={p.label} />
                        <span>{p.label}</span>
                      </div>
                    ))}
                  </div>
                )}
                {savedDir && <div className="saved-note">导出目录：{savedDir}</div>}
              </section>
            </div>
          )}
        </aside>
      </div>

      {/* Fullscreen Lightbox for inspecting exported AI reference passes & Bob renders */}
      {lightboxImage && (
        <div className="lightbox-backdrop" onClick={() => setLightboxImage(null)}>
          <div className="lightbox-box" onClick={(e) => e.stopPropagation()}>
            <div className="lightbox-top">
              <strong>{lightboxImage.label}</strong>
              <button className="btn-ghost" onClick={() => setLightboxImage(null)}>
                关闭 (Esc)
              </button>
            </div>
            <img src={lightboxImage.dataUrl} alt={lightboxImage.label} />
          </div>
        </div>
      )}
    </div>
  );
};
