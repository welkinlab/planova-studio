import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type {
  BobEvalPayload,
  BobPlacedModel,
  BobPresetTemplate,
  BobSceneRenderPayload,
  BobStatus,
  CameraPreset,
} from "../types";

interface BobPanelProps {
  sunAzimuthDeg: number;
  sunAltitudeDeg: number;
  showCeiling: boolean;
  showFurniture: boolean;
  getCameraPreset: () => CameraPreset | null;
  onPlaceGlbModel: (
    model: BobPlacedModel,
    glbBytes: ArrayBuffer
  ) => Promise<void>;
  onUpdatePlacedTransform: (
    id: string,
    posCad: [number, number, number],
    yawDeg: number,
    scale: number
  ) => void;
  onRemovePlacedModel: (id: string) => void;
  onFocusCadPoint: (cadX: number, cadY: number) => void;
  onOpenLightbox: (img: { label: string; dataUrl: string }) => void;
  onStatusMsg: (msg: string) => void;
}

const RENDER_QUALITIES = [
  { id: "fast", label: "快速 (800×534 · 24spp)", width: 800, height: 534, spp: 24 },
  { id: "std", label: "标准 (1280×854 · 48spp)", width: 1280, height: 854, spp: 48 },
  { id: "high", label: "高清 (1600×1066 · 96spp)", width: 1600, height: 1066, spp: 96 },
];

const RENDER_STYLES = [
  { id: "interior_daylight", label: "自然天光室内（实景材质）" },
  { id: "clay_studio", label: "建筑白模棚拍（纯净素模）" },
  { id: "warm_evening", label: "黄昏暖调室内（氛围灯光）" },
];

function base64ToArrayBuffer(b64: string): ArrayBuffer {
  const bin = atob(b64);
  const len = bin.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    bytes[i] = bin.charCodeAt(i);
  }
  return bytes.buffer;
}

export const BobPanel: React.FC<BobPanelProps> = ({
  sunAzimuthDeg,
  sunAltitudeDeg,
  showCeiling,
  showFurniture,
  getCameraPreset,
  onPlaceGlbModel,
  onUpdatePlacedTransform,
  onRemovePlacedModel,
  onFocusCadPoint,
  onOpenLightbox,
  onStatusMsg,
}) => {
  const [status, setStatus] = useState<BobStatus | null>(null);
  const [presets, setPresets] = useState<BobPresetTemplate[]>([]);
  const [selectedPresetId, setSelectedPresetId] = useState<string>("");
  const [modelName, setModelName] = useState<string>("胡桃木圆角茶几");
  const [materialPreset, setMaterialPreset] = useState<string>("walnut");
  const [script, setScript] = useState<string>("");

  // Scene Path-Tracing Render state
  const [renderStyle, setRenderStyle] = useState<string>("interior_daylight");
  const [qualityId, setQualityId] = useState<string>("fast");
  const [useGpu, setUseGpu] = useState<boolean>(true);
  const [renderingScene, setRenderingScene] = useState<boolean>(false);
  const [sceneRender, setSceneRender] = useState<BobSceneRenderPayload | null>(null);

  // Script -> GLB state
  const [posX, setPosX] = useState<number>(0);
  const [posY, setPosY] = useState<number>(0);
  const [posZ, setPosZ] = useState<number>(0);
  const [yawDeg, setYawDeg] = useState<number>(0);
  const [buildingModel, setBuildingModel] = useState<boolean>(false);
  const [evalRes, setEvalRes] = useState<BobEvalPayload | null>(null);
  const [placedModels, setPlacedModels] = useState<BobPlacedModel[]>([]);

  useEffect(() => {
    invoke<BobStatus>("bob_status")
      .then((st) => {
        setStatus(st);
        setUseGpu(st.supports_gpu);
      })
      .catch(() => setStatus(null));

    invoke<BobPresetTemplate[]>("bob_presets")
      .then((list) => {
        setPresets(list);
        if (list.length > 0) {
          setSelectedPresetId(list[0].id);
          setModelName(list[0].name);
          setMaterialPreset(list[0].default_material);
          setScript(list[0].script);
        }
      })
      .catch(() => {});
  }, []);

  const handleSelectPreset = (preset: BobPresetTemplate) => {
    setSelectedPresetId(preset.id);
    setModelName(preset.name);
    setMaterialPreset(preset.default_material);
    setScript(preset.script);
    setEvalRes(null);
  };

  const handleRenderScene = async () => {
    const cam = getCameraPreset();
    if (!cam) return;
    const q = RENDER_QUALITIES.find((x) => x.id === qualityId) ?? RENDER_QUALITIES[0];
    setRenderingScene(true);
    onStatusMsg("正在使用 Bob 物理路径追踪渲染当前机位...");
    try {
      const saveTag = `bob-${new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19)}`;
      const res = await invoke<BobSceneRenderPayload>("bob_render_scene", {
        args: {
          camera_pos_cad: cam.position,
          camera_target_cad: cam.target,
          focal_length_mm: cam.focal_length_mm,
          sun: {
            azimuth_deg: sunAzimuthDeg,
            altitude_deg: sunAltitudeDeg,
            color_temp_k: 5200,
          },
          show_ceiling: showCeiling,
          show_furniture: showFurniture,
          width: q.width,
          height: q.height,
          spp: q.spp,
          use_gpu: useGpu,
          style_mode: renderStyle,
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
      setSceneRender(res);
      onStatusMsg(`Bob 光追渲染完成（${res.elapsed_ms}ms）`);
    } catch (e) {
      onStatusMsg(`Bob 渲染失败: ${String(e)}`);
    } finally {
      setRenderingScene(false);
    }
  };

  const handleBuildAndPlace = async () => {
    if (!script.trim()) return;
    setBuildingModel(true);
    onStatusMsg("正在运行 Bob 构建参数化实体并生成 GLB...");
    try {
      const res = await invoke<BobEvalPayload>("bob_eval_model", {
        args: {
          script,
          export_glb: true,
          render_preview: true,
          width: 480,
          height: 320,
          spp: 16,
          use_gpu: useGpu,
        },
      });
      setEvalRes(res);
      if (!res.ok || !res.glb_base64) {
        onStatusMsg(`Bob 建模报错: ${res.error ?? "未输出 GLB"}`);
        return;
      }
      const id = `bob-${Date.now().toString(36)}`;
      const placed: BobPlacedModel = {
        id,
        name: modelName.trim() || "Bob 实体",
        script,
        position_cad: [posX, posY, posZ],
        yaw_deg: yawDeg,
        scale: 1.0,
        material_preset: materialPreset,
        preview_data_url: res.preview_data_url,
      };
      const buf = base64ToArrayBuffer(res.glb_base64);
      await onPlaceGlbModel(placed, buf);
      setPlacedModels((prev) => [placed, ...prev]);
      onStatusMsg(`已将 Bob 模型「${placed.name}」加载至 3D 视口（${res.elapsed_ms}ms）`);
    } catch (e) {
      onStatusMsg(`Bob 建模失败: ${String(e)}`);
    } finally {
      setBuildingModel(false);
    }
  };

  const updateModelField = (
    id: string,
    patch: Partial<Pick<BobPlacedModel, "position_cad" | "yaw_deg" | "scale">>
  ) => {
    setPlacedModels((prev) =>
      prev.map((m) => {
        if (m.id !== id) return m;
        const next = { ...m, ...patch };
        onUpdatePlacedTransform(id, next.position_cad, next.yaw_deg, next.scale);
        return next;
      })
    );
  };

  const handleRemove = (id: string) => {
    onRemovePlacedModel(id);
    setPlacedModels((prev) => prev.filter((m) => m.id !== id));
    onStatusMsg("已移除场景中的 Bob 模型");
  };

  const partEntries = evalRes ? Object.entries(evalRes.parts) : [];

  return (
    <div className="panel-scroll">
      {/* Bob Engine Status */}
      <section className="panel-sec">
        <h3>Bob 3D 光追引擎</h3>
        {status ? (
          status.available ? (
            <div className="bob-status-box ok">
              <div className="bob-status-head">
                <span className="bob-dot ok" />
                <strong>{status.version ?? "Bob Ready"}</strong>
                {status.bundled && <span className="bob-badge">内置引擎</span>}
                {status.supports_gpu && <span className="bob-badge">Metal GPU</span>}
              </div>
              {status.devices.length > 0 && (
                <div className="bob-device-lines">
                  {status.devices.map((d) => (
                    <div key={d}>{d}</div>
                  ))}
                </div>
              )}
            </div>
          ) : (
            <div className="bob-status-box err">
              <div className="bob-status-head">
                <span className="bob-dot err" />
                <strong>未检测到 bob 二进制</strong>
              </div>
              <p className="bob-hint">{status.install_hint}</p>
            </div>
          )
        ) : (
          <div className="empty-hint">正在检测本机 Bob 引擎...</div>
        )}
      </section>

      {/* Section 1: One-click Path-Traced Scene Render */}
      <section className="panel-sec">
        <h3>一键本地光追渲染</h3>
        <label className="field-label">渲染氛围</label>
        <select
          className="text-input"
          value={renderStyle}
          onChange={(e) => setRenderStyle(e.target.value)}
        >
          {RENDER_STYLES.map((s) => (
            <option key={s.id} value={s.id}>
              {s.label}
            </option>
          ))}
        </select>

        <label className="field-label">分辨率与采样</label>
        <select
          className="text-input"
          value={qualityId}
          onChange={(e) => setQualityId(e.target.value)}
        >
          {RENDER_QUALITIES.map((q) => (
            <option key={q.id} value={q.id}>
              {q.label}
            </option>
          ))}
        </select>

        {status?.supports_gpu && (
          <label className="toggle-row">
            <span>启用 Metal GPU 硬件光追</span>
            <input
              type="checkbox"
              checked={useGpu}
              onChange={(e) => setUseGpu(e.target.checked)}
            />
          </label>
        )}

        <button
          className="btn btn-primary full-width"
          disabled={!status?.available || renderingScene}
          onClick={handleRenderScene}
        >
          {renderingScene ? "光追渲染中..." : "按当前机位光追渲染"}
        </button>

        {sceneRender && (
          <div className="bob-render-result">
            <div
              className="pass-card"
              onClick={() =>
                onOpenLightbox({
                  label: `Bob 光追渲染 (${sceneRender.elapsed_ms}ms)`,
                  dataUrl: sceneRender.image_data_url,
                })
              }
              title="点击放大查看高清渲染图"
            >
              <img src={sceneRender.image_data_url} alt="Bob 光追渲染结果" />
              <span>Bob 光追成图 · {sceneRender.elapsed_ms}ms（点击放大）</span>
            </div>
            {sceneRender.render_stats && (
              <div className="bob-stats-line">{sceneRender.render_stats}</div>
            )}
            {sceneRender.saved_path && (
              <div className="saved-note">已保存：{sceneRender.saved_path}</div>
            )}
          </div>
        )}
      </section>

      {/* Section 2: Parametric .pipe Modeling -> GLB in Viewport */}
      <section className="panel-sec">
        <h3>参数化建模 (.pipe → GLB)</h3>
        <div className="bob-preset-grid">
          {presets.map((p) => (
            <button
              key={p.id}
              className={selectedPresetId === p.id ? "chip active" : "chip"}
              onClick={() => handleSelectPreset(p)}
              title={p.description}
            >
              {p.name}
            </button>
          ))}
        </div>

        <label className="field-label">构件名称</label>
        <input
          className="text-input"
          value={modelName}
          onChange={(e) => setModelName(e.target.value)}
        />

        <label className="field-label">Bob-Pipe 脚本（Z 向上 · 米）</label>
        <textarea
          className="text-input pipe-editor"
          rows={7}
          spellCheck={false}
          value={script}
          onChange={(e) => setScript(e.target.value)}
        />

        <div className="bob-coord-grid">
          <label>
            <span>X (m)</span>
            <input
              type="number"
              step={0.1}
              className="text-input"
              value={posX}
              onChange={(e) => setPosX(parseFloat(e.target.value) || 0)}
            />
          </label>
          <label>
            <span>Y (m)</span>
            <input
              type="number"
              step={0.1}
              className="text-input"
              value={posY}
              onChange={(e) => setPosY(parseFloat(e.target.value) || 0)}
            />
          </label>
          <label>
            <span>Z (m)</span>
            <input
              type="number"
              step={0.05}
              className="text-input"
              value={posZ}
              onChange={(e) => setPosZ(parseFloat(e.target.value) || 0)}
            />
          </label>
          <label>
            <span>旋转°</span>
            <input
              type="number"
              step={15}
              className="text-input"
              value={yawDeg}
              onChange={(e) => setYawDeg(parseFloat(e.target.value) || 0)}
            />
          </label>
        </div>

        <button
          className="btn btn-primary full-width"
          disabled={!status?.available || buildingModel}
          onClick={handleBuildAndPlace}
        >
          {buildingModel ? "构建 GLB 中..." : "生成 GLB 并放入 3D 视口"}
        </button>

        {evalRes && (
          <div className={evalRes.ok ? "bob-diag-box ok" : "bob-diag-box err"}>
            {evalRes.error ? (
              <div className="bob-err-text">{evalRes.error}</div>
            ) : (
              <>
                <div className="bob-diag-summary">
                  <span>耗时 {evalRes.elapsed_ms}ms</span>
                  <span>{partEntries.length} 个实体</span>
                </div>
                {partEntries.map(([name, info]) => (
                  <div key={name} className="bob-part-line">
                    <strong>{name}</strong>
                    <span>
                      {info.faces} 面 · {info.watertight ? "流形闭合" : "非封闭"} ·{" "}
                      {(info.bbox_max[0] - info.bbox_min[0]).toFixed(2)}×
                      {(info.bbox_max[1] - info.bbox_min[1]).toFixed(2)}×
                      {(info.bbox_max[2] - info.bbox_min[2]).toFixed(2)}m
                    </span>
                  </div>
                ))}
                {evalRes.warnings.map((w, idx) => (
                  <div key={idx} className="bob-warn-line">
                    ⚠ {w}
                  </div>
                ))}
                {evalRes.preview_data_url && (
                  <div
                    className="pass-card"
                    style={{ marginTop: 6 }}
                    onClick={() =>
                      onOpenLightbox({
                        label: `${modelName} · Bob 实体预览`,
                        dataUrl: evalRes.preview_data_url!,
                      })
                    }
                  >
                    <img src={evalRes.preview_data_url} alt="Bob 模型预览" />
                    <span>实体光追预览（点击放大）</span>
                  </div>
                )}
              </>
            )}
          </div>
        )}
      </section>

      {/* Section 3: Placed Bob Models */}
      {placedModels.length > 0 && (
        <section className="panel-sec">
          <h3>已放入场景的 Bob 模型 ({placedModels.length})</h3>
          <div className="bob-placed-list">
            {placedModels.map((m) => (
              <div key={m.id} className="bob-placed-card">
                <div className="bob-placed-head">
                  <strong
                    className="bob-placed-name"
                    onClick={() => onFocusCadPoint(m.position_cad[0], m.position_cad[1])}
                    title="点击定位查看此模型"
                  >
                    {m.name}
                  </strong>
                  <button
                    className="icon-tiny"
                    onClick={() => handleRemove(m.id)}
                    title="从场景中移除"
                  >
                    ×
                  </button>
                </div>
                <div className="bob-coord-grid">
                  <label>
                    <span>X</span>
                    <input
                      type="number"
                      step={0.1}
                      className="text-input"
                      value={m.position_cad[0]}
                      onChange={(e) =>
                        updateModelField(m.id, {
                          position_cad: [
                            parseFloat(e.target.value) || 0,
                            m.position_cad[1],
                            m.position_cad[2],
                          ],
                        })
                      }
                    />
                  </label>
                  <label>
                    <span>Y</span>
                    <input
                      type="number"
                      step={0.1}
                      className="text-input"
                      value={m.position_cad[1]}
                      onChange={(e) =>
                        updateModelField(m.id, {
                          position_cad: [
                            m.position_cad[0],
                            parseFloat(e.target.value) || 0,
                            m.position_cad[2],
                          ],
                        })
                      }
                    />
                  </label>
                  <label>
                    <span>旋转°</span>
                    <input
                      type="number"
                      step={15}
                      className="text-input"
                      value={m.yaw_deg}
                      onChange={(e) =>
                        updateModelField(m.id, {
                          yaw_deg: parseFloat(e.target.value) || 0,
                        })
                      }
                    />
                  </label>
                  <label>
                    <span>缩放</span>
                    <input
                      type="number"
                      step={0.1}
                      min={0.1}
                      max={5}
                      className="text-input"
                      value={m.scale}
                      onChange={(e) =>
                        updateModelField(m.id, {
                          scale: Math.max(parseFloat(e.target.value) || 1, 0.1),
                        })
                      }
                    />
                  </label>
                </div>
              </div>
            ))}
          </div>
        </section>
      )}
    </div>
  );
};
