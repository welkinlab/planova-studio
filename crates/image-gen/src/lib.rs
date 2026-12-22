use arch_schema::{CameraPreset, SunState};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageProviderConfig {
    pub id: String,
    pub kind: String,
    pub base_url: Option<String>,
    pub model: String,
    pub workflow: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptInput {
    pub room_name: String,
    pub style_preset: String,
    pub user_prompt: String,
    pub material_prompts: Vec<String>,
    pub camera: Option<CameraPreset>,
    pub sun: SunState,
}

pub fn assemble_interior_prompt(input: &PromptInput) -> String {
    let focal = input
        .camera
        .as_ref()
        .map(|c| format!("{:.0}mm architectural wide-angle lens", c.focal_length_mm))
        .unwrap_or_else(|| "24mm architectural wide-angle lens".to_string());
    let mats = if input.material_prompts.is_empty() {
        "warm matte white walls, natural light oak wood flooring, soft fabric upholstery".to_string()
    } else {
        input.material_prompts.join("; ")
    };
    format!(
        "Photorealistic residential interior photography of {}, {}, strict two-point perspective with vertical lines straight. Natural sunlight entering windows (azimuth {:.0} deg, altitude {:.0} deg), soft bounced global illumination. Style: {}. Materials: {}. {}. Strictly preserve exact room layout, walls, ceiling geometry, window positions, and furniture placement/scale from the reference white-model image while refining placeholder furniture blocks into realistic high-craft interior furnishings.",
        input.room_name,
        focal,
        input.sun.azimuth_deg,
        input.sun.altitude_deg,
        input.style_preset,
        mats,
        input.user_prompt
    )
}
