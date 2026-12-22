import React from "react";

interface IconProps {
  size?: number;
  className?: string;
}

const Base: React.FC<IconProps & { children: React.ReactNode }> = ({
  size = 15,
  className,
  children,
}) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth={1.85}
    strokeLinecap="round"
    strokeLinejoin="round"
    className={className}
    aria-hidden="true"
  >
    {children}
  </svg>
);

export const IconFolderOpen: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v1H3V7z" />
    <path d="M3 10h18l-1.5 8a2 2 0 0 1-2 1.6H6.5a2 2 0 0 1-2-1.6L3 10z" />
  </Base>
);

export const IconHome: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M3 11l9-8 9 8" />
    <path d="M5 10v10h14V10" />
    <path d="M9 20v-6h6v6" />
  </Base>
);

export const IconCube: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3z" />
    <path d="M12 12l8-4.5M12 12v9M12 12L4 7.5" />
  </Base>
);

export const IconPlan: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <rect x="3" y="3" width="18" height="18" rx="2" />
    <path d="M3 12h9M12 3v18M12 15h4" />
  </Base>
);

export const IconSofa: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M4 11V8a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v3" />
    <path d="M2 11a2 2 0 0 1 2 2v4h16v-4a2 2 0 0 1 2-2" />
    <path d="M5 17v2M19 17v2" />
  </Base>
);

export const IconSparkles: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9L12 3z" />
    <path d="M19 16l.8 2.2L22 19l-2.2.8L19 22l-.8-2.2L16 19l2.2-.8L19 16z" />
  </Base>
);

export const IconCamera: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M4 8h3l2-2h6l2 2h3a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2z" />
    <circle cx="12" cy="14" r="3.5" />
  </Base>
);

export const IconSun: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <circle cx="12" cy="12" r="4" />
    <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41" />
  </Base>
);

export const IconUndo: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M9 14L4 9l5-5" />
    <path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11" />
  </Base>
);

export const IconRedo: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M15 14l5-5-5-5" />
    <path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13" />
  </Base>
);

export const IconPanelLeft: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <rect x="3" y="3" width="18" height="18" rx="2" />
    <path d="M9 3v18" />
  </Base>
);

export const IconPanelRight: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <rect x="3" y="3" width="18" height="18" rx="2" />
    <path d="M15 3v18" />
  </Base>
);

export const IconSearch: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <circle cx="11" cy="11" r="7" />
    <path d="M20 20l-3.5-3.5" />
  </Base>
);

export const IconHelp: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <circle cx="12" cy="12" r="9" />
    <path d="M9.5 9a2.5 2.5 0 0 1 5 0c0 1.8-2.5 2.2-2.5 3.8" />
    <circle cx="12" cy="17" r="0.6" fill="currentColor" />
  </Base>
);

export const IconPointer: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M5 3l14 8-6.5 1.8L10 19 5 3z" />
  </Base>
);

export const IconWall: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <rect x="3" y="5" width="18" height="14" rx="1.5" />
    <path d="M3 10h18M3 14.5h18M9 5v5M15 10v4.5M9 14.5V19" />
  </Base>
);

export const IconWindow: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <rect x="4" y="4" width="16" height="16" rx="1.5" />
    <path d="M12 4v16M4 12h16" />
  </Base>
);

export const IconDoor: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M5 20V5a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v15" />
    <path d="M3 20h18" />
    <circle cx="13.5" cy="12.5" r="0.9" fill="currentColor" />
  </Base>
);

export const IconTrash: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M4 7h16M10 11v6M14 11v6M6 7l1 13a1.5 1.5 0 0 0 1.5 1.5h7A1.5 1.5 0 0 0 17 20l1-13M9 7V4h6v3" />
  </Base>
);

export const IconLayers: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M12 3l9 4.5-9 4.5-9-4.5L12 3z" />
    <path d="M3 12l9 4.5 9-4.5" />
    <path d="M3 16.5L12 21l9-4.5" />
  </Base>
);

export const IconCompass: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <circle cx="12" cy="12" r="9" />
    <polygon points="15.5,8.5 13.5,13.5 8.5,15.5 10.5,10.5" fill="currentColor" stroke="none" />
  </Base>
);

export const IconCode: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M8 9l-4 3 4 3M16 9l4 3-4 3M13 6l-2 12" />
  </Base>
);

export const IconChevronDown: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M6 9l6 6 6-6" />
  </Base>
);

export const IconChevronRight: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M9 6l6 6-6 6" />
  </Base>
);

export const IconX: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M18 6L6 18M6 6l12 12" />
  </Base>
);

export const IconGrid: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <rect x="3" y="3" width="7" height="7" rx="1.5" />
    <rect x="14" y="3" width="7" height="7" rx="1.5" />
    <rect x="3" y="14" width="7" height="7" rx="1.5" />
    <rect x="14" y="14" width="7" height="7" rx="1.5" />
  </Base>
);

export const IconFrame: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M4 8V5a1 1 0 0 1 1-1h3M20 8V5a1 1 0 0 0-1-1h-3M4 16v3a1 1 0 0 0 1 1h3M20 16v3a1 1 0 0 1-1 1h-3" />
  </Base>
);

export const IconWalk: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <circle cx="13" cy="5" r="2" />
    <path d="M10 21l2-6 3 2v4M8 14l2-4 4 1 3 3" />
  </Base>
);

export const IconRuler: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M4 16L16 4l4 4L8 20l-4-4z" />
    <path d="M12.5 7.5l2 2M9.5 10.5l2 2M6.5 13.5l2 2" />
  </Base>
);

export const IconRotateCw: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M21 12a9 9 0 1 1-2.64-6.36" />
    <path d="M21 3v6h-6" />
  </Base>
);

export const IconCopy: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <rect x="9" y="9" width="11" height="11" rx="2" />
    <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
  </Base>
);

export const IconDownload: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M12 3v12M7 10l5 5 5-5" />
    <path d="M4 19h16" />
  </Base>
);

export const IconMaximize: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <path d="M8 3H5a2 2 0 0 0-2 2v3M21 8V5a2 2 0 0 0-2-2h-3M3 16v3a2 2 0 0 0 2 2h3M16 21h3a2 2 0 0 0 2-2v-3" />
  </Base>
);

export const IconTarget: React.FC<IconProps> = (p) => (
  <Base {...p}>
    <circle cx="12" cy="12" r="8" />
    <circle cx="12" cy="12" r="2.5" />
    <path d="M12 2v3M12 19v3M2 12h3M19 12h3" />
  </Base>
);

/** Clean minimalist architectural line-art thumbnails for built-in Bob furniture presets */
export const FurnitureThumb: React.FC<{ presetId: string }> = ({ presetId }) => {
  switch (presetId) {
    case "walnut_coffee_table":
      return (
        <svg viewBox="0 0 64 40" className="furn-thumb" aria-hidden="true">
          <rect x="8" y="13" width="48" height="6" rx="2.5" fill="rgba(229,147,23,0.2)" stroke="#e5a95c" strokeWidth="1.6" />
          <line x1="16" y1="25" x2="48" y2="25" stroke="#9aa3b2" strokeWidth="1.4" />
          <line x1="14" y1="19" x2="14" y2="33" stroke="#e5a95c" strokeWidth="1.8" strokeLinecap="round" />
          <line x1="50" y1="19" x2="50" y2="33" stroke="#e5a95c" strokeWidth="1.8" strokeLinecap="round" />
        </svg>
      );
    case "wabi_side_table":
      return (
        <svg viewBox="0 0 64 40" className="furn-thumb" aria-hidden="true">
          <ellipse cx="32" cy="11" rx="14" ry="4" fill="rgba(242,241,237,0.14)" stroke="#dcd8ce" strokeWidth="1.6" />
          <path d="M22 14 L27 23 L21 33 H43 L37 23 L42 14" fill="rgba(242,241,237,0.08)" stroke="#dcd8ce" strokeWidth="1.5" strokeLinejoin="round" />
        </svg>
      );
    case "brass_floor_lamp":
      return (
        <svg viewBox="0 0 64 40" className="furn-thumb" aria-hidden="true">
          <path d="M25 6 H39 L43 15 H21 Z" fill="rgba(251,191,36,0.22)" stroke="#fbbf24" strokeWidth="1.5" strokeLinejoin="round" />
          <line x1="32" y1="15" x2="32" y2="33" stroke="#d9a441" strokeWidth="1.8" />
          <ellipse cx="32" cy="34" rx="9" ry="2.2" fill="rgba(220,216,206,0.2)" stroke="#dcd8ce" strokeWidth="1.4" />
        </svg>
      );
    case "oak_dining_table":
      return (
        <svg viewBox="0 0 64 40" className="furn-thumb" aria-hidden="true">
          <rect x="6" y="10" width="52" height="5" rx="2" fill="rgba(214,167,114,0.22)" stroke="#d6a772" strokeWidth="1.6" />
          <line x1="12" y1="15" x2="12" y2="33" stroke="#d6a772" strokeWidth="2" strokeLinecap="round" />
          <line x1="52" y1="15" x2="52" y2="33" stroke="#d6a772" strokeWidth="2" strokeLinecap="round" />
          <line x1="12" y1="18" x2="52" y2="18" stroke="#9aa3b2" strokeWidth="1.2" />
        </svg>
      );
    case "lounge_chair":
      return (
        <svg viewBox="0 0 64 40" className="furn-thumb" aria-hidden="true">
          <rect x="19" y="8" width="26" height="12" rx="3" fill="rgba(167,201,180,0.18)" stroke="#a8cbb7" strokeWidth="1.5" />
          <rect x="17" y="19" width="30" height="7" rx="2.5" fill="rgba(167,201,180,0.24)" stroke="#a8cbb7" strokeWidth="1.5" />
          <line x1="21" y1="26" x2="19" y2="34" stroke="#d6a772" strokeWidth="1.8" strokeLinecap="round" />
          <line x1="43" y1="26" x2="45" y2="34" stroke="#d6a772" strokeWidth="1.8" strokeLinecap="round" />
        </svg>
      );
    case "minimal_desk":
      return (
        <svg viewBox="0 0 64 40" className="furn-thumb" aria-hidden="true">
          <rect x="8" y="11" width="48" height="4.5" rx="1.5" fill="rgba(180,198,220,0.2)" stroke="#8cb6e8" strokeWidth="1.6" />
          <rect x="37" y="15.5" width="14" height="7" rx="1.2" fill="rgba(180,198,220,0.14)" stroke="#8cb6e8" strokeWidth="1.4" />
          <line x1="12" y1="15.5" x2="12" y2="33" stroke="#8cb6e8" strokeWidth="1.8" strokeLinecap="round" />
          <line x1="52" y1="15.5" x2="52" y2="33" stroke="#8cb6e8" strokeWidth="1.8" strokeLinecap="round" />
        </svg>
      );
    default:
      return (
        <svg viewBox="0 0 64 40" className="furn-thumb" aria-hidden="true">
          <rect x="18" y="10" width="28" height="20" rx="3" fill="rgba(77,163,255,0.15)" stroke="#6ab0ff" strokeWidth="1.6" />
        </svg>
      );
  }
};
