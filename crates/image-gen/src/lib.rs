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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembles_prompt_with_defaults_and_custom_camera() {
        let p_default = assemble_interior_prompt(&PromptInput {
            room_name: "客厅".to_string(),
            style_preset: "奶油原木风".to_string(),
            user_prompt: "柔和日光".to_string(),
            material_prompts: vec![],
            camera: None,
            sun: SunState {
                azimuth_deg: 160.0,
                altitude_deg: 30.0,
                color_temp_k: 5200.0,
            },
        });
        assert!(p_default.contains("客厅"));
        assert!(p_default.contains("24mm architectural wide-angle lens"));
        assert!(p_default.contains("azimuth 160 deg, altitude 30 deg"));
        assert!(p_default.contains("warm matte white walls"));

        let p_custom = assemble_interior_prompt(&PromptInput {
            room_name: "主卧".to_string(),
            style_preset: "现代极简".to_string(),
            user_prompt: "暖光".to_string(),
            material_prompts: vec!["walnut floor".to_string(), "linen curtains".to_string()],
            camera: Some(CameraPreset {
                id: "c1".to_string(),
                name: "主卧".to_string(),
                position: [0.0, 0.0, 1.2],
                target: [1.0, 0.0, 1.2],
                focal_length_mm: 35.0,
                sensor_width_mm: 36.0,
                shift_x: 0.0,
                shift_y: 0.0,
                two_point_perspective: true,
                aspect_ratio: 1.5,
            }),
            sun: SunState::default(),
        });
        assert!(p_custom.contains("35mm architectural wide-angle lens"));
        assert!(p_custom.contains("walnut floor; linen curtains"));
    }
}
