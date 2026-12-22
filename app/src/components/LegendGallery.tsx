import React, { useMemo, useState } from "react";
import type { CadLegend } from "../types";

interface LegendGalleryProps {
  legends: CadLegend[];
  onLocateLegend: (legend: CadLegend) => void;
  onClose: () => void;
}

const CAT_META: Record<string, { label: string; color: string }> = {
  all: { label: "全部图例", color: "#38bdf8" },
  door: { label: "门类", color: "#3b82f6" },
  window: { label: "窗与窗帘", color: "#06b6d4" },
  furniture: { label: "家具", color: "#f59e0b" },
  fixture: { label: "厨卫 / 设备", color: "#10b981" },
  other: { label: "其他", color: "#94a3b8" },
};

const LegendCardSvg: React.FC<{ legend: CadLegend }> = ({ legend }) => {
  const pathD = useMemo(() => {
    const arr = legend.preview_lines;
    const parts: string[] = [];
    for (let i = 0; i + 3 < arr.length; i += 4) {
      parts.push(
        `M${arr[i].toFixed(1)},${arr[i + 1].toFixed(1)}L${arr[i + 2].toFixed(1)},${arr[i + 3].toFixed(1)}`
      );
    }
    return parts.join(" ");
  }, [legend.preview_lines]);

  const [vw, vh] = legend.preview_viewbox;
  const strokeW = Math.max(vw, vh) * 0.015;
  const meta = CAT_META[legend.category] ?? CAT_META.other;

  return (
    <div className="legend-svg-stage">
      {pathD ? (
        <svg viewBox={`0 0 ${vw} ${vh}`} preserveAspectRatio="xMidYMid meet">
          <path
            d={pathD}
            fill="none"
            stroke="#0f172a"
            strokeWidth={strokeW}
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      ) : (
        <span className="legend-empty">无线段图元</span>
      )}
      <span className="legend-cat-pill" style={{ background: meta.color }}>
        {meta.label}
      </span>
      <span className="legend-count-pill">×{legend.count}</span>
    </div>
  );
};

export const LegendGallery: React.FC<LegendGalleryProps> = ({
  legends,
  onLocateLegend,
  onClose,
}) => {
  const [cat, setCat] = useState<string>("all");
  const [query, setQuery] = useState<string>("");

  const counts = useMemo(() => {
    const map: Record<string, number> = { all: legends.length };
    for (const l of legends) {
      map[l.category] = (map[l.category] ?? 0) + 1;
    }
    return map;
  }, [legends]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return legends.filter((l) => {
      if (cat !== "all" && l.category !== cat) return false;
      if (!q) return true;
      return (
        l.id.toLowerCase().includes(q) ||
        l.suggested_label.toLowerCase().includes(q) ||
        l.layer.toLowerCase().includes(q) ||
        l.block_name.toLowerCase().includes(q)
      );
    });
  }, [legends, cat, query]);

  return (
    <div className="legend-overlay">
      <div className="legend-header">
        <div>
          <h2>CAD 图例切片库（共 {legends.length} 种）</h2>
          <p>
            按原始 CAD 块定义矢量切割，点击任意图例可直接切回 3D 白模并定位查看。
          </p>
        </div>
        <div className="legend-header-actions">
          <input
            className="search-input"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索图例、图层或块名..."
          />
          <button className="btn btn-primary" onClick={onClose}>
            返回 3D 视口
          </button>
        </div>
      </div>

      <div className="legend-filters">
        {Object.entries(CAT_META).map(([key, meta]) => {
          const n = counts[key] ?? 0;
          if (key !== "all" && n === 0) return null;
          return (
            <button
              key={key}
              className={cat === key ? "filter-pill active" : "filter-pill"}
              onClick={() => setCat(key)}
            >
              <span className="swatch-dot" style={{ background: meta.color }} />
              {meta.label} ({n})
            </button>
          );
        })}
      </div>

      <div className="legend-grid">
        {filtered.map((l) => (
          <div
            key={l.id}
            className="legend-card"
            onClick={() => onLocateLegend(l)}
            title="点击在 3D 视口中定位此图例"
          >
            <LegendCardSvg legend={l} />
            <div className="legend-info">
              <div className="legend-title-row">
                <span className="legend-id">{l.id}</span>
                <strong className="legend-name">{l.suggested_label}</strong>
              </div>
              <div className="legend-meta">
                <span>
                  {l.size_m[0].toFixed(2)} × {l.size_m[1].toFixed(2)} m
                </span>
                <span>{l.layer}</span>
                <span className="legend-block">{l.block_name}</span>
              </div>
            </div>
          </div>
        ))}
      </div>
    </div>
  );
};
