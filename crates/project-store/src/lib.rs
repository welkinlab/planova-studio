use std::path::Path;

use anyhow::{Context, Result};
use arch_schema::InteriorDocument;

pub fn save_project_dir(dir: &Path, doc: &InteriorDocument) -> Result<()> {
    std::fs::create_dir_all(dir.join("import"))?;
    std::fs::create_dir_all(dir.join("renders"))?;
    std::fs::create_dir_all(dir.join("exports"))?;
    let json = serde_json::to_string_pretty(doc)?;
    std::fs::write(dir.join("project.json"), json)
        .with_context(|| format!("保存工程失败: {}", dir.display()))?;
    Ok(())
}

pub fn load_project_dir(dir: &Path) -> Result<InteriorDocument> {
    let raw = std::fs::read_to_string(dir.join("project.json"))
        .with_context(|| format!("读取工程失败: {}", dir.display()))?;
    Ok(serde_json::from_str(&raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn save_and_load_project_roundtrip() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("planova_proj_test_{nanos}"));

        let mut doc = InteriorDocument::default();
        doc.meta.name = "测试工程".to_string();
        doc.meta.default_ceiling_height_m = 3.1;

        save_project_dir(&dir, &doc).expect("save project");
        assert!(dir.join("import").is_dir());
        assert!(dir.join("renders").is_dir());
        assert!(dir.join("exports").is_dir());
        assert!(dir.join("project.json").is_file());

        let loaded = load_project_dir(&dir).expect("load project");
        assert_eq!(loaded.meta.name, "测试工程");
        assert!((loaded.meta.default_ceiling_height_m - 3.1).abs() < 1e-6);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_missing_project_returns_error() {
        let missing = std::env::temp_dir().join("planova_nonexistent_project_dir_xyz");
        assert!(load_project_dir(&missing).is_err());
    }
}
