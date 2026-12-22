export interface Point2 {
  x: number;
  y: number;
}

export interface Wall {
  id: string;
  start: Point2;
  end: Point2;
  thickness_m: number;
  height_m: number;
  base_z_m?: number;
  footprint?: Point2[] | null;
  holes?: Point2[][];
  role?: string;
  is_structural: boolean;
  layer: string;
  material_key: string;
}

export interface Opening {
  id: string;
  kind: string;
  center: Point2;
  width_m: number;
  depth_m: number;
  sill_height_m: number;
  height_m: number;
  yaw_deg: number;
  source_block?: string;
  layer: string;
}

export interface FurnitureProxy {
  id: string;
  label: string;
  kind: string;
  center: Point2;
  size_m: [number, number, number];
  yaw_deg: number;
  room_id?: string;
  source_block?: string;
  material_hint: string;
}

export interface SunState {
  azimuth_deg: number;
  altitude_deg: number;
  color_temp_k: number;
}

export interface CameraPreset {
  id: string;
  name: string;
  position: [number, number, number];
  target: [number, number, number];
  focal_length_mm: number;
  sensor_width_mm: number;
  shift_x: number;
  shift_y: number;
  two_point_perspective: boolean;
  aspect_ratio: number;
}

export interface ProjectMeta {
  name: string;
  default_ceiling_height_m: number;
  north_angle_deg: number;
  origin_offset_m: [number, number];
}

export interface InteriorDocument {
  meta: ProjectMeta;
  rooms: unknown[];
  walls: Wall[];
  openings: Opening[];
  furniture: FurnitureProxy[];
  cameras: CameraPreset[];
  sun: SunState;
}

export interface LayerSummary {
  name: string;
  suggested_role: string;
  entity_count: number;
  segment_count: number;
  insert_count: number;
  text_count: number;
  bbox_m?: [number, number, number, number];
}

export interface ImportReport {
  source_file: string;
  acad_version?: string;
  detected_encoding: string;
  unit_scale_to_meters: number;
  apartment_bbox_m: [number, number, number, number];
  layers: LayerSummary[];
  wall_count: number;
  opening_count: number;
  furniture_count: number;
  warnings: string[];
}

export interface MeshChunk {
  element_id: string;
  category: "wall" | "floor" | "ceiling" | "opening" | "furniture" | string;
  material_key: string;
  semantic_id: number;
  positions: number[];
  normals: number[];
  uvs: number[];
  indices: number[];
}

export interface CadUnderlay {
  wall_lines: number[];
  opening_lines: number[];
  furniture_lines: number[];
  other_lines: number[];
  snap_points: number[];
}

export interface CadLegend {
  id: string;
  block_name: string;
  layer: string;
  category: "door" | "window" | "furniture" | "fixture" | "other" | string;
  suggested_label: string;
  count: number;
  size_m: [number, number];
  instance_centers: [number, number][];
  preview_lines: number[];
  preview_viewbox: [number, number];
}

export interface ScenePayload {
  report: ImportReport | null;
  document: InteriorDocument;
  meshes: MeshChunk[];
  cad_underlay: CadUnderlay;
  legends: CadLegend[];
}

export interface ExportedPass {
  name: "clay" | "depth" | "lineart" | "segment";
  filename: string;
  label: string;
  dataUrl: string;
  bytes: Uint8Array;
}

export interface CameraLiveState {
  /** Position in CAD coordinates (Z-up, meters) */
  posCad: [number, number, number];
  /** Target in CAD coordinates (Z-up, meters) */
  targetCad: [number, number, number];
  yawRad: number;
  focalLengthMm: number;
}

export interface BobStatus {
  available: boolean;
  bundled: boolean;
  binary_path: string | null;
  version: string | null;
  devices: string[];
  supports_gpu: boolean;
  install_hint: string;
}

export interface BobPresetTemplate {
  id: string;
  name: string;
  category: string;
  description: string;
  default_material: string;
  script: string;
}

export interface BobPartDiagnostic {
  faces: number;
  watertight: boolean;
  volume: number;
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  material?: string | null;
  boundary_edges: number;
  non_manifold_edges: number;
  components?: number | null;
  genus?: number | null;
}

export interface BobEvalPayload {
  ok: boolean;
  elapsed_ms: number;
  error: string | null;
  parts: Record<string, BobPartDiagnostic>;
  warnings: string[];
  log: string[];
  render_stats: string | null;
  glb_base64: string | null;
  preview_data_url: string | null;
}

export interface BobPlacedModel {
  id: string;
  name: string;
  script: string;
  position_cad: [number, number, number];
  yaw_deg: number;
  scale: number;
  material_preset: string;
  preview_data_url?: string | null;
}

export interface BobSceneRenderPayload {
  image_data_url: string;
  elapsed_ms: number;
  render_stats: string | null;
  pipe_script: string;
  warnings: string[];
  saved_path: string | null;
}
