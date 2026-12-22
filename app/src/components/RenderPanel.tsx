import React, { useState } from "react";
import type { BobSceneRenderPayload, BobStatus, ExportedPass } from "../types";
import { IconDownload, IconSparkles } from "./Icons";

export interface RenderHistoryItem {
  id: string;
  label: string;
  payload: BobSceneRenderPayload;
}

interface RenderPanelProps {
  bobStatus: BobStatus | null;
  renderMode: "bob" | "ai";
  onChangeRenderMode: (mode: "bob" | "ai") => void;
  useGpu: boolean;
  onChangeUseGpu: (v: boolean) => void;
  renderingBob: boolean;
  bobStyle: string;
  onChangeBobStyle: (s: string) => void;
  bobQuality: string;
  onChangeBobQuality: (q: string) => void;
  bobRender: BobSceneRenderPayload | null;
  renderHistory: RenderHistoryItem[];
  onSelectHistoryRender: (item: RenderHistoryItem) => void;
  onRunBobRender: () => void;
  roomName: string;
  onChangeRoomName: (v: string) => void;
  stylePreset: string;
  stylePresets: string[];
  onChangeStylePreset: (v: string) => void;
  userPrompt: string;
  onChangeUserPrompt: (v: string) => void;
  exportingPasses: boolean;
  passes: ExportedPass[];
  savedDir: string | null;
  onExportPasses: () => void;
  onOpenLightbox: (img: { label: string; dataUrl: string }) => void;
}

export const BOB_QUALITIES = [
  { id: "fast", label: "快速预览", meta: "800×534 · 24spp", width: 800, height: 534, spp: 24 },
  { id: "std", label: "标准成品", meta: "1280×854 · 48spp", width: 1280, height: 854, spp: 48 },
  { id: "high", label: "高清精渲", meta: "1600×1066 · 96spp", width: 1600, height: 1066, spp: 96 },
];

export const BOB_STYLES = [
  { id: "interior_daylight", label: "自然采光", desc: "真实木地板、织物与玻璃折射" },
  { id: "clay_studio", label: "纯净白模", desc: "建筑模型质感，突出空间体块" },
  { id: "warm_evening", label: "暖调黄昏", desc: "室内氛围灯与落日余晖" },
];

export const RenderPanel: React.FC<RenderPanelProps> = ({
  bobStatus,
  renderMode,
  onChangeRenderMode,
  useGpu,
  onChangeUseGpu,
  renderingBob,
  bobStyle,
  onChangeBobStyle,
  bobQuality,
  onChangeBobQuality,
  bobRender,
  renderHistory,
  onSelectHistoryRender,
  onRunBobRender,
  roomName,
  onChangeRoomName,
  stylePreset,
  stylePresets,
  onChangeStylePreset,
  userPrompt,
  onChangeUserPrompt,
  exportingPasses,
  passes,
  savedDir,
  onExportPasses,
  onOpenLightbox,
}) => {
  const [showRenderStats, setShowRenderStats] = useState(false);

  return (
    <div className="panel-scroll">
      <section className="panel-sec">
        <div className="segmented-2">
          <button
            className={renderMode === "bob" ? "active" : ""}
            onClick={() => onChangeRenderMode("bob")}
          >
            本地光追
          </button>
          <button
            className={renderMode === "ai" ? "active" : ""}
            onClick={() => onChangeRenderMode("ai")}
          >
            AI 参照图 {passes.length > 0 ? `(${passes.length})` : ""}
          </button>
        </div>
      </section>

      {renderMode === "bob" ? (
        <>
          <section className="panel-sec">
            <div className="sec-head-row">
              <h3>画面氛围</h3>
              {bobStatus?.available && (
                <span className="engine-pill ok">
                  <i className="dot" />
                  {bobStatus.supports_gpu ? "Metal 光追" : "CPU 光追"}
                </span>
              )}
            </div>

            {bobStatus && !bobStatus.available && (
              <div className="bob-status-box err">
                <strong>未检测到 Bob 引擎</strong>
                <p className="bob-hint">{bobStatus.install_hint}</p>
              </div>
            )}

            <div className="style-option-list">
              {BOB_STYLES.map((s) => (
                <button
                  key={s.id}
                  className={bobStyle === s.id ? "style-option active" : "style-option"}
                  onClick={() => onChangeBobStyle(s.id)}
                >
                  <strong>{s.label}</strong>
                  <span>{s.desc}</span>
                </button>
              ))}
            </div>

            <h3 style={{ marginTop: 4 }}>画质档位</h3>
            <div className="quality-row">
              {BOB_QUALITIES.map((q) => (
                <button
                  key={q.id}
                  className={bobQuality === q.id ? "chip active" : "chip"}
                  onClick={() => onChangeBobQuality(q.id)}
                  title={q.meta}
                >
                  {q.label}
                </button>
              ))}
            </div>

            {bobStatus?.supports_gpu && (
              <label className="toggle-row">
                <span>GPU 硬件加速</span>
                <input
                  type="checkbox"
                  checked={useGpu}
                  onChange={(e) => onChangeUseGpu(e.target.checked)}
                />
              </label>
            )}

            <button
              className="btn btn-amber full-width"
              disabled={!bobStatus?.available || renderingBob}
              onClick={onRunBobRender}
            >
              <IconSparkles size={14} />
              <span>{renderingBob ? "光追渲染中..." : "按当前视角光追出图"}</span>
            </button>
          </section>

          <section className="panel-sec">
            <div className="sec-head-row">
              <h3>渲染成图</h3>
              {bobRender?.image_data_url && (
                <a
                  className="btn-link-download"
                  href={bobRender.image_data_url}
                  download={`planova-render-${Date.now()}.png`}
                >
                  <IconDownload size={12} />
                  <span>保存图片</span>
                </a>
              )}
            </div>

            {bobRender && bobRender.image_data_url ? (
              <div className="bob-render-result">
                <div
                  className="pass-card"
                  onClick={() =>
                    onOpenLightbox({
                      label: `本地光追成图 · ${bobRender.elapsed_ms}ms`,
                      dataUrl: bobRender.image_data_url,
                    })
                  }
                >
                  <img src={bobRender.image_data_url} alt="本地光追成图" />
                  <span>{bobRender.elapsed_ms} ms · 点击放大</span>
                </div>

                {renderHistory.length > 1 && (
                  <div className="render-history-strip">
                    {renderHistory.map((item) => (
                      <button
                        key={item.id}
                        className={
                          bobRender.image_data_url === item.payload.image_data_url
                            ? "history-thumb active"
                            : "history-thumb"
                        }
                        onClick={() => onSelectHistoryRender(item)}
                        title={item.label}
                      >
                        <img src={item.payload.image_data_url} alt={item.label} />
                      </button>
                    ))}
                  </div>
                )}

                {bobRender.saved_path && (
                  <div className="saved-note">已保存：{bobRender.saved_path}</div>
                )}
                {bobRender.render_stats && (
                  <button
                    className="link-subtle"
                    onClick={() => setShowRenderStats((v) => !v)}
                  >
                    {showRenderStats ? "隐藏渲染参数" : "查看渲染参数"}
                  </button>
                )}
                {showRenderStats && bobRender.render_stats && (
                  <div className="bob-stats-line">{bobRender.render_stats}</div>
                )}
              </div>
            ) : (
              <div className="empty-hint">
                选好机位与光照，点击上方按钮即可直接输出真实光影效果图。
              </div>
            )}
          </section>
        </>
      ) : (
        <>
          <section className="panel-sec">
            <h3>AI 通道配置</h3>
            <label className="field-label">空间名称</label>
            <input
              className="text-input"
              value={roomName}
              onChange={(e) => onChangeRoomName(e.target.value)}
              placeholder="如：客厅、主卧"
            />
            <label className="field-label">风格预设</label>
            <select
              className="text-input"
              value={stylePreset}
              onChange={(e) => onChangeStylePreset(e.target.value)}
            >
              {stylePresets.map((s) => (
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
              onChange={(e) => onChangeUserPrompt(e.target.value)}
              placeholder="补充材质、软装与灯光氛围..."
            />
            <button
              className="btn btn-primary full-width"
              disabled={exportingPasses}
              onClick={onExportPasses}
            >
              {exportingPasses ? "正在生成 4 通道..." : "导出 4 通道参照图 + Prompt"}
            </button>
          </section>

          <section className="panel-sec">
            <h3>通道预览</h3>
            {passes.length === 0 ? (
              <div className="empty-hint">
                导出白模光影、深度图、结构线稿与语义分割 4 张对齐参照图。
              </div>
            ) : (
              <div className="pass-grid">
                {passes.map((p) => (
                  <div
                    key={p.name}
                    className="pass-card"
                    onClick={() => onOpenLightbox({ label: p.label, dataUrl: p.dataUrl })}
                  >
                    <img src={p.dataUrl} alt={p.label} />
                    <span>{p.label}</span>
                  </div>
                ))}
              </div>
            )}
            {savedDir && <div className="saved-note">导出目录：{savedDir}</div>}
          </section>
        </>
      )}
    </div>
  );
};
