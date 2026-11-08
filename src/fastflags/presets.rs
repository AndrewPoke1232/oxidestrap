#![allow(dead_code)]

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineeringPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub flags: &'static [(&'static str, &'static str)],
}

pub const PRESET_COLLISION_GEOMETRY: &str = "collision_visualizer";
pub const PRESET_WIREFRAME: &str = "wireframe_mode";
pub const PRESET_MICROPROFILER: &str = "microprofiler_web_server";
pub const PRESET_MESH_LOD: &str = "mesh_lod_visualizer";
pub const PRESET_GRAY_SKYBOX: &str = "gray_studio_skybox";

pub const ENGINEERING_PRESETS: &[EngineeringPreset] = &[
    EngineeringPreset {
        id: PRESET_COLLISION_GEOMETRY,
        name: "Physics Collision Geometry",
        category: "Physics & Simulation",
        description: "Visualizes unthemed collision hulls, physical collision geometry, and contact manifold points for debugging hitboxes",
        flags: &[
            ("FFlagDebugDisplayUnthemedCollisionGeometry", "True"),
            ("FFlagDebugPhysicsShowCollisionGeometry", "True"),
            ("FFlagDebugPhysicsShowContactPoints", "True"),
        ],
    },
    EngineeringPreset {
        id: PRESET_WIREFRAME,
        name: "Wireframe Rendering",
        category: "Graphics & Meshes",
        description: "Forces rasterizer into wireframe fill mode to inspect polygon density, mesh topology, and occluded geometry",
        flags: &[
            ("FFlagDebugRenderingSetWireframe", "True"),
        ],
    },
    EngineeringPreset {
        id: PRESET_MICROPROFILER,
        name: "Microprofiler Web Server (Port 1338)",
        category: "Engine Profiling",
        description: "Enables internal microprofiler HTTP daemon on port 1338 for inspecting frame timelines and thread schedulers in your web browser",
        flags: &[
            ("FIntMicroprofilerWebServerPort", "1338"),
            ("DFFlagDebugEnableMicroProfilerWebServer", "True"),
            ("FFlagDebugEnableMicroProfilerWebServer", "True"),
        ],
    },
    EngineeringPreset {
        id: PRESET_MESH_LOD,
        name: "Mesh LOD Visualizer",
        category: "Graphics & Meshes",
        description: "Colors all mesh parts according to their current Level-Of-Detail tier for rendering performance analysis",
        flags: &[
            ("FFlagDebugShowMeshLod", "True"),
        ],
    },
    EngineeringPreset {
        id: PRESET_GRAY_SKYBOX,
        name: "Gray Studio Skybox",
        category: "Lighting & Calibration",
        description: "Replaces skybox with a neutral 50% gray field for PBR material calibration, reflectance tuning, and studio lighting inspection",
        flags: &[
            ("FFlagDebugSkyGray", "True"),
        ],
    },
];

/// Returns preset definition by identifier
pub fn get_preset(id: &str) -> Option<&'static EngineeringPreset> {
    ENGINEERING_PRESETS.iter().find(|p| p.id.eq_ignore_ascii_case(id))
}

/// Helper to parse a flag string into a properly typed `serde_json::Value`
fn parse_flag_value(val_str: &str) -> Value {
    if val_str.eq_ignore_ascii_case("true") {
        Value::Bool(true)
    } else if val_str.eq_ignore_ascii_case("false") {
        Value::Bool(false)
    } else if let Ok(n) = val_str.parse::<i64>() {
        Value::Number(n.into())
    } else {
        Value::String(val_str.to_string())
    }
}

/// Applies an engineering preset to an existing JSON map
pub fn apply_preset_to_map(map: &mut serde_json::Map<String, Value>, preset_id: &str) -> bool {
    if let Some(preset) = get_preset(preset_id) {
        for (key, val_str) in preset.flags {
            map.insert(key.to_string(), parse_flag_value(val_str));
        }
        true
    } else {
        false
    }
}

/// Removes all flags associated with an engineering preset from a JSON map
pub fn remove_preset_from_map(map: &mut serde_json::Map<String, Value>, preset_id: &str) -> bool {
    if let Some(preset) = get_preset(preset_id) {
        let mut removed = false;
        for (key, _) in preset.flags {
            if map.remove(*key).is_some() {
                removed = true;
            }
        }
        removed
    } else {
        false
    }
}

/// Checks whether all flags in a preset are currently active with matching values
pub fn is_preset_active_in_map(map: &serde_json::Map<String, Value>, preset_id: &str) -> bool {
    if let Some(preset) = get_preset(preset_id) {
        preset.flags.iter().all(|(key, expected_val_str)| {
            match map.get(*key) {
                Some(Value::String(s)) => s.eq_ignore_ascii_case(expected_val_str),
                Some(Value::Bool(b)) => {
                    let b_str = if *b { "true" } else { "false" };
                    b_str.eq_ignore_ascii_case(expected_val_str)
                }
                Some(Value::Number(n)) => {
                    n.to_string() == *expected_val_str
                }
                _ => false,
            }
        })
    } else {
        false
    }
}

/// Applies an engineering preset to a raw JSON text string, preserving other keys
pub fn apply_preset_to_json(raw_json: &str, preset_id: &str) -> Result<String, String> {
    let mut map: serde_json::Map<String, Value> = if raw_json.trim().is_empty() {
        serde_json::Map::new()
    } else {
        serde_json::from_str(raw_json).map_err(|e| format!("Invalid JSON: {}", e))?
    };

    if !apply_preset_to_map(&mut map, preset_id) {
        return Err(format!("Unknown engineering preset: {}", preset_id));
    }

    serde_json::to_string_pretty(&map).map_err(|e| format!("Failed to serialize JSON: {}", e))
}

/// Removes an engineering preset from a raw JSON text string
pub fn remove_preset_from_json(raw_json: &str, preset_id: &str) -> Result<String, String> {
    let mut map: serde_json::Map<String, Value> = if raw_json.trim().is_empty() {
        return Ok("{}".to_string());
    } else {
        serde_json::from_str(raw_json).map_err(|e| format!("Invalid JSON: {}", e))?
    };

    remove_preset_from_map(&mut map, preset_id);
    serde_json::to_string_pretty(&map).map_err(|e| format!("Failed to serialize JSON: {}", e))
}

/// Checks if an engineering preset is active in a raw JSON text string
pub fn is_preset_applied_to_json(raw_json: &str, preset_id: &str) -> bool {
    if let Ok(map) = serde_json::from_str::<serde_json::Map<String, Value>>(raw_json) {
        is_preset_active_in_map(&map, preset_id)
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_engineering_presets_list_not_empty() {
        assert!(ENGINEERING_PRESETS.len() >= 5);
        assert!(get_preset(PRESET_COLLISION_GEOMETRY).is_some());
        assert!(get_preset(PRESET_WIREFRAME).is_some());
        assert!(get_preset(PRESET_MICROPROFILER).is_some());
        assert!(get_preset(PRESET_MESH_LOD).is_some());
        assert!(get_preset(PRESET_GRAY_SKYBOX).is_some());
    }

    #[test]
    fn test_apply_and_remove_collision_visualizer_preset() {
        let mut map = serde_json::Map::new();
        assert!(!is_preset_active_in_map(&map, PRESET_COLLISION_GEOMETRY));

        assert!(apply_preset_to_map(&mut map, PRESET_COLLISION_GEOMETRY));
        assert!(is_preset_active_in_map(&map, PRESET_COLLISION_GEOMETRY));
        assert_eq!(map.get("FFlagDebugDisplayUnthemedCollisionGeometry"), Some(&Value::Bool(true)));
        assert_eq!(map.get("FFlagDebugPhysicsShowCollisionGeometry"), Some(&Value::Bool(true)));
        assert_eq!(map.get("FFlagDebugPhysicsShowContactPoints"), Some(&Value::Bool(true)));

        assert!(remove_preset_from_map(&mut map, PRESET_COLLISION_GEOMETRY));
        assert!(!is_preset_active_in_map(&map, PRESET_COLLISION_GEOMETRY));
        assert!(!map.contains_key("FFlagDebugDisplayUnthemedCollisionGeometry"));
    }

    #[test]
    fn test_apply_and_remove_microprofiler_preset() {
        let initial_json = r#"{"DFIntTaskSchedulerTargetFps": 144}"#;
        let updated = apply_preset_to_json(initial_json, PRESET_MICROPROFILER).expect("apply should succeed");
        assert!(is_preset_applied_to_json(&updated, PRESET_MICROPROFILER));
        assert!(updated.contains("1338"));
        assert!(updated.contains("DFFlagDebugEnableMicroProfilerWebServer"));

        let reverted = remove_preset_from_json(&updated, PRESET_MICROPROFILER).expect("remove should succeed");
        assert!(!is_preset_applied_to_json(&reverted, PRESET_MICROPROFILER));
        assert!(!reverted.contains("1338"));
        assert!(reverted.contains("DFIntTaskSchedulerTargetFps"));
    }

    #[test]
    fn test_apply_and_remove_wireframe_and_mesh_lod_and_gray_skybox() {
        let mut map = serde_json::Map::new();
        apply_preset_to_map(&mut map, PRESET_WIREFRAME);
        apply_preset_to_map(&mut map, PRESET_MESH_LOD);
        apply_preset_to_map(&mut map, PRESET_GRAY_SKYBOX);

        assert!(is_preset_active_in_map(&map, PRESET_WIREFRAME));
        assert!(is_preset_active_in_map(&map, PRESET_MESH_LOD));
        assert!(is_preset_active_in_map(&map, PRESET_GRAY_SKYBOX));

        remove_preset_from_map(&mut map, PRESET_WIREFRAME);
        assert!(!is_preset_active_in_map(&map, PRESET_WIREFRAME));
        assert!(is_preset_active_in_map(&map, PRESET_MESH_LOD));
        assert!(is_preset_active_in_map(&map, PRESET_GRAY_SKYBOX));
    }
}
