import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { EffectComposer } from "three/examples/jsm/postprocessing/EffectComposer.js";
import { RenderPass } from "three/examples/jsm/postprocessing/RenderPass.js";
import { GTAOPass } from "three/examples/jsm/postprocessing/GTAOPass.js";
import { OutputPass } from "three/examples/jsm/postprocessing/OutputPass.js";
import type {
  CadUnderlay,
  CameraLiveState,
  CameraPreset,
  ExportedPass,
  MeshChunk,
  Wall,
} from "../types";

export type CameraMode = "orbit" | "walk";
export type ActiveTool =
  | "navigate"
  | "draw_wall"
  | "draw_door"
  | "draw_window"
  | "draw_sliding"
  | "measure"
  | "delete";

export interface MeasureReadout {
  distanceM: number;
  dxM: number;
  dyM: number;
  screenPos: [number, number];
  locked: boolean;
}

export interface ViewportOptions {
  focalLengthMm: number;
  twoPointPerspective: boolean;
  shiftY: number;
  eyeHeightM: number;
  sunAzimuthDeg: number;
  sunAltitudeDeg: number;
  enableAo: boolean;
  showEdges: boolean;
  showCeiling: boolean;
  autoHideBackWalls: boolean;
  showFurniture: boolean;
  showCadUnderlay: boolean;
  cadUnderlayOpacity: number;
  xrayWalls: boolean;
  showStructureColor: boolean;
  cameraMode: CameraMode;
  activeTool: ActiveTool;
  drawWallThicknessM: number;
  drawOpeningSillM: number;
  drawOpeningHeightM: number;
  ceilingHeightM: number;
}

export interface ViewportCallbacks {
  onCameraUpdate?: (state: CameraLiveState) => void;
  onDrawWall?: (start: [number, number], end: [number, number]) => void;
  onDrawOpening?: (
    kind: "door" | "window" | "sliding_door",
    start: [number, number],
    end: [number, number]
  ) => void;
  onDeleteElement?: (elementId: string) => void;
  onToolHint?: (hint: string | null) => void;
  onSelectBobModel?: (id: string | null) => void;
  onDragBobModel?: (id: string, posCad: [number, number, number]) => void;
  onMeasureUpdate?: (readout: MeasureReadout | null) => void;
}

const SEMANTIC_COLORS: Record<number, number> = {
  1: 0xd9d9d9,
  2: 0x8b5a2b,
  3: 0xf4f4f4,
  4: 0x3b82f6,
  5: 0x38bdf8,
  10: 0xf59e0b,
  11: 0xa855f7,
  12: 0xec4899,
  13: 0x10b981,
  14: 0x06b6d4,
  15: 0xd97706,
};

// 家具柔和淡彩配色表（低饱和度莫兰迪淡色，一眼与白色墙体区分、不刺眼且不与结构核查色冲突）
const FURNITURE_PASTEL_COLORS: Record<string, number> = {
  furn_bed: 0xc2d5e8,        // 床：淡雾蓝
  furn_nightstand: 0xdecbb4, // 床头柜：淡暖橡木
  furn_sofa: 0xc5d8c8,       // 沙发：淡鼠尾草绿
  furn_table: 0xe2cfb5,      // 茶几/桌：淡浅驼木
  furn_cabinet: 0xd9c2a8,    // 柜体/电视柜：淡胡桃木
  furn_appliance: 0xc4d0dc,  // 冰箱/家电：淡冷银蓝
  furn_bath: 0xbfe0df,       // 洁具/洗手台：淡冰薄荷青
  furn_curtain: 0xd9d2e6,    // 窗帘：淡丁香灰紫
  furn_rug: 0xe6ddd0,        // 地毯：淡亚麻砂
  furn_other: 0xe3cdc2,      // 休闲椅/其他：淡暖杏粉
};

const STRUCTURE_COLORS: Record<string, number> = {
  structural_column: 0xd9534f, // 构造柱 / 剪力墙（不可拆）
  flue: 0x9333ea,              // 烟道 / 包立管
  bay_window_sill: 0x0ea5e9,   // 飘窗底座
  bay_window_soffit: 0x38bdf8, // 飘窗顶板降板
  ac_ledge: 0x64748b,          // 室外空调板
  beam: 0xf59e0b,              // 顶面下挂结构梁
  lintel: 0x10b981,            // 门窗过梁
  window_sill: 0x94a3b8,       // 普通窗台下墙
  wall: 0xf4f3ef,              // 普通轻体隔墙
};

function isWallCategory(cat: string): boolean {
  return (
    cat === "wall" ||
    cat === "structural_column" ||
    cat === "beam" ||
    cat === "lintel" ||
    cat === "flue" ||
    cat === "bay_window_sill" ||
    cat === "bay_window_soffit" ||
    cat === "ac_ledge" ||
    cat === "window_sill"
  );
}

interface MeshRecord {
  chunk: MeshChunk;
  mesh: THREE.Mesh;
  edges: THREE.LineSegments;
  clayMat: THREE.MeshStandardMaterial;
  baseClayColor: number;
  semanticMat: THREE.MeshBasicMaterial;
  flatWhiteMat: THREE.MeshBasicMaterial;
  worldCenter: THREE.Vector3;
}

export class InteriorViewport {
  private container: HTMLElement;
  private renderer: THREE.WebGLRenderer;
  private composer: EffectComposer;
  private gtaoPass: GTAOPass;
  private scene: THREE.Scene;
  private camera: THREE.PerspectiveCamera;
  private controls: OrbitControls;
  private rootGroup: THREE.Group;
  private underlayGroup: THREE.Group;
  private helperGroup: THREE.Group;
  private bobModelsGroup: THREE.Group;
  private bobModelObjects = new Map<string, THREE.Object3D>();
  private gltfLoader = new GLTFLoader();
  private sunLight: THREE.DirectionalLight;
  private hemiLight: THREE.HemisphereLight;
  private fillLight: THREE.DirectionalLight;
  private records: MeshRecord[] = [];
  private wallsCache: Wall[] = [];
  private cadSnapPoints: [number, number][] = [];
  private options: ViewportOptions;
  private callbacks: ViewportCallbacks;
  private rafId = 0;
  private resizeObserver: ResizeObserver;

  // Drawing / Delete tool state
  private raycaster = new THREE.Raycaster();
  private floorPlane = new THREE.Plane(new THREE.Vector3(0, 1, 0), 0);
  private drawStartCad: [number, number] | null = null;
  private snapMarker: THREE.Mesh;
  private previewMesh: THREE.Mesh;
  private previewMat: THREE.MeshBasicMaterial;
  private hoveredDeleteRecord: MeshRecord | null = null;
  private deleteHoverMat: THREE.MeshBasicMaterial;

  // Direct Bob model selection & floor-drag state
  private selectedBobId: string | null = null;
  private draggingBobId: string | null = null;
  private dragOffsetCad: [number, number] = [0, 0];
  private dragBaseZ = 0;
  private selectionRing: THREE.Mesh;

  // 3D Ruler / Measure tool state
  private measureStartCad: [number, number] | null = null;
  private measureEndCad: [number, number] | null = null;
  private measureLocked = false;
  private measureLine: THREE.Line;
  private measurePinA: THREE.Mesh;
  private measurePinB: THREE.Mesh;

  // Walkthrough controls state
  private keysPressed = new Set<string>();
  private isWalkDragging = false;
  private lastPointer = { x: 0, y: 0 };
  private walkYaw = 0;
  private walkPitch = 0;
  private lastFrameTime = performance.now();

  constructor(
    container: HTMLElement,
    initialOptions: ViewportOptions,
    callbacks: ViewportCallbacks = {}
  ) {
    this.container = container;
    this.options = { ...initialOptions };
    this.callbacks = callbacks;

    this.scene = new THREE.Scene();
    this.scene.background = new THREE.Color(0xe9ecf0);

    const w = Math.max(container.clientWidth, 1);
    const h = Math.max(container.clientHeight, 1);
    this.camera = new THREE.PerspectiveCamera(45, w / h, 0.08, 120);
    this.camera.filmGauge = 36;
    this.camera.setFocalLength(this.options.focalLengthMm);
    this.camera.position.set(1.5, 11.5, 11.0);

    this.renderer = new THREE.WebGLRenderer({
      antialias: true,
      preserveDrawingBuffer: true,
      powerPreference: "high-performance",
    });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    this.renderer.setSize(w, h);
    this.renderer.shadowMap.enabled = true;
    this.renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    this.renderer.toneMapping = THREE.ACESFilmicToneMapping;
    this.renderer.toneMappingExposure = 1.08;
    container.appendChild(this.renderer.domElement);

    const grid = new THREE.GridHelper(32, 32, 0xd0d7e2, 0xe0e5ec);
    grid.position.y = -0.15;
    this.scene.add(grid);

    // Z-up CAD -> Y-up Three.js
    this.rootGroup = new THREE.Group();
    this.rootGroup.rotation.x = -Math.PI / 2;
    this.scene.add(this.rootGroup);

    // GLB assets generated by Bob are standard glTF (Y-up, meters)
    this.bobModelsGroup = new THREE.Group();
    this.scene.add(this.bobModelsGroup);

    // CAD Underlay sits inside rootGroup slightly above z=0 floor slab
    this.underlayGroup = new THREE.Group();
    this.underlayGroup.position.z = 0.012;
    this.rootGroup.add(this.underlayGroup);

    // Interactive drawing helpers (snap ring + 3D ghost preview)
    this.helperGroup = new THREE.Group();
    this.rootGroup.add(this.helperGroup);

    const ringGeo = new THREE.RingGeometry(0.06, 0.12, 24);
    const ringMat = new THREE.MeshBasicMaterial({
      color: 0x0ea5e9,
      side: THREE.DoubleSide,
      depthTest: false,
    });
    this.snapMarker = new THREE.Mesh(ringGeo, ringMat);
    this.snapMarker.position.z = 0.04;
    this.snapMarker.visible = false;
    this.helperGroup.add(this.snapMarker);

    this.previewMat = new THREE.MeshBasicMaterial({
      color: 0x0ea5e9,
      transparent: true,
      opacity: 0.45,
      depthWrite: false,
    });
    this.previewMesh = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), this.previewMat);
    this.previewMesh.visible = false;
    this.helperGroup.add(this.previewMesh);

    this.deleteHoverMat = new THREE.MeshBasicMaterial({
      color: 0xef4444,
      transparent: true,
      opacity: 0.65,
      side: THREE.DoubleSide,
    });

    // Glowing architectural selection ring for placed Bob models (in Y-up scene)
    const selRingGeo = new THREE.RingGeometry(0.45, 0.54, 48);
    selRingGeo.rotateX(-Math.PI / 2);
    const selRingMat = new THREE.MeshBasicMaterial({
      color: 0x2f88ff,
      side: THREE.DoubleSide,
      transparent: true,
      opacity: 0.88,
      depthWrite: false,
    });
    this.selectionRing = new THREE.Mesh(selRingGeo, selRingMat);
    this.selectionRing.visible = false;
    this.scene.add(this.selectionRing);

    // 3D Ruler line & endpoint pins (in Z-up helperGroup)
    const mLineGeo = new THREE.BufferGeometry().setFromPoints([
      new THREE.Vector3(0, 0, 0.06),
      new THREE.Vector3(0, 0, 0.06),
    ]);
    const mLineMat = new THREE.LineBasicMaterial({
      color: 0x2f88ff,
      depthTest: false,
    });
    this.measureLine = new THREE.Line(mLineGeo, mLineMat);
    this.measureLine.visible = false;
    this.measureLine.renderOrder = 20;
    this.helperGroup.add(this.measureLine);

    const pinGeo = new THREE.CircleGeometry(0.08, 24);
    const pinMat = new THREE.MeshBasicMaterial({
      color: 0x2f88ff,
      side: THREE.DoubleSide,
      depthTest: false,
    });
    this.measurePinA = new THREE.Mesh(pinGeo, pinMat);
    this.measurePinA.visible = false;
    this.measurePinA.renderOrder = 21;
    this.measurePinB = new THREE.Mesh(pinGeo, pinMat.clone());
    this.measurePinB.visible = false;
    this.measurePinB.renderOrder = 21;
    this.helperGroup.add(this.measurePinA, this.measurePinB);

    // Studio architectural white-model lighting
    this.hemiLight = new THREE.HemisphereLight(0xf8fbff, 0xd9d4cb, 1.28);
    this.scene.add(this.hemiLight);

    this.sunLight = new THREE.DirectionalLight(0xfff4e0, 2.65);
    this.sunLight.castShadow = true;
    this.sunLight.shadow.mapSize.set(4096, 4096);
    this.sunLight.shadow.camera.near = 0.5;
    this.sunLight.shadow.camera.far = 45;
    const d = 11.5;
    this.sunLight.shadow.camera.left = -d;
    this.sunLight.shadow.camera.right = d;
    this.sunLight.shadow.camera.top = d;
    this.sunLight.shadow.camera.bottom = -d;
    this.sunLight.shadow.bias = -0.0003;
    this.sunLight.shadow.normalBias = 0.018;
    this.scene.add(this.sunLight);
    this.scene.add(this.sunLight.target);

    this.fillLight = new THREE.DirectionalLight(0xdcebff, 0.52);
    this.fillLight.position.set(-10, 7, 10);
    this.scene.add(this.fillLight);

    // Post-processing with GTAO
    this.composer = new EffectComposer(this.renderer);
    this.composer.addPass(new RenderPass(this.scene, this.camera));

    this.gtaoPass = new GTAOPass(this.scene, this.camera, w, h);
    this.gtaoPass.output = GTAOPass.OUTPUT.Default;
    this.gtaoPass.blendIntensity = 0.72;
    this.gtaoPass.updateGtaoMaterial({
      radius: 0.42,
      distanceExponent: 1.8,
      thickness: 0.65,
      scale: 1.0,
      samples: 16,
      distanceFallOff: 1.0,
    });
    this.gtaoPass.updatePdMaterial({
      lumaPhi: 10,
      depthPhi: 2,
      normalPhi: 3,
      radius: 4,
      rings: 2,
      samples: 16,
    });
    this.gtaoPass.enabled = this.options.enableAo;
    this.composer.addPass(this.gtaoPass);
    this.composer.addPass(new OutputPass());

    this.controls = new OrbitControls(this.camera, this.renderer.domElement);
    this.controls.enableDamping = true;
    this.controls.dampingFactor = 0.08;
    this.controls.target.set(0, 0.9, 0);
    this.controls.maxPolarAngle = Math.PI * 0.495;

    this.updateSun();
    this.applyCameraLens();
    this.applyOrbitMouseButtons();

    this.resizeObserver = new ResizeObserver(() => this.handleResize());
    this.resizeObserver.observe(container);

    this.bindEvents();
    this.animate();
  }

  public loadCadUnderlay(underlay: CadUnderlay) {
    // Dispose old underlay lines
    while (this.underlayGroup.children.length > 0) {
      const child = this.underlayGroup.children[0] as THREE.LineSegments;
      this.underlayGroup.remove(child);
      child.geometry.dispose();
      (child.material as THREE.Material).dispose();
    }

    const addLineGroup = (coords: number[], color: number, opacityScale = 1.0) => {
      if (!coords || coords.length < 4) return;
      const verts = new Float32Array((coords.length / 2) * 3);
      let vi = 0;
      for (let i = 0; i < coords.length; i += 2) {
        verts[vi++] = coords[i];
        verts[vi++] = coords[i + 1];
        verts[vi++] = 0;
      }
      const geo = new THREE.BufferGeometry();
      geo.setAttribute("position", new THREE.BufferAttribute(verts, 3));
      const mat = new THREE.LineBasicMaterial({
        color,
        transparent: true,
        opacity: this.options.cadUnderlayOpacity * opacityScale,
        depthWrite: false,
      });
      mat.userData.opacityScale = opacityScale;
      const lines = new THREE.LineSegments(geo, mat);
      lines.renderOrder = 2;
      this.underlayGroup.add(lines);
    };

    // High-contrast architectural blueprint colors on top of the floor slab
    addLineGroup(underlay.other_lines, 0x94a3b8, 0.45);
    addLineGroup(underlay.furniture_lines, 0xd97706, 0.65);
    addLineGroup(underlay.opening_lines, 0x2563eb, 0.95);
    addLineGroup(underlay.wall_lines, 0x0f172a, 1.0);

    this.cadSnapPoints = [];
    for (let i = 0; i + 1 < underlay.snap_points.length; i += 2) {
      this.cadSnapPoints.push([underlay.snap_points[i], underlay.snap_points[i + 1]]);
    }

    this.underlayGroup.visible = this.options.showCadUnderlay;
  }

  public loadMeshes(chunks: MeshChunk[], walls: Wall[] = []) {
    this.wallsCache = walls;
    this.clearDeleteHover();

    for (const r of this.records) {
      this.rootGroup.remove(r.mesh);
      this.rootGroup.remove(r.edges);
      r.mesh.geometry.dispose();
      r.edges.geometry.dispose();
      r.clayMat.dispose();
      r.semanticMat.dispose();
      r.flatWhiteMat.dispose();
    }
    this.records = [];

    for (const chunk of chunks) {
      const geo = new THREE.BufferGeometry();
      geo.setAttribute("position", new THREE.Float32BufferAttribute(chunk.positions, 3));
      geo.setAttribute("normal", new THREE.Float32BufferAttribute(chunk.normals, 3));
      geo.setAttribute("uv", new THREE.Float32BufferAttribute(chunk.uvs, 2));
      geo.setIndex(chunk.indices);
      geo.computeBoundingBox();

      const isGlass = chunk.category === "glass";
      const isFrame = chunk.category === "frame";
      const isCeiling = chunk.category === "ceiling";
      const isFloor = chunk.category === "floor";
      const isFurniture = chunk.category === "furniture";
      const isRug = chunk.category === "rug";

      let color = 0xf4f3ef;
      let roughness = 0.9;
      let metalness = 0.0;
      let opacity = 1.0;
      let transparent = false;

      if (isFloor) {
        color = 0xe8e4dc;
        roughness = 0.82;
      } else if (isCeiling) {
        color = 0xf7f6f3;
        roughness = 0.92;
      } else if (chunk.category === "ac_ledge") {
        color = 0xd2d6dc;
        roughness = 0.92;
      } else if (isRug) {
        color = FURNITURE_PASTEL_COLORS[chunk.material_key] ?? 0xe6ddd0;
        roughness = 0.95;
      } else if (isFurniture) {
        color = FURNITURE_PASTEL_COLORS[chunk.material_key] ?? 0xe3cdc2;
        roughness = 0.86;
      } else if (isFrame) {
        color = 0x475569;
        roughness = 0.45;
        metalness = 0.25;
      } else if (isGlass) {
        color = 0xcfe9fc;
        roughness = 0.08;
        opacity = 0.18;
        transparent = true;
      }

      const clayMat = new THREE.MeshStandardMaterial({
        color,
        roughness,
        metalness,
        transparent,
        opacity,
        depthWrite: !isGlass,
        side: THREE.DoubleSide,
      });

      const mesh = new THREE.Mesh(geo, clayMat);
      mesh.castShadow = !isGlass && !isFloor && !isRug;
      mesh.receiveShadow = !isGlass;

      const edgeGeo = new THREE.EdgesGeometry(geo, 26);
      const edgeMat = new THREE.LineBasicMaterial({
        color: isFrame ? 0x1e293b : isFurniture ? 0x94a3b8 : 0x64748b,
        transparent: true,
        opacity: isFurniture ? 0.34 : 0.38,
      });
      const edges = new THREE.LineSegments(edgeGeo, edgeMat);

      const semColor = SEMANTIC_COLORS[chunk.semantic_id] ?? 0x94a3b8;
      const semanticMat = new THREE.MeshBasicMaterial({
        color: semColor,
        side: THREE.DoubleSide,
      });
      const flatWhiteMat = new THREE.MeshBasicMaterial({
        color: 0xffffff,
        polygonOffset: true,
        polygonOffsetFactor: 1,
        polygonOffsetUnits: 1,
        side: THREE.DoubleSide,
      });

      const localCenter = new THREE.Vector3();
      geo.boundingBox?.getCenter(localCenter);
      const worldCenter = new THREE.Vector3(localCenter.x, localCenter.z, -localCenter.y);

      this.rootGroup.add(mesh);
      this.rootGroup.add(edges);
      this.records.push({
        chunk,
        mesh,
        edges,
        clayMat,
        baseClayColor: color,
        semanticMat,
        flatWhiteMat,
        worldCenter,
      });
    }

    this.applyVisibilityAndMaterials();
  }

  public updateOptions(partial: Partial<ViewportOptions>) {
    const prevMode = this.options.cameraMode;
    const prevTwoPoint = this.options.twoPointPerspective;
    const prevTool = this.options.activeTool;
    this.options = { ...this.options, ...partial };

    if (partial.cameraMode && partial.cameraMode !== prevMode) {
      this.switchCameraMode(partial.cameraMode);
    }
    if (partial.activeTool && partial.activeTool !== prevTool) {
      this.cancelActiveStroke();
      this.clearDeleteHover();
      this.applyOrbitMouseButtons();
      this.renderer.domElement.style.cursor =
        this.options.activeTool === "navigate"
          ? "grab"
          : this.options.activeTool === "delete"
          ? "pointer"
          : "crosshair";
    }
    if (partial.eyeHeightM !== undefined && this.options.cameraMode === "walk") {
      this.camera.position.y = this.options.eyeHeightM;
    }
    if (partial.twoPointPerspective !== undefined && partial.twoPointPerspective !== prevTwoPoint) {
      if (this.options.twoPointPerspective) {
        this.walkPitch = 0;
      }
    }

    this.gtaoPass.enabled = this.options.enableAo;
    this.underlayGroup.visible = this.options.showCadUnderlay;
    for (const child of this.underlayGroup.children) {
      const mat = (child as THREE.LineSegments).material as THREE.LineBasicMaterial;
      const scale = (mat.userData.opacityScale as number) ?? 1.0;
      mat.opacity = this.options.cadUnderlayOpacity * scale;
    }

    this.updateSun();
    this.applyCameraLens();
    this.applyVisibilityAndMaterials();
  }

  public cancelActiveStroke() {
    this.drawStartCad = null;
    this.previewMesh.visible = false;
    this.snapMarker.visible = false;
    this.clearMeasure();
    this.callbacks.onToolHint?.(null);
  }

  public clearMeasure() {
    this.measureStartCad = null;
    this.measureEndCad = null;
    this.measureLocked = false;
    this.measureLine.visible = false;
    this.measurePinA.visible = false;
    this.measurePinB.visible = false;
    this.callbacks.onMeasureUpdate?.(null);
  }

  private computeSceneBoundsCad(): { cx: number; cy: number; span: number } {
    if (this.records.length === 0) {
      return { cx: 0, cy: 0, span: 10 };
    }
    const box = new THREE.Box3();
    for (const r of this.records) {
      if (r.chunk.category === "ceiling") continue;
      box.expandByObject(r.mesh);
    }
    if (box.isEmpty()) {
      return { cx: 0, cy: 0, span: 10 };
    }
    const size = new THREE.Vector3();
    const center = new THREE.Vector3();
    box.getSize(size);
    box.getCenter(center);
    // Three.js (x, y, z) -> CAD (x, -z)
    const span = Math.max(size.x, size.z, 4.5);
    return { cx: center.x, cy: -center.z, span };
  }

  /** Switch to Top-Down Plan View directly over the CAD underlay for fast wall/door/window tracing */
  public setTopDownPlanView() {
    this.options.cameraMode = "orbit";
    this.options.showCeiling = false;
    this.options.showCadUnderlay = true;
    this.controls.enabled = true;
    const { cx, cy, span } = this.computeSceneBoundsCad();
    const height = Math.max(span * 1.45, 11.5);
    this.camera.position.set(cx, height, -cy + 0.04);
    this.controls.target.set(cx, 0, -cy);
    this.controls.update();
    this.applyCameraLens();
    this.applyOrbitMouseButtons();
    this.underlayGroup.visible = true;
    this.applyVisibilityAndMaterials();
  }

  public getFloorDropPointCad(): [number, number] {
    if (this.options.cameraMode === "walk") {
      const dir = new THREE.Vector3();
      this.camera.getWorldDirection(dir);
      const drop = this.camera.position.clone().addScaledVector(dir, 2.0);
      return [
        Math.round(drop.x * 20) / 20,
        Math.round(-drop.z * 20) / 20,
      ];
    }
    return [
      Math.round(this.controls.target.x * 20) / 20,
      Math.round(-this.controls.target.z * 20) / 20,
    ];
  }

  public teleportToCadPoint(
    cadX: number,
    cadY: number,
    lookCadX?: number,
    lookCadY?: number,
    focalMm?: number
  ) {
    const threeX = cadX;
    const threeZ = -cadY;
    const eyeY = this.options.eyeHeightM;
    this.options.cameraMode = "walk";
    this.controls.enabled = false;
    if (focalMm !== undefined) {
      this.options.focalLengthMm = focalMm;
      this.applyCameraLens();
    }
    this.camera.position.set(threeX, eyeY, threeZ);
    if (lookCadX !== undefined && lookCadY !== undefined) {
      const dx = lookCadX - cadX;
      const dz = -(lookCadY - cadY);
      this.walkYaw = Math.atan2(-dx, -dz);
    }
    this.walkPitch = 0;
    this.applyWalkOrientation();
    this.applyVisibilityAndMaterials();
  }

  public resetBirdEyeView() {
    this.options.cameraMode = "orbit";
    this.options.showCeiling = false;
    this.controls.enabled = true;
    const { cx, cy, span } = this.computeSceneBoundsCad();
    const dist = Math.max(span * 1.05, 8.5);
    this.camera.position.set(cx + dist * 0.18, dist * 1.02, -cy + dist * 0.92);
    this.controls.target.set(cx, 0.7, -cy);
    this.controls.update();
    this.applyCameraLens();
    this.applyOrbitMouseButtons();
    this.applyVisibilityAndMaterials();
  }

  public getCameraPreset(name = "当前机位"): CameraPreset {
    const dir = new THREE.Vector3();
    this.camera.getWorldDirection(dir);
    const target = this.camera.position.clone().addScaledVector(dir, 4.0);
    return {
      id: `cam-${Date.now()}`,
      name,
      position: [this.camera.position.x, -this.camera.position.z, this.camera.position.y],
      target: [target.x, -target.z, target.y],
      focal_length_mm: this.options.focalLengthMm,
      sensor_width_mm: 36,
      shift_x: 0,
      shift_y: this.options.twoPointPerspective ? this.options.shiftY : 0,
      two_point_perspective: this.options.twoPointPerspective,
      aspect_ratio: this.camera.aspect,
    };
  }

  public async upsertBobGlbModel(
    id: string,
    glbBuffer: ArrayBuffer,
    posCad: [number, number, number],
    yawDeg = 0,
    scale = 1
  ): Promise<void> {
    this.removeBobModel(id);
    const gltf = await new Promise<{ scene: THREE.Group }>((resolve, reject) => {
      this.gltfLoader.parse(glbBuffer, "", resolve, reject);
    });
    const wrapper = new THREE.Group();
    wrapper.name = `bob-${id}`;
    wrapper.userData.bobId = id;
    gltf.scene.traverse((obj) => {
      obj.userData.bobId = id;
      if (obj instanceof THREE.Mesh) {
        obj.castShadow = true;
        obj.receiveShadow = true;
      }
    });
    wrapper.add(gltf.scene);
    this.applyBobWrapperTransform(wrapper, posCad, yawDeg, scale);
    this.bobModelsGroup.add(wrapper);
    this.bobModelObjects.set(id, wrapper);
    this.selectBobModel(id);
  }

  /** Lightweight fallback 3D solid when running in browser preview without binary GLB */
  public upsertBobPlaceholderModel(
    id: string,
    sizeM: [number, number, number],
    colorHex: number,
    posCad: [number, number, number],
    yawDeg = 0,
    scale = 1
  ) {
    this.removeBobModel(id);
    const wrapper = new THREE.Group();
    wrapper.name = `bob-${id}`;
    wrapper.userData.bobId = id;
    const geo = new THREE.BoxGeometry(sizeM[0], sizeM[2], sizeM[1]);
    const mat = new THREE.MeshStandardMaterial({
      color: colorHex,
      roughness: 0.5,
      metalness: 0.08,
    });
    const mesh = new THREE.Mesh(geo, mat);
    mesh.position.y = sizeM[2] * 0.5;
    mesh.castShadow = true;
    mesh.receiveShadow = true;
    mesh.userData.bobId = id;
    wrapper.add(mesh);
    this.applyBobWrapperTransform(wrapper, posCad, yawDeg, scale);
    this.bobModelsGroup.add(wrapper);
    this.bobModelObjects.set(id, wrapper);
    this.selectBobModel(id);
  }

  public selectBobModel(id: string | null) {
    this.selectedBobId = id;
    this.updateSelectionRing();
  }

  private updateSelectionRing() {
    if (!this.selectedBobId) {
      this.selectionRing.visible = false;
      return;
    }
    const obj = this.bobModelObjects.get(this.selectedBobId);
    if (!obj) {
      this.selectionRing.visible = false;
      return;
    }
    const box = new THREE.Box3().setFromObject(obj);
    const size = new THREE.Vector3();
    const center = new THREE.Vector3();
    box.getSize(size);
    box.getCenter(center);
    const radius = Math.max(Math.hypot(size.x, size.z) * 0.55, 0.35);
    this.selectionRing.scale.set(radius / 0.5, 1, radius / 0.5);
    this.selectionRing.position.set(center.x, Math.max(box.min.y, 0.025) + 0.01, center.z);
    this.selectionRing.visible = true;
  }

  public updateBobModelTransform(
    id: string,
    posCad: [number, number, number],
    yawDeg: number,
    scale: number
  ) {
    const obj = this.bobModelObjects.get(id);
    if (!obj) return;
    this.applyBobWrapperTransform(obj, posCad, yawDeg, scale);
    if (this.selectedBobId === id) {
      this.updateSelectionRing();
    }
  }

  public removeBobModel(id: string) {
    const existing = this.bobModelObjects.get(id);
    if (!existing) return;
    this.bobModelsGroup.remove(existing);
    existing.traverse((obj) => {
      if (obj instanceof THREE.Mesh) {
        obj.geometry.dispose();
        if (Array.isArray(obj.material)) {
          obj.material.forEach((m) => m.dispose());
        } else {
          obj.material.dispose();
        }
      }
    });
    this.bobModelObjects.delete(id);
    if (this.selectedBobId === id) {
      this.selectedBobId = null;
      this.selectionRing.visible = false;
    }
  }

  private applyBobWrapperTransform(
    obj: THREE.Object3D,
    posCad: [number, number, number],
    yawDeg: number,
    scale: number
  ) {
    // CAD Z-up (x, y, z) -> Three.js Y-up (x, z, -y)
    obj.position.set(posCad[0], posCad[2], -posCad[1]);
    obj.rotation.set(0, THREE.MathUtils.degToRad(yawDeg), 0);
    const s = Math.max(scale, 0.05);
    obj.scale.set(s, s, s);
  }

  private applyOrbitMouseButtons() {
    if (this.options.activeTool === "navigate") {
      this.controls.mouseButtons = {
        LEFT: THREE.MOUSE.ROTATE,
        MIDDLE: THREE.MOUSE.DOLLY,
        RIGHT: THREE.MOUSE.PAN,
      };
    } else {
      // Reserve LEFT click for drawing/deleting while keeping RIGHT drag pan & MIDDLE rotate!
      this.controls.mouseButtons = {
        LEFT: null as unknown as THREE.MOUSE,
        MIDDLE: THREE.MOUSE.ROTATE,
        RIGHT: THREE.MOUSE.PAN,
      };
    }
  }

  private switchCameraMode(mode: CameraMode) {
    if (mode === "walk") {
      this.controls.enabled = false;
      if (this.camera.position.y > 3.2) {
        this.camera.position.set(0.3, this.options.eyeHeightM, 2.8);
        this.walkYaw = 0.08;
        this.walkPitch = 0;
      } else {
        const dir = new THREE.Vector3();
        this.camera.getWorldDirection(dir);
        this.walkYaw = Math.atan2(-dir.x, -dir.z);
        this.walkPitch = this.options.twoPointPerspective
          ? 0
          : Math.asin(THREE.MathUtils.clamp(dir.y, -0.8, 0.8));
        this.camera.position.y = this.options.eyeHeightM;
      }
      this.applyWalkOrientation();
    } else {
      this.controls.enabled = true;
      const dir = new THREE.Vector3();
      this.camera.getWorldDirection(dir);
      this.controls.target.copy(this.camera.position).addScaledVector(dir, 3.0);
      this.controls.update();
      this.applyOrbitMouseButtons();
    }
  }

  private applyWalkOrientation() {
    const euler = new THREE.Euler(
      this.options.twoPointPerspective ? 0 : this.walkPitch,
      this.walkYaw,
      0,
      "YXZ"
    );
    this.camera.quaternion.setFromEuler(euler);
  }

  private applyCameraLens() {
    this.camera.setFocalLength(this.options.focalLengthMm);
    const w = Math.max(this.container.clientWidth, 1);
    const h = Math.max(this.container.clientHeight, 1);
    if (
      this.options.cameraMode === "walk" &&
      this.options.twoPointPerspective &&
      Math.abs(this.options.shiftY) > 1e-4
    ) {
      const offsetY = Math.round(-this.options.shiftY * h);
      this.camera.setViewOffset(w, h, 0, offsetY, w, h);
    } else {
      this.camera.clearViewOffset();
    }
    this.camera.updateProjectionMatrix();
  }

  private applyVisibilityAndMaterials() {
    const camPos = this.camera.position;
    const camDir = new THREE.Vector3();
    this.camera.getWorldDirection(camDir);

    for (const r of this.records) {
      const isCeiling = r.chunk.category === "ceiling";
      const isFurniture = r.chunk.category === "furniture" || r.chunk.category === "rug";
      const isFloor = r.chunk.category === "floor";
      const isGlass = r.chunk.category === "glass";
      const isWall = isWallCategory(r.chunk.category);

      let visible = true;
      if (isCeiling) {
        visible = this.options.showCeiling;
      } else if (isFurniture) {
        visible = this.options.showFurniture;
      } else if (
        this.options.autoHideBackWalls &&
        this.options.cameraMode === "walk" &&
        isWall
      ) {
        const toWall = r.worldCenter.clone().sub(camPos);
        const horizDist = Math.hypot(toWall.x, toWall.z);
        const fwdDot = toWall.x * camDir.x + toWall.z * camDir.z;
        if (horizDist < 0.55 && fwdDot > 0) {
          visible = false;
        }
      }

      if (isWall) {
        const targetColor = this.options.showStructureColor
          ? (STRUCTURE_COLORS[r.chunk.category] ?? r.baseClayColor)
          : r.baseClayColor;
        r.clayMat.color.setHex(targetColor);
        if (this.options.xrayWalls) {
          r.clayMat.transparent = true;
          r.clayMat.opacity = 0.42;
          r.clayMat.depthWrite = false;
        } else {
          r.clayMat.transparent = false;
          r.clayMat.opacity = 1.0;
          r.clayMat.depthWrite = true;
        }
        r.clayMat.needsUpdate = true;
      }

      r.mesh.visible = visible;
      r.edges.visible =
        this.options.showEdges && visible && !isFloor && !isGlass && r.chunk.category !== "rug";
    }
  }

  private updateSun() {
    const az = THREE.MathUtils.degToRad(this.options.sunAzimuthDeg);
    const alt = THREE.MathUtils.degToRad(this.options.sunAltitudeDeg);
    const dist = 20;
    const x = dist * Math.cos(alt) * Math.sin(az);
    const y = dist * Math.sin(alt);
    const z = dist * Math.cos(alt) * Math.cos(az);
    this.sunLight.position.set(x, Math.max(y, 1.5), z);
    this.sunLight.target.position.set(0, 0.8, 0);
    this.sunLight.target.updateMatrixWorld();
  }

  /** Export 4 pixel-aligned passes (always hiding CAD underlay & drawing helpers!) */
  public async exportPasses(width = 1536, height = 1024): Promise<ExportedPass[]> {
    const prevSize = new THREE.Vector2();
    this.renderer.getSize(prevSize);
    const prevPixelRatio = this.renderer.getPixelRatio();
    const prevAspect = this.camera.aspect;
    const prevBg = this.scene.background;
    const prevTone = this.renderer.toneMapping;
    const prevUnderlayVis = this.underlayGroup.visible;
    const prevHelperVis = this.helperGroup.visible;
    const prevXray = this.options.xrayWalls;
    const prevStructColor = this.options.showStructureColor;

    // Temporarily disable CAD underlay, helpers, x-ray, and structure debug colors for spotless AI passes
    this.underlayGroup.visible = false;
    this.helperGroup.visible = false;
    if (prevXray || prevStructColor) {
      this.options.xrayWalls = false;
      this.options.showStructureColor = false;
      this.applyVisibilityAndMaterials();
    }
    // 导出 clay.png 时将家具恢复为纯净建筑白模色，避免淡彩干扰 AI 生图配色自由度
    for (const r of this.records) {
      if (r.chunk.category === "furniture") {
        r.clayMat.color.setHex(0xeee9df);
      } else if (r.chunk.category === "rug") {
        r.clayMat.color.setHex(0xdad5cc);
      }
    }

    const exportCam = this.camera.clone();
    exportCam.aspect = width / height;
    exportCam.filmGauge = 36;
    exportCam.setFocalLength(this.options.focalLengthMm);
    if (
      this.options.cameraMode === "walk" &&
      this.options.twoPointPerspective &&
      Math.abs(this.options.shiftY) > 1e-4
    ) {
      exportCam.setViewOffset(
        width,
        height,
        0,
        Math.round(-this.options.shiftY * height),
        width,
        height
      );
    } else {
      exportCam.clearViewOffset();
    }
    exportCam.updateProjectionMatrix();

    this.renderer.setPixelRatio(1);
    this.renderer.setSize(width, height, false);
    this.composer.setPixelRatio(1);
    this.composer.setSize(width, height);

    const capture = async (
      name: ExportedPass["name"],
      filename: string,
      label: string
    ): Promise<ExportedPass> => {
      const dataUrl = this.renderer.domElement.toDataURL("image/png");
      const res = await fetch(dataUrl);
      const buf = new Uint8Array(await res.arrayBuffer());
      return { name, filename, label, dataUrl, bytes: buf };
    };

    const passes: ExportedPass[] = [];

    // 1. Clay + GTAO
    const savedCam = this.camera;
    this.scene.background = new THREE.Color(0xf2f4f7);
    this.renderer.toneMapping = THREE.ACESFilmicToneMapping;
    (this.composer.passes[0] as RenderPass).camera = exportCam;
    this.gtaoPass.camera = exportCam;
    this.composer.render();
    passes.push(await capture("clay", "clay.png", "白模光影 (Clay+AO)"));
    (this.composer.passes[0] as RenderPass).camera = savedCam;
    this.gtaoPass.camera = savedCam;

    // 2. Linear Normalized Depth
    exportCam.updateMatrixWorld(true);
    exportCam.matrixWorldInverse.copy(exportCam.matrixWorld).invert();
    const box = new THREE.Box3().setFromObject(this.rootGroup);
    const corners = [
      new THREE.Vector3(box.min.x, box.min.y, box.min.z),
      new THREE.Vector3(box.max.x, box.min.y, box.min.z),
      new THREE.Vector3(box.min.x, box.max.y, box.min.z),
      new THREE.Vector3(box.max.x, box.max.y, box.min.z),
      new THREE.Vector3(box.min.x, box.min.y, box.max.z),
      new THREE.Vector3(box.max.x, box.min.y, box.max.z),
      new THREE.Vector3(box.min.x, box.max.y, box.max.z),
      new THREE.Vector3(box.max.x, box.max.y, box.max.z),
    ];
    const invView = exportCam.matrixWorldInverse;
    let minZ = Infinity;
    let maxZ = 0.5;
    for (const c of corners) {
      const viewPos = c.clone().applyMatrix4(invView);
      const depth = -viewPos.z;
      if (depth > 0.2) {
        minZ = Math.min(minZ, depth);
        maxZ = Math.max(maxZ, depth);
      }
    }
    const nearFit =
      this.options.cameraMode === "walk"
        ? 0.45
        : Number.isFinite(minZ)
        ? Math.max(0.3, minZ * 0.9)
        : 0.5;
    const farFit =
      this.options.cameraMode === "walk"
        ? Math.min(Math.max(maxZ, 7.5), 11.5)
        : Math.max(nearFit + 2.0, maxZ * 1.05);

    const depthMat = new THREE.ShaderMaterial({
      uniforms: { uNear: { value: nearFit }, uFar: { value: farFit } },
      vertexShader: `
        varying float vDepth;
        void main() {
          vec4 mvPos = modelViewMatrix * vec4(position, 1.0);
          vDepth = -mvPos.z;
          gl_Position = projectionMatrix * mvPos;
        }
      `,
      fragmentShader: `
        uniform float uNear;
        uniform float uFar;
        varying float vDepth;
        void main() {
          float norm = clamp((uFar - vDepth) / max(uFar - uNear, 0.001), 0.0, 1.0);
          float linearVal = pow(norm, 2.2);
          gl_FragColor = vec4(vec3(linearVal), 1.0);
        }
      `,
      side: THREE.DoubleSide,
    });

    const prevEdgeVis = this.records.map((r) => r.edges.visible);
    const prevMeshVis = this.records.map((r) => r.mesh.visible);
    for (const r of this.records) {
      r.edges.visible = false;
      if (r.chunk.category === "glass") r.mesh.visible = false;
      else r.mesh.material = depthMat;
    }
    this.scene.background = new THREE.Color(0x000000);
    this.renderer.toneMapping = THREE.NoToneMapping;
    this.renderer.render(this.scene, exportCam);
    passes.push(await capture("depth", "depth.png", "归一化深度 (Depth)"));
    depthMat.dispose();

    // 3. Clean Architectural Lineart
    for (const r of this.records) {
      if (r.chunk.category === "glass") {
        r.mesh.visible = false;
      } else {
        r.mesh.material = r.flatWhiteMat;
        r.edges.visible = r.mesh.visible && r.chunk.category !== "floor";
        const em = r.edges.material as THREE.LineBasicMaterial;
        em.color.setHex(0x111111);
        em.opacity = 1.0;
      }
    }
    this.scene.background = new THREE.Color(0xffffff);
    this.renderer.render(this.scene, exportCam);
    passes.push(await capture("lineart", "lineart.png", "建筑线稿 (Lineart)"));

    // 4. Semantic Color Mask
    this.records.forEach((r, idx) => {
      r.edges.visible = false;
      r.mesh.visible = prevMeshVis[idx];
      r.mesh.material = r.semanticMat;
    });
    this.scene.background = new THREE.Color(0x000000);
    this.renderer.render(this.scene, exportCam);
    passes.push(await capture("segment", "segment.png", "室内语义色块 (Segment)"));

    // Restore viewport
    this.records.forEach((r, idx) => {
      r.mesh.visible = prevMeshVis[idx];
      r.mesh.material = r.clayMat;
      if (r.chunk.category === "furniture" || r.chunk.category === "rug") {
        r.clayMat.color.setHex(r.baseClayColor);
      }
      r.edges.visible = prevEdgeVis[idx];
      const em = r.edges.material as THREE.LineBasicMaterial;
      const isFurn = r.chunk.category === "furniture";
      const isFrame = r.chunk.category === "frame";
      em.color.setHex(isFrame ? 0x1e293b : isFurn ? 0x94a3b8 : 0x64748b);
      em.opacity = isFurn ? 0.34 : 0.38;
    });
    this.underlayGroup.visible = prevUnderlayVis;
    this.helperGroup.visible = prevHelperVis;
    this.options.xrayWalls = prevXray;
    this.options.showStructureColor = prevStructColor;
    this.scene.background = prevBg;
    this.renderer.toneMapping = prevTone;
    this.renderer.setPixelRatio(prevPixelRatio);
    this.renderer.setSize(prevSize.x, prevSize.y, false);
    this.composer.setPixelRatio(prevPixelRatio);
    this.composer.setSize(prevSize.x, prevSize.y);
    this.camera.aspect = prevAspect;
    this.applyCameraLens();
    this.applyVisibilityAndMaterials();

    return passes;
  }

  // ==================== Interactive Drawing & Snapping ====================

  private getPointerNdc(e: PointerEvent): THREE.Vector2 {
    const rect = this.renderer.domElement.getBoundingClientRect();
    return new THREE.Vector2(
      ((e.clientX - rect.left) / rect.width) * 2 - 1,
      -((e.clientY - rect.top) / rect.height) * 2 + 1
    );
  }

  /** Raycast floor plane and snap to CAD points, existing wall endpoints, wall centerlines & orthogonal axes */
  private pickSnappedCadPoint(e: PointerEvent, anchor: [number, number] | null): { pt: [number, number]; snapped: boolean } | null {
    const ndc = this.getPointerNdc(e);
    this.raycaster.setFromCamera(ndc, this.camera);
    const hit = new THREE.Vector3();
    if (!this.raycaster.ray.intersectPlane(this.floorPlane, hit)) {
      return null;
    }
    // Three (x, y, z) -> CAD (x, -z)
    let x = hit.x;
    let y = -hit.z;
    let snapped = false;

    const isOpeningTool =
      this.options.activeTool === "draw_door" ||
      this.options.activeTool === "draw_window" ||
      this.options.activeTool === "draw_sliding";

    // 1. Snap to wall centerline first for opening tools
    if (isOpeningTool && this.wallsCache.length > 0) {
      let bestDist = 0.38;
      let bestProj: [number, number] | null = null;
      for (const w of this.wallsCache) {
        const dx = w.end.x - w.start.x;
        const dy = w.end.y - w.start.y;
        const len2 = dx * dx + dy * dy;
        if (len2 < 1e-4) continue;
        const t = Math.max(0, Math.min(1, ((x - w.start.x) * dx + (y - w.start.y) * dy) / len2));
        const px = w.start.x + t * dx;
        const py = w.start.y + t * dy;
        const d = Math.hypot(x - px, y - py);
        if (d < bestDist) {
          bestDist = d;
          bestProj = [px, py];
        }
      }
      if (bestProj) {
        x = bestProj[0];
        y = bestProj[1];
        snapped = true;
      }
    }

    // 2. Snap to existing wall endpoints & CAD underlay vertices
    let bestPtDist = 0.2;
    let bestPt: [number, number] | null = null;
    for (const w of this.wallsCache) {
      for (const ep of [w.start, w.end]) {
        const d = Math.hypot(x - ep.x, y - ep.y);
        if (d < bestPtDist) {
          bestPtDist = d;
          bestPt = [ep.x, ep.y];
        }
      }
    }
    if (!bestPt && this.options.showCadUnderlay) {
      for (const p of this.cadSnapPoints) {
        const d = Math.hypot(x - p[0], y - p[1]);
        if (d < bestPtDist) {
          bestPtDist = d;
          bestPt = p;
        }
      }
    }
    if (bestPt) {
      x = bestPt[0];
      y = bestPt[1];
      snapped = true;
    }

    // 3. Orthogonal snap (0 / 90 deg) when drawing 2nd point (within 6 deg or Shift held)
    if (anchor) {
      const dx = x - anchor[0];
      const dy = y - anchor[1];
      const len = Math.hypot(dx, dy);
      if (len > 0.05) {
        const deg = Math.abs((Math.atan2(dy, dx) * 180) / Math.PI);
        const nearH = deg < 6 || deg > 174;
        const nearV = Math.abs(deg - 90) < 6;
        if (e.shiftKey) {
          if (Math.abs(dx) >= Math.abs(dy)) y = anchor[1];
          else x = anchor[0];
          snapped = true;
        } else if (nearH) {
          y = anchor[1];
          snapped = true;
        } else if (nearV) {
          x = anchor[0];
          snapped = true;
        }
      }
    }

    return { pt: [x, y], snapped };
  }

  private updatePreviewBox(start: [number, number], end: [number, number]) {
    const dx = end[0] - start[0];
    const dy = end[1] - start[1];
    const len = Math.hypot(dx, dy);
    if (len < 0.05) {
      this.previewMesh.visible = false;
      return;
    }
    const cx = (start[0] + end[0]) * 0.5;
    const cy = (start[1] + end[1]) * 0.5;
    const yaw = Math.atan2(dy, dx);

    const isWall = this.options.activeTool === "draw_wall";
    const thick = isWall ? this.options.drawWallThicknessM : 0.16;
    const z0 = isWall ? 0 : this.options.drawOpeningSillM;
    const h = isWall ? this.options.ceilingHeightM : this.options.drawOpeningHeightM;

    this.previewMat.color.setHex(
      isWall
        ? 0x0ea5e9
        : this.options.activeTool === "draw_window"
        ? 0x06b6d4
        : 0x10b981
    );
    this.previewMesh.scale.set(len, thick, h);
    this.previewMesh.position.set(cx, cy, z0 + h * 0.5);
    this.previewMesh.rotation.set(0, 0, yaw);
    this.previewMesh.visible = true;

    const toolName =
      isWall
        ? "补画墙体"
        : this.options.activeTool === "draw_window"
        ? "补画窗户"
        : this.options.activeTool === "draw_sliding"
        ? "补画推拉门"
        : "补画房门";
    this.callbacks.onToolHint?.(
      `${toolName}：长度 ${len.toFixed(2)} m · 左键落点确认 / 右键或 Esc 取消`
    );
  }

  private clearDeleteHover() {
    if (this.hoveredDeleteRecord) {
      this.hoveredDeleteRecord.mesh.material = this.hoveredDeleteRecord.clayMat;
      this.hoveredDeleteRecord = null;
    }
  }

  private pickDeletableRecord(e: PointerEvent): MeshRecord | null {
    const ndc = this.getPointerNdc(e);
    this.raycaster.setFromCamera(ndc, this.camera);
    const candidates = this.records.filter(
      (r) =>
        r.mesh.visible &&
        (r.chunk.element_id.startsWith("W-") || r.chunk.element_id.startsWith("O-"))
    );
    const hits = this.raycaster.intersectObjects(
      candidates.map((r) => r.mesh),
      false
    );
    if (hits.length === 0) return null;
    return candidates.find((r) => r.mesh === hits[0].object) ?? null;
  }

  private bindEvents() {
    const dom = this.renderer.domElement;
    dom.addEventListener("pointerdown", this.onPointerDown);
    dom.addEventListener("contextmenu", this.onContextMenu);
    window.addEventListener("pointermove", this.onPointerMove);
    window.addEventListener("pointerup", this.onPointerUp);
    window.addEventListener("keydown", this.onKeyDown);
    window.addEventListener("keyup", this.onKeyUp);
  }

  private onContextMenu = (e: MouseEvent) => {
    if (this.drawStartCad) {
      e.preventDefault();
      this.cancelActiveStroke();
    }
  };

  private pickBobModelId(e: PointerEvent): string | null {
    if (this.bobModelObjects.size === 0) return null;
    const ndc = this.getPointerNdc(e);
    this.raycaster.setFromCamera(ndc, this.camera);
    const hits = this.raycaster.intersectObjects(this.bobModelsGroup.children, true);
    for (const hit of hits) {
      let cur: THREE.Object3D | null = hit.object;
      while (cur) {
        if (typeof cur.userData?.bobId === "string") {
          return cur.userData.bobId;
        }
        cur = cur.parent;
      }
    }
    return null;
  }

  private pickFloorRawCad(e: PointerEvent): [number, number] | null {
    const ndc = this.getPointerNdc(e);
    this.raycaster.setFromCamera(ndc, this.camera);
    const hit = new THREE.Vector3();
    if (!this.raycaster.ray.intersectPlane(this.floorPlane, hit)) return null;
    return [hit.x, -hit.z];
  }

  private updateMeasureVisual(a: [number, number], b: [number, number], locked: boolean) {
    const posAttr = this.measureLine.geometry.getAttribute("position") as THREE.BufferAttribute;
    posAttr.setXYZ(0, a[0], a[1], 0.06);
    posAttr.setXYZ(1, b[0], b[1], 0.06);
    posAttr.needsUpdate = true;
    this.measureLine.visible = true;

    this.measurePinA.position.set(a[0], a[1], 0.065);
    this.measurePinA.visible = true;
    this.measurePinB.position.set(b[0], b[1], 0.065);
    this.measurePinB.visible = true;

    this.emitMeasureReadout(a, b, locked);
  }

  private emitMeasureReadout(a: [number, number], b: [number, number], locked: boolean) {
    if (!this.callbacks.onMeasureUpdate) return;
    const dx = b[0] - a[0];
    const dy = b[1] - a[1];
    const dist = Math.hypot(dx, dy);
    const midThree = new THREE.Vector3((a[0] + b[0]) * 0.5, 0.12, -(a[1] + b[1]) * 0.5);
    midThree.project(this.camera);
    const w = this.container.clientWidth;
    const h = this.container.clientHeight;
    const sx = (midThree.x * 0.5 + 0.5) * w;
    const sy = (-midThree.y * 0.5 + 0.5) * h;
    this.callbacks.onMeasureUpdate({
      distanceM: dist,
      dxM: Math.abs(dx),
      dyM: Math.abs(dy),
      screenPos: [sx, sy],
      locked,
    });
  }

  private onPointerDown = (e: PointerEvent) => {
    // Handle Delete tool
    if (this.options.activeTool === "delete" && e.button === 0) {
      const bobId = this.pickBobModelId(e);
      if (bobId) {
        this.callbacks.onDeleteElement?.(bobId);
        return;
      }
      const rec = this.pickDeletableRecord(e);
      if (rec) {
        const id = rec.chunk.element_id;
        this.clearDeleteHover();
        this.callbacks.onDeleteElement?.(id);
      }
      return;
    }

    // Handle 3D Ruler / Measure tool
    if (this.options.activeTool === "measure" && e.button === 0) {
      const picked = this.pickSnappedCadPoint(e, this.measureStartCad);
      if (!picked) return;
      if (!this.measureStartCad || this.measureLocked) {
        this.measureStartCad = picked.pt;
        this.measureEndCad = picked.pt;
        this.measureLocked = false;
        this.updateMeasureVisual(picked.pt, picked.pt, false);
        this.callbacks.onToolHint?.("点击第二个点完成测距 · 右键或 Esc 清除");
      } else {
        this.measureEndCad = picked.pt;
        this.measureLocked = true;
        this.updateMeasureVisual(this.measureStartCad, picked.pt, true);
        this.callbacks.onToolHint?.("再次点击重新测量 · Esc 退出测距");
      }
      return;
    }

    // Handle Draw Wall / Door / Window / Sliding Door
    if (this.options.activeTool !== "navigate" && e.button === 0) {
      const picked = this.pickSnappedCadPoint(e, this.drawStartCad);
      if (!picked) return;
      if (!this.drawStartCad) {
        this.drawStartCad = picked.pt;
        this.callbacks.onToolHint?.("已定起点 · 移动鼠标定终点（按住 Shift 强制正交，右键取消）");
      } else {
        const start = this.drawStartCad;
        const end = picked.pt;
        this.cancelActiveStroke();
        if (this.options.activeTool === "draw_wall") {
          this.callbacks.onDrawWall?.(start, end);
        } else {
          const kind =
            this.options.activeTool === "draw_window"
              ? "window"
              : this.options.activeTool === "draw_sliding"
              ? "sliding_door"
              : "door";
          this.callbacks.onDrawOpening?.(kind, start, end);
        }
      }
      return;
    }

    // Direct 3D selection & floor dragging of placed Bob furniture in Navigate (Orbit) mode
    if (this.options.activeTool === "navigate" && this.options.cameraMode === "orbit" && e.button === 0) {
      const hitBob = this.pickBobModelId(e);
      if (hitBob) {
        this.selectBobModel(hitBob);
        this.callbacks.onSelectBobModel?.(hitBob);
        const obj = this.bobModelObjects.get(hitBob);
        const floorPt = this.pickFloorRawCad(e);
        if (obj && floorPt) {
          this.draggingBobId = hitBob;
          this.dragOffsetCad = [obj.position.x - floorPt[0], -obj.position.z - floorPt[1]];
          this.dragBaseZ = obj.position.y;
          this.controls.enabled = false;
          this.renderer.domElement.style.cursor = "grabbing";
        }
        return;
      } else if (this.selectedBobId) {
        this.selectBobModel(null);
        this.callbacks.onSelectBobModel?.(null);
      }
    }

    // Walkthrough look drag
    if (this.options.cameraMode === "walk" && e.button === 0) {
      this.isWalkDragging = true;
      this.lastPointer = { x: e.clientX, y: e.clientY };
    }
  };

  private onPointerMove = (e: PointerEvent) => {
    // Active Bob furniture drag on floor
    if (this.draggingBobId) {
      const floorPt = this.pickFloorRawCad(e);
      const obj = this.bobModelObjects.get(this.draggingBobId);
      if (floorPt && obj) {
        let nx = floorPt[0] + this.dragOffsetCad[0];
        let ny = floorPt[1] + this.dragOffsetCad[1];
        if (!e.shiftKey) {
          // Gentle 5cm magnetic grid snap; hold Shift for continuous precision
          nx = Math.round(nx * 20) / 20;
          ny = Math.round(ny * 20) / 20;
        }
        obj.position.set(nx, this.dragBaseZ, -ny);
        this.updateSelectionRing();
        this.callbacks.onDragBobModel?.(this.draggingBobId, [nx, ny, this.dragBaseZ]);
      }
      return;
    }

    // Delete tool hover highlight
    if (this.options.activeTool === "delete") {
      const rec = this.pickDeletableRecord(e);
      if (rec !== this.hoveredDeleteRecord) {
        this.clearDeleteHover();
        if (rec) {
          this.hoveredDeleteRecord = rec;
          rec.mesh.material = this.deleteHoverMat;
          this.callbacks.onToolHint?.(`点击左键删除构件：${rec.chunk.element_id}`);
        } else {
          this.callbacks.onToolHint?.("悬停在任意墙体、门窗或摆件上，点击左键删除");
        }
      }
      return;
    }

    // 3D Ruler hover & live distance update
    if (this.options.activeTool === "measure") {
      const picked = this.pickSnappedCadPoint(e, this.measureStartCad);
      if (picked) {
        this.snapMarker.position.set(picked.pt[0], picked.pt[1], 0.04);
        (this.snapMarker.material as THREE.MeshBasicMaterial).color.setHex(
          picked.snapped ? 0x10b981 : 0x2f88ff
        );
        this.snapMarker.visible = true;
        if (this.measureStartCad && !this.measureLocked) {
          this.measureEndCad = picked.pt;
          this.updateMeasureVisual(this.measureStartCad, picked.pt, false);
        }
      }
      return;
    }

    // Drawing tool live snap ring & 3D ghost preview
    if (this.options.activeTool !== "navigate") {
      const picked = this.pickSnappedCadPoint(e, this.drawStartCad);
      if (picked) {
        this.snapMarker.position.set(picked.pt[0], picked.pt[1], 0.04);
        (this.snapMarker.material as THREE.MeshBasicMaterial).color.setHex(
          picked.snapped ? 0x10b981 : 0x38bdf8
        );
        this.snapMarker.visible = true;
        if (this.drawStartCad) {
          this.updatePreviewBox(this.drawStartCad, picked.pt);
        }
      }
      return;
    }

    // Hover cursor affordance over placed Bob furniture
    if (this.options.cameraMode === "orbit" && this.bobModelObjects.size > 0) {
      const hoveredBob = this.pickBobModelId(e);
      this.renderer.domElement.style.cursor = hoveredBob ? "grab" : "default";
    }

    // Walkthrough look drag
    if (!this.isWalkDragging || this.options.cameraMode !== "walk") return;
    const dx = e.clientX - this.lastPointer.x;
    const dy = e.clientY - this.lastPointer.y;
    this.lastPointer = { x: e.clientX, y: e.clientY };

    this.walkYaw -= dx * 0.0045;
    if (!this.options.twoPointPerspective) {
      this.walkPitch = THREE.MathUtils.clamp(this.walkPitch - dy * 0.004, -1.1, 1.1);
    } else {
      this.walkPitch = 0;
    }
    this.applyWalkOrientation();
  };

  private onPointerUp = () => {
    if (this.draggingBobId) {
      this.draggingBobId = null;
      if (this.options.cameraMode === "orbit") {
        this.controls.enabled = true;
      }
      this.renderer.domElement.style.cursor = "grab";
    }
    this.isWalkDragging = false;
  };

  private onKeyDown = (e: KeyboardEvent) => {
    if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) {
      return;
    }
    if (e.key === "Escape") {
      this.cancelActiveStroke();
    }
    this.keysPressed.add(e.code);
  };

  private onKeyUp = (e: KeyboardEvent) => {
    this.keysPressed.delete(e.code);
  };

  private handleResize() {
    const w = Math.max(this.container.clientWidth, 1);
    const h = Math.max(this.container.clientHeight, 1);
    this.camera.aspect = w / h;
    this.renderer.setSize(w, h);
    this.composer.setSize(w, h);
    this.applyCameraLens();
  }

  private animate = () => {
    this.rafId = requestAnimationFrame(this.animate);
    const now = performance.now();
    const dt = Math.min((now - this.lastFrameTime) / 1000, 0.05);
    this.lastFrameTime = now;

    if (this.options.cameraMode === "orbit") {
      this.controls.update();
    } else {
      const speed = (this.keysPressed.has("ShiftLeft") ? 4.5 : 2.2) * dt;
      const forward = new THREE.Vector3(-Math.sin(this.walkYaw), 0, -Math.cos(this.walkYaw));
      const right = new THREE.Vector3(Math.cos(this.walkYaw), 0, -Math.sin(this.walkYaw));
      let moved = false;
      if (this.keysPressed.has("KeyW") || this.keysPressed.has("ArrowUp")) {
        this.camera.position.addScaledVector(forward, speed);
        moved = true;
      }
      if (this.keysPressed.has("KeyS") || this.keysPressed.has("ArrowDown")) {
        this.camera.position.addScaledVector(forward, -speed);
        moved = true;
      }
      if (this.keysPressed.has("KeyD") || this.keysPressed.has("ArrowRight")) {
        this.camera.position.addScaledVector(right, speed);
        moved = true;
      }
      if (this.keysPressed.has("KeyA") || this.keysPressed.has("ArrowLeft")) {
        this.camera.position.addScaledVector(right, -speed);
        moved = true;
      }
      this.camera.position.y = this.options.eyeHeightM;
      this.applyWalkOrientation();
      if (moved) {
        this.applyVisibilityAndMaterials();
      }
    }

    if (this.options.enableAo) {
      this.composer.render();
    } else {
      this.renderer.render(this.scene, this.camera);
    }

    if (this.measureStartCad && this.measureEndCad && this.measureLine.visible) {
      this.emitMeasureReadout(this.measureStartCad, this.measureEndCad, this.measureLocked);
    }

    if (this.callbacks.onCameraUpdate) {
      const dir = new THREE.Vector3();
      this.camera.getWorldDirection(dir);
      const t = this.camera.position.clone().addScaledVector(dir, 3.0);
      this.callbacks.onCameraUpdate({
        posCad: [this.camera.position.x, -this.camera.position.z, this.camera.position.y],
        targetCad: [t.x, -t.z, t.y],
        yawRad: Math.atan2(-dir.z, dir.x),
        focalLengthMm: this.options.focalLengthMm,
      });
    }
  };

  public dispose() {
    cancelAnimationFrame(this.rafId);
    this.resizeObserver.disconnect();
    this.renderer.domElement.removeEventListener("pointerdown", this.onPointerDown);
    this.renderer.domElement.removeEventListener("contextmenu", this.onContextMenu);
    window.removeEventListener("pointermove", this.onPointerMove);
    window.removeEventListener("pointerup", this.onPointerUp);
    window.removeEventListener("keydown", this.onKeyDown);
    window.removeEventListener("keyup", this.onKeyUp);
    this.controls.dispose();
    this.composer.dispose();
    this.renderer.dispose();
    if (this.renderer.domElement.parentElement === this.container) {
      this.container.removeChild(this.renderer.domElement);
    }
  }
}
