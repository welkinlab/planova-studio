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

#[cfg(test)]
mod tests {
    use super::*;
    use arch_schema::{Room, RoomKind, WallRole};

    fn sample_doc() -> InteriorDocument {
        let mut doc = InteriorDocument::default();
        doc.walls.push(Wall {
            id: "W-001".to_string(),
            start: Point2::new(0.0, 0.0),
            end: Point2::new(4.0, 0.0),
            thickness_m: 0.24,
            height_m: 2.85,
            base_z_m: 0.0,
            footprint: None,
            holes: Vec::new(),
            role: WallRole::Wall,
            is_structural: false,
            layer: "WALL".to_string(),
            material_key: "wall_latex_pearl_white".to_string(),
        });
        doc.walls.push(Wall {
            id: "W-002".to_string(),
            start: Point2::new(0.0, 0.0),
            end: Point2::new(4.0, 0.0),
            thickness_m: 0.24,
            height_m: 0.45,
            base_z_m: 2.40,
            footprint: None,
            holes: Vec::new(),
            role: WallRole::Beam,
            is_structural: true,
            layer: "BEAM".to_string(),
            material_key: "wall_latex_pearl_white".to_string(),
        });
        doc.walls.push(Wall {
            id: "W-003".to_string(),
            start: Point2::new(1.0, 0.0),
            end: Point2::new(2.0, 0.0),
            thickness_m: 0.24,
            height_m: 0.85,
            base_z_m: 0.0,
            footprint: None,
            holes: Vec::new(),
            role: WallRole::WindowSill,
            is_structural: false,
            layer: "WALL".to_string(),
            material_key: "wall_latex_pearl_white".to_string(),
        });
        doc.rooms.push(Room {
            id: "R-001".to_string(),
            name: "客厅".to_string(),
            kind: RoomKind::LivingRoom,
            polygon: vec![
                Point2::new(0.0, 0.0),
                Point2::new(4.0, 0.0),
                Point2::new(4.0, 4.0),
                Point2::new(0.0, 4.0),
            ],
            floor_material: "floor_oak_herringbone".to_string(),
            ceiling_height_m: 2.85,
            baseboard_height_m: 0.08,
        });
        doc
    }

    #[test]
    fn add_delete_wall_and_undo_redo_cycle() {
        let mut store = DocumentStore::new(sample_doc());
        assert_eq!(store.document().walls.len(), 3);

        // Rejects too-short wall
        let err = store.commit(&Transaction {
            label: "short".to_string(),
            commands: vec![Command::AddWall {
                start: Point2::new(0.0, 0.0),
                end: Point2::new(0.05, 0.0),
                thickness_m: 0.2,
            }],
        });
        assert!(matches!(err, Err(ModelError::WallTooShort)));

        // Adds valid wall with clamped thickness and auto-incremented ID W-004
        store
            .commit(&Transaction {
                label: "add wall".to_string(),
                commands: vec![Command::AddWall {
                    start: Point2::new(0.0, 1.0),
                    end: Point2::new(3.0, 1.0),
                    thickness_m: 1.5, // should clamp to 0.60
                }],
            })
            .expect("commit valid wall");
        assert_eq!(store.document().walls.len(), 4);
        let added = store.document().walls.last().unwrap();
        assert_eq!(added.id, "W-004");
        assert!((added.thickness_m - 0.60).abs() < 1e-6);

        // Undo & Redo
        assert!(store.undo());
        assert_eq!(store.document().walls.len(), 3);
        assert!(store.redo());
        assert_eq!(store.document().walls.len(), 4);

        // Delete newly added wall
        store
            .commit(&Transaction {
                label: "delete".to_string(),
                commands: vec![Command::DeleteWall {
                    wall_id: "W-004".to_string(),
                }],
            })
            .expect("delete W-004");
        assert_eq!(store.document().walls.len(), 3);
        // Redo stack cleared after new commit
        assert!(!store.redo());
    }

    #[test]
    fn add_and_delete_opening_strips_mesh_suffixes() {
        let mut store = DocumentStore::new(InteriorDocument::default());

        let too_narrow = store.commit(&Transaction {
            label: "narrow".to_string(),
            commands: vec![Command::AddOpening {
                kind: OpeningKind::Door,
                start: Point2::new(0.0, 0.0),
                end: Point2::new(0.1, 0.0),
                sill_height_m: 0.0,
                height_m: 2.1,
            }],
        });
        assert!(matches!(too_narrow, Err(ModelError::OpeningTooNarrow)));

        store
            .commit(&Transaction {
                label: "add win".to_string(),
                commands: vec![Command::AddOpening {
                    kind: OpeningKind::Window,
                    start: Point2::new(0.0, 0.0),
                    end: Point2::new(1.5, 0.0),
                    sill_height_m: 0.85,
                    height_m: 1.55,
                }],
            })
            .expect("add window");
        assert_eq!(store.document().openings.len(), 1);
        assert_eq!(store.document().openings[0].id, "O-001");

        // Deleting via "-FRAME" suffix must match O-001
        store
            .commit(&Transaction {
                label: "del win".to_string(),
                commands: vec![Command::DeleteOpening {
                    opening_id: "O-001-FRAME".to_string(),
                }],
            })
            .expect("delete via frame suffix");
        assert!(store.document().openings.is_empty());
    }

    #[test]
    fn ceiling_height_updates_roles_and_rejects_invalid_values() {
        let mut store = DocumentStore::new(sample_doc());

        let bad = store.commit(&Transaction {
            label: "too low".to_string(),
            commands: vec![Command::SetGlobalCeilingHeight { height_m: 1.5 }],
        });
        assert!(matches!(bad, Err(ModelError::InvalidCeilingHeight(_))));

        store
            .commit(&Transaction {
                label: "raise ceiling".to_string(),
                commands: vec![Command::SetGlobalCeilingHeight { height_m: 3.20 }],
            })
            .expect("raise ceiling");

        let doc = store.document();
        assert!((doc.meta.default_ceiling_height_m - 3.20).abs() < 1e-6);
        assert!((doc.walls[0].height_m - 3.20).abs() < 1e-6); // Wall raised
        assert!((doc.walls[1].base_z_m - 2.75).abs() < 1e-6); // Beam lifted (3.20 - 0.45)
        assert!((doc.walls[2].height_m - 0.85).abs() < 1e-6); // WindowSill untouched
        assert!((doc.rooms[0].ceiling_height_m - 3.20).abs() < 1e-6);
    }

    #[test]
    fn transaction_is_atomic_when_second_command_fails() {
        let mut store = DocumentStore::new(sample_doc());
        let res = store.commit(&Transaction {
            label: "atomic".to_string(),
            commands: vec![
                Command::SetSun {
                    azimuth_deg: 90.0,
                    altitude_deg: 45.0,
                },
                Command::SetWallMaterial {
                    wall_id: "W-999".to_string(),
                    material_key: "wood".to_string(),
                },
            ],
        });
        assert!(matches!(res, Err(ModelError::ElementNotFound(_))));
        // First command must NOT have mutated store
        assert!((store.document().sun.azimuth_deg - 215.0).abs() < 1e-6);
    }
}
