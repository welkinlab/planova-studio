use arch_schema::InteriorDocument;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmProviderConfig {
    pub id: String,
    pub kind: String,
    pub base_url: Option<String>,
    pub model: String,
    pub supports_vision: bool,
    pub supports_tools: bool,
}

/// 生成供大模型消费的紧凑室内场景摘要（控制在 1.5k token 内）
pub fn build_scene_summary(doc: &InteriorDocument) -> String {
    format!(
        "项目: {} | 默认层高: {:.2}m | 墙体: {} 段 | 门窗: {} 个 | 家具代理: {} 件 | 太阳: 方位 {:.0}° 高度 {:.0}°",
        doc.meta.name,
        doc.meta.default_ceiling_height_m,
        doc.walls.len(),
        doc.openings.len(),
        doc.furniture.len(),
        doc.sun.azimuth_deg,
        doc.sun.altitude_deg
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_compact_scene_summary() {
        let mut doc = InteriorDocument::default();
        doc.meta.name = "样板间".to_string();
        doc.meta.default_ceiling_height_m = 2.95;
        doc.sun.azimuth_deg = 140.0;
        doc.sun.altitude_deg = 35.0;

        let summary = build_scene_summary(&doc);
        assert!(summary.contains("样板间"));
        assert!(summary.contains("2.95m"));
        assert!(summary.contains("方位 140° 高度 35°"));
    }
}
