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
