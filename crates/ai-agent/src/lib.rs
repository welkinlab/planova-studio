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
