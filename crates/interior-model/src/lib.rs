use arch_schema::{InteriorDocument, Opening, OpeningKind, Point2, Wall};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("层高必须大于 1.8 米，当前值: {0}")]
    InvalidCeilingHeight(f64),
    #[error("墙体长度过短（至少 0.10 米）")]
    WallTooShort,
    #[error("门窗宽度过窄（至少 0.25 米）")]
    OpeningTooNarrow,
    #[error("未找到目标构件: {0}")]
    ElementNotFound(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    SetGlobalCeilingHeight {
        height_m: f64,
    },
    SetWallMaterial {
        wall_id: String,
        material_key: String,
    },
    SetSun {
        azimuth_deg: f64,
        altitude_deg: f64,
    },
    AddWall {
        start: Point2,
        end: Point2,
        thickness_m: f64,
    },
    DeleteWall {
        wall_id: String,
    },
    AddOpening {
        kind: OpeningKind,
        start: Point2,
        end: Point2,
        sill_height_m: f64,
        height_m: f64,
    },
    DeleteOpening {
        opening_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transaction {
    pub label: String,
    pub commands: Vec<Command>,
}

pub struct DocumentStore {
    current: InteriorDocument,
    undo_stack: Vec<InteriorDocument>,
    redo_stack: Vec<InteriorDocument>,
}

impl DocumentStore {
    pub fn new(doc: InteriorDocument) -> Self {
        Self {
            current: doc,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn document(&self) -> &InteriorDocument {
        &self.current
    }

    pub fn preview(&self, tx: &Transaction) -> Result<InteriorDocument, ModelError> {
        let mut draft = self.current.clone();
        for cmd in &tx.commands {
            apply_command(&mut draft, cmd)?;
        }
        Ok(draft)
    }

    pub fn commit(&mut self, tx: &Transaction) -> Result<(), ModelError> {
        let next = self.preview(tx)?;
        self.undo_stack.push(self.current.clone());
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.current = next;
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.current.clone());
            self.current = prev;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.current.clone());
            self.current = next;
            true
        } else {
            false
        }
    }
}

fn next_numeric_id(existing: impl Iterator<Item = String>, prefix: &str) -> String {
    let max_n = existing
        .filter_map(|id| id.strip_prefix(prefix).and_then(|s| s.parse::<usize>().ok()))
        .max()
        .unwrap_or(0);
    format!("{}{:03}", prefix, max_n + 1)
}

fn apply_command(doc: &mut InteriorDocument, cmd: &Command) -> Result<(), ModelError> {
    match cmd {
        Command::SetGlobalCeilingHeight { height_m } => {
            if *height_m <= 1.8 {
                return Err(ModelError::InvalidCeilingHeight(*height_m));
            }
            doc.meta.default_ceiling_height_m = *height_m;
            for w in &mut doc.walls {
                match w.role {
                    arch_schema::WallRole::Wall
                    | arch_schema::WallRole::StructuralColumn
                    | arch_schema::WallRole::Flue => {
                        if w.base_z_m < 0.01 {
                            w.height_m = *height_m;
                        }
                    }
                    arch_schema::WallRole::Beam => {
                        w.base_z_m = (*height_m - w.height_m).max(1.8);
                    }
                    arch_schema::WallRole::Lintel | arch_schema::WallRole::BayWindowSoffit => {
                        w.height_m = (*height_m - w.base_z_m).max(0.05);
                    }
                    arch_schema::WallRole::WindowSill
                    | arch_schema::WallRole::BayWindowSill
                    | arch_schema::WallRole::AcLedge => {}
                }
            }
            for r in &mut doc.rooms {
                r.ceiling_height_m = *height_m;
            }
        }
        Command::SetWallMaterial {
            wall_id,
            material_key,
        } => {
            let wall = doc
                .walls
                .iter_mut()
                .find(|w| w.id == *wall_id)
                .ok_or_else(|| ModelError::ElementNotFound(wall_id.clone()))?;
            wall.material_key = material_key.clone();
        }
        Command::SetSun {
            azimuth_deg,
            altitude_deg,
        } => {
            doc.sun.azimuth_deg = *azimuth_deg;
            doc.sun.altitude_deg = *altitude_deg;
        }
        Command::AddWall {
            start,
            end,
            thickness_m,
        } => {
            if start.dist(*end) < 0.10 {
                return Err(ModelError::WallTooShort);
            }
            let id = next_numeric_id(doc.walls.iter().map(|w| w.id.clone()), "W-");
            doc.walls.push(Wall {
                id,
                start: *start,
                end: *end,
                thickness_m: thickness_m.clamp(0.06, 0.60),
                height_m: doc.meta.default_ceiling_height_m,
                base_z_m: 0.0,
                footprint: None,
                holes: Vec::new(),
                role: arch_schema::WallRole::Wall,
                is_structural: false,
                layer: "manual".to_string(),
                material_key: "wall_latex_pearl_white".to_string(),
            });
        }
        Command::DeleteWall { wall_id } => {
            let before = doc.walls.len();
            doc.walls.retain(|w| w.id != *wall_id);
            if doc.walls.len() == before {
                return Err(ModelError::ElementNotFound(wall_id.clone()));
            }
        }
        Command::AddOpening {
            kind,
            start,
            end,
            sill_height_m,
            height_m,
        } => {
            let span = start.dist(*end);
            if span < 0.25 {
                return Err(ModelError::OpeningTooNarrow);
            }
            let dx = end.x - start.x;
            let dy = end.y - start.y;
            let center = Point2::new((start.x + end.x) * 0.5, (start.y + end.y) * 0.5);
            let is_horiz = dx.abs() >= dy.abs();
            let (width_m, depth_m) = if is_horiz {
                (span, 0.12)
            } else {
                (0.12, span)
            };
            let id = next_numeric_id(doc.openings.iter().map(|o| o.id.clone()), "O-");
            doc.openings.push(Opening {
                id,
                kind: *kind,
                center,
                width_m: (width_m * 100.0).round() / 100.0,
                depth_m: (depth_m * 100.0).round() / 100.0,
                sill_height_m: sill_height_m.max(0.0),
                height_m: height_m.clamp(0.4, doc.meta.default_ceiling_height_m),
                yaw_deg: dy.atan2(dx).to_degrees(),
                jamb_start: Some(*start),
                jamb_end: Some(*end),
                swing_dir: None,
                source_block: Some("manual".to_string()),
                layer: "manual".to_string(),
            });
        }
        Command::DeleteOpening { opening_id } => {
            // Strip "-FRAME" / "-GLASS" suffix if clicked on opening frame mesh
            let clean_id = opening_id
                .strip_suffix("-FRAME")
                .or_else(|| opening_id.strip_suffix("-GLASS"))
                .unwrap_or(opening_id);
            let before = doc.openings.len();
            doc.openings.retain(|o| o.id != clean_id);
            if doc.openings.len() == before {
                return Err(ModelError::ElementNotFound(opening_id.clone()));
            }
        }
    }
    Ok(())
}
