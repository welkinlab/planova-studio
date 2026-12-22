import React, { useState } from "react";
import type { CameraLiveState, InteriorDocument } from "../types";

interface MinimapProps {
  doc: InteriorDocument;
  camera: CameraLiveState | null;
  onTeleport: (cadX: number, cadY: number) => void;
}

export const Minimap: React.FC<MinimapProps> = ({ doc, camera, onTeleport }) => {
  const [collapsed, setCollapsed] = useState(false);

  const pad = 1.0;
  let minX = -7;
  let maxX = 7;
  let minY = -5;
  let maxY = 5;

  if (doc.walls.length > 0) {
    minX = Infinity;
    maxX = -Infinity;
    minY = Infinity;
    maxY = -Infinity;
    for (const w of doc.walls) {
      const pts = w.footprint && w.footprint.length >= 3 ? w.footprint : [w.start, w.end];
      for (const p of pts) {
        minX = Math.min(minX, p.x);
        maxX = Math.max(maxX, p.x);
        minY = Math.min(minY, p.y);
        maxY = Math.max(maxY, p.y);
      }
    }
    minX -= pad;
    maxX += pad;
    minY -= pad;
    maxY += pad;
  }

  const width = Math.max(maxX - minX, 1);
  const height = Math.max(maxY - minY, 1);
  const toSvgX = (x: number) => x - minX;
  const toSvgY = (y: number) => maxY - y;

  const handleClick = (e: React.MouseEvent<SVGSVGElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const u = (e.clientX - rect.left) / rect.width;
    const v = (e.clientY - rect.top) / rect.height;
    const cadX = minX + u * width;
    const cadY = maxY - v * height;
    onTeleport(cadX, cadY);
  };

  // Compute live camera horizontal FOV cone in CAD coordinates
  let conePoints = "";
  if (camera) {
    const [cx, cy] = camera.posCad;
    const [tx, ty] = camera.targetCad;
    const dirAng = Math.atan2(ty - cy, tx - cx);
    const halfFov = Math.atan(18 / Math.max(camera.focalLengthMm, 12)); // 36mm full-frame half-width
    const coneLen = 3.2;
    const lx = cx + Math.cos(dirAng - halfFov) * coneLen;
    const ly = cy + Math.sin(dirAng - halfFov) * coneLen;
    const rx = cx + Math.cos(dirAng + halfFov) * coneLen;
    const ry = cy + Math.sin(dirAng + halfFov) * coneLen;
    conePoints = `${toSvgX(cx)},${toSvgY(cy)} ${toSvgX(lx)},${toSvgY(ly)} ${toSvgX(rx)},${toSvgY(ry)}`;
  }

  if (collapsed) {
    return (
      <button className="minimap-pill" onClick={() => setCollapsed(false)}>
        户型导航
      </button>
    );
  }

  return (
    <div className="minimap-card">
      <div className="minimap-header">
        <span className="minimap-title">户型导航 · 点击瞬移</span>
        <button
          className="icon-tiny"
          onClick={() => setCollapsed(true)}
          title="收起小地图"
        >
          ×
        </button>
      </div>
      <svg viewBox={`0 0 ${width} ${height}`} className="minimap-svg" onClick={handleClick}>
        {doc.furniture.map((f) => (
          <rect
            key={f.id}
            x={toSvgX(f.center.x - f.size_m[0] * 0.5)}
            y={toSvgY(f.center.y + f.size_m[1] * 0.5)}
            width={f.size_m[0]}
            height={f.size_m[1]}
            fill="rgba(245, 158, 11, 0.18)"
            stroke="rgba(245, 158, 11, 0.55)"
            strokeWidth={0.04}
          />
        ))}
        {doc.walls.map((w) => {
          // 跳过门过梁与飘窗顶板，使小地图保持清晰平面剖切（门洞贯通可见）
          if (w.role === "lintel" || w.role === "bay_window_soffit") return null;
          if (w.role === "beam") {
            return (
              <line
                key={w.id}
                x1={toSvgX(w.start.x)}
                y1={toSvgY(w.start.y)}
                x2={toSvgX(w.end.x)}
                y2={toSvgY(w.end.y)}
                stroke="#f59e0b"
                strokeWidth={Math.max(w.thickness_m, 0.16)}
                strokeDasharray="0.22 0.14"
                strokeOpacity={0.75}
              />
            );
          }
          const fillColor =
            w.role === "structural_column"
              ? "#f8fafc"
              : w.role === "flue"
              ? "#a855f7"
              : w.role === "bay_window_sill"
              ? "rgba(56, 189, 248, 0.35)"
              : w.role === "ac_ledge"
              ? "rgba(100, 116, 139, 0.28)"
              : w.role === "window_sill"
              ? "#64748b"
              : "#cbd5e1";
          return w.footprint && w.footprint.length >= 3 ? (
            <polygon
              key={w.id}
              points={w.footprint.map((p) => `${toSvgX(p.x)},${toSvgY(p.y)}`).join(" ")}
              fill={fillColor}
              stroke="#94a3b8"
              strokeWidth={0.025}
            />
          ) : (
            <line
              key={w.id}
              x1={toSvgX(w.start.x)}
              y1={toSvgY(w.start.y)}
              x2={toSvgX(w.end.x)}
              y2={toSvgY(w.end.y)}
              stroke={fillColor}
              strokeWidth={Math.max(w.thickness_m, 0.14)}
              strokeLinecap="square"
            />
          );
        })}
        {camera && (
          <g>
            {conePoints && (
              <polygon
                points={conePoints}
                fill="rgba(56, 189, 248, 0.24)"
                stroke="rgba(56, 189, 248, 0.7)"
                strokeWidth={0.06}
              />
            )}
            <circle
              cx={toSvgX(camera.posCad[0])}
              cy={toSvgY(camera.posCad[1])}
              r={0.28}
              fill="#38bdf8"
              stroke="#0f172a"
              strokeWidth={0.08}
            />
          </g>
        )}
      </svg>
    </div>
  );
};
