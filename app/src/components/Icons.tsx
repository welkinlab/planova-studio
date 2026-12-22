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
