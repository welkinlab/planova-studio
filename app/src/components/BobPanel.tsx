import React, { useState } from "react";
import { invokeBackend } from "../api/backend";
import type { BobEvalPayload, BobPlacedModel, BobPresetTemplate, BobStatus } from "../types";
import { IconChevronDown, IconChevronRight, IconCode, IconCube, IconX } from "./Icons";

interface BobPanelProps {
  status: BobStatus | null;
  presets: BobPresetTemplate[];
  placedModels: BobPlacedModel[];
  useGpu: boolean;
  onPlaceGlbModel: (model: BobPlacedModel, glbBytes: ArrayBuffer | null) => Promise<void>;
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
  status,
  presets,
  placedModels,
  useGpu,
  onPlaceGlbModel,
  onUpdatePlacedTransform,
  onRemovePlacedModel,
  onFocusCadPoint,
  onOpenLightbox,
  onStatusMsg,
}) => {
  const [selectedPresetId, setSelectedPresetId] = useState<string>(presets[0]?.id ?? "");
  const [modelName, setModelName] = useState<string>(presets[0]?.name ?? "胡桃木圆角茶几");
  const [materialPreset, setMaterialPreset] = useState<string>(
    presets[0]?.default_material ?? "walnut"
  );
  const [script, setScript] = useState<string>(presets[0]?.script ?? "");
  const [showCodeEditor, setShowCodeEditor] = useState<boolean>(false);

  const [posX, setPosX] = useState<number>(0);
  const [posY, setPosY] = useState<number>(0);
  const [posZ, setPosZ] = useState<number>(0);
  const [yawDeg, setYawDeg] = useState<number>(0);
  const [buildingId, setBuildingId] = useState<string | null>(null);
  const [evalRes, setEvalRes] = useState<BobEvalPayload | null>(null);

  const activeScript = script || presets[0]?.script || "";
  const activeName = modelName || presets[0]?.name || "Bob 摆件";

  const handleSelectPreset = (preset: BobPresetTemplate) => {
    setSelectedPresetId(preset.id);
    setModelName(preset.name);
    setMaterialPreset(preset.default_material);
    setScript(preset.script);
    setEvalRes(null);
  };

  const buildAndDrop = async (
    targetScript: string,
    targetName: string,
    targetMat: string,
    busyKey: string
  ) => {
    if (!targetScript.trim()) return;
    setBuildingId(busyKey);
    onStatusMsg(`正在生成「${targetName}」3D 模型...`);
    try {
      const res = await invokeBackend<BobEvalPayload>("bob_eval_model", {
        args: {
          script: targetScript,
          export_glb: true,
          render_preview: true,
          width: 480,
          height: 320,
          spp: 16,
          use_gpu: useGpu,
        },
      });
      setEvalRes(res);
      if (!res.ok) {
        onStatusMsg(`生成失败: ${res.error ?? "脚本错误"}`);
        return;
      }
      const id = `bob-${Date.now().toString(36)}`;
      const placed: BobPlacedModel = {
        id,
        name: targetName.trim() || "自定义摆件",
        script: targetScript,
        position_cad: [posX, posY, posZ],
        yaw_deg: yawDeg,
        scale: 1.0,
        material_preset: targetMat,
        preview_data_url: res.preview_data_url,
      };
      const buf = res.glb_base64 ? base64ToArrayBuffer(res.glb_base64) : null;
      await onPlaceGlbModel(placed, buf);
      onStatusMsg(`已放入「${placed.name}」（${res.elapsed_ms}ms）`);
    } catch (e) {
      onStatusMsg(`生成失败: ${String(e)}`);
    } finally {
      setBuildingId(null);
    }
  };

  const partEntries = evalRes ? Object.entries(evalRes.parts) : [];

  return (
    <div className="panel-scroll">
      {/* Compact Engine Indicator */}
      <section className="panel-sec">
        <div className="sec-head-row">
          <h3>家具摆件库</h3>
          {status?.available && (
            <span className="engine-pill ok">
              <i className="dot" />
              {status.bundled ? "内置 Bob" : "Bob"}
            </span>
          )}
        </div>

        {status && !status.available && (
          <div className="bob-status-box err">
            <strong>未检测到 Bob 引擎</strong>
            <p className="bob-hint">{status.install_hint}</p>
          </div>
        )}

        {/* Visual Preset Cards — 1 click to select, quick button to drop directly */}
        <div className="preset-card-grid">
          {presets.map((p) => {
            const isSelected = (selectedPresetId || presets[0]?.id) === p.id;
            const isBusy = buildingId === p.id;
            return (
              <div
                key={p.id}
                className={isSelected ? "preset-card active" : "preset-card"}
                onClick={() => handleSelectPreset(p)}
              >
                <div className="preset-card-top">
                  <span className="preset-cat">{p.category}</span>
                  <IconCube size={14} className="preset-icon" />
                </div>
                <strong className="preset-name">{p.name}</strong>
                <p className="preset-desc">{p.description}</p>
                <button
                  className="btn-card-action"
                  disabled={!status?.available || buildingId !== null}
                  onClick={(e) => {
                    e.stopPropagation();
                    handleSelectPreset(p);
                    buildAndDrop(p.script, p.name, p.default_material, p.id);
                  }}
                >
                  {isBusy ? "生成中..." : "+ 放入房间"}
                </button>
              </div>
            );
          })}
        </div>
      </section>

      {/* Placement Position */}
      <section className="panel-sec">
        <h3>放置坐标</h3>
        <div className="bob-coord-grid">
          <label>
            <span>X (米)</span>
            <input
              type="number"
              step={0.2}
              className="text-input"
              value={posX}
              onChange={(e) => setPosX(parseFloat(e.target.value) || 0)}
            />
          </label>
          <label>
            <span>Y (米)</span>
            <input
              type="number"
              step={0.2}
              className="text-input"
              value={posY}
              onChange={(e) => setPosY(parseFloat(e.target.value) || 0)}
            />
          </label>
          <label>
            <span>离地 Z</span>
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
      </section>

      {/* Placed Models */}
      {placedModels.length > 0 && (
        <section className="panel-sec">
          <h3>已放入房间 ({placedModels.length})</h3>
          <div className="bob-placed-list">
            {placedModels.map((m) => (
              <div key={m.id} className="bob-placed-card">
                <div className="bob-placed-head">
                  <strong
                    className="bob-placed-name"
                    onClick={() => onFocusCadPoint(m.position_cad[0], m.position_cad[1])}
                    title="点击定位查看"
                  >
                    {m.name}
                  </strong>
                  <button
                    className="icon-tiny"
                    onClick={() => onRemovePlacedModel(m.id)}
                    title="移除"
                  >
                    <IconX size={13} />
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
                        onUpdatePlacedTransform(
                          m.id,
                          [
                            parseFloat(e.target.value) || 0,
                            m.position_cad[1],
                            m.position_cad[2],
                          ],
                          m.yaw_deg,
                          m.scale
                        )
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
                        onUpdatePlacedTransform(
                          m.id,
                          [
                            m.position_cad[0],
                            parseFloat(e.target.value) || 0,
                            m.position_cad[2],
                          ],
                          m.yaw_deg,
                          m.scale
                        )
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
                        onUpdatePlacedTransform(
                          m.id,
                          m.position_cad,
                          parseFloat(e.target.value) || 0,
                          m.scale
                        )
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
                        onUpdatePlacedTransform(
                          m.id,
                          m.position_cad,
                          m.yaw_deg,
                          Math.max(parseFloat(e.target.value) || 1, 0.1)
                        )
                      }
                    />
                  </label>
                </div>
              </div>
            ))}
          </div>
        </section>
      )}

      {/* Progressive Disclosure: Pro .pipe Parametric Script Editor */}
      <section className="panel-sec">
        <button
          className="collapse-toggle"
          onClick={() => setShowCodeEditor((v) => !v)}
          aria-expanded={showCodeEditor}
        >
          <span className="collapse-title">
            <IconCode size={13} />
            自定义 .pipe 参数脚本
          </span>
          {showCodeEditor ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
        </button>

        {showCodeEditor && (
          <div className="collapse-body">
            <label className="field-label">摆件名称</label>
            <input
              className="text-input"
              value={activeName}
              onChange={(e) => setModelName(e.target.value)}
            />

            <label className="field-label">Bob-Pipe 脚本（Z 向上 · 米）</label>
            <textarea
              className="text-input pipe-editor"
              rows={7}
              spellCheck={false}
              value={activeScript}
              onChange={(e) => setScript(e.target.value)}
            />

            <button
              className="btn btn-primary full-width"
              disabled={!status?.available || buildingId !== null}
              onClick={() => buildAndDrop(activeScript, activeName, materialPreset, "custom")}
            >
              {buildingId === "custom" ? "构建中..." : "运行脚本并放入房间"}
            </button>
          </div>
        )}

        {evalRes && (
          <div className={evalRes.ok ? "bob-diag-box ok" : "bob-diag-box err"}>
            {evalRes.error ? (
              <div className="bob-err-text">{evalRes.error}</div>
            ) : (
              <>
                <div className="bob-diag-summary">
                  <span>{partEntries.length} 个实体</span>
                  <span>{evalRes.elapsed_ms} ms</span>
                </div>
                {partEntries.map(([name, info]) => (
                  <div key={name} className="bob-part-line">
                    <strong>{name}</strong>
                    <span>
                      {info.faces} 面 · {info.watertight ? "闭合" : "非封闭"} ·{" "}
                      {(info.bbox_max[0] - info.bbox_min[0]).toFixed(2)}×
                      {(info.bbox_max[1] - info.bbox_min[1]).toFixed(2)}×
                      {(info.bbox_max[2] - info.bbox_min[2]).toFixed(2)}m
                    </span>
                  </div>
                ))}
                {evalRes.warnings.map((w, idx) => (
                  <div key={idx} className="bob-warn-line">
                    {w}
                  </div>
                ))}
                {evalRes.preview_data_url && (
                  <div
                    className="pass-card"
                    style={{ marginTop: 6 }}
                    onClick={() =>
                      onOpenLightbox({
                        label: `${activeName} · 实体预览`,
                        dataUrl: evalRes.preview_data_url!,
                      })
                    }
                  >
                    <img src={evalRes.preview_data_url} alt="实体预览" />
                    <span>点击查看大图</span>
                  </div>
                )}
              </>
            )}
          </div>
        )}
      </section>
    </div>
  );
};
