//! Duskwood's source Light.dbc bands, adapted to Myth's linear HDR lighting.
//! Elwynn keeps the previously accepted appearance. Sampling is fixed noon/clear
//! at the source battlefield center; dynamic weather and sky domes are not ported.
use myth::prelude::*;
use serde_json::Value;

#[derive(Clone, Copy, Debug)]
pub(super) struct RegionLighting {
    pub sky_top: Vec3,
    pub sky_bottom: Vec3,
    pub ambient: Vec3,
    pub sun: Vec3,
    pub sun_intensity: f32,
}
impl Default for RegionLighting {
    fn default() -> Self {
        Self {
            sky_top: Vec3::new(0.38, 0.53, 0.67),
            sky_bottom: Vec3::new(0.14, 0.23, 0.28),
            ambient: Vec3::new(0.56, 0.60, 0.65),
            sun: Vec3::new(1., 0.94, 0.80),
            sun_intensity: 2.4,
        }
    }
}
impl RegionLighting {
    pub fn from_region(region: &Value) -> Self {
        if region["region_id"].as_str() != Some("duskwood") {
            return Self::default();
        }
        let source = &region["source_lighting"];
        let Some(ambient) = color(&source["ambient"]) else {
            // Menu packages intentionally have no map decode or Light.dbc sample.
            return Self::default();
        };
        let fallback = Self::default();
        Self {
            sky_top: color(&source["sky"][0]).unwrap_or(fallback.sky_top),
            sky_bottom: color(&source["sky"][4]).unwrap_or(fallback.sky_bottom),
            ambient,
            sun: color(&source["sun_diffuse"]).unwrap_or(fallback.sun),
            sun_intensity: fallback.sun_intensity,
        }
    }
}
fn color(value: &Value) -> Option<Vec3> {
    let v = value.as_array()?;
    if v.len() != 3 {
        return None;
    }
    let channel = |i: usize| {
        let s = v[i].as_f64()? as f32;
        if !s.is_finite() {
            return None;
        }
        let s = s.clamp(0., 1.);
        Some(if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        })
    };
    Some(Vec3::new(channel(0)?, channel(1)?, channel(2)?))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn source_sky_and_light_colors_are_linear() {
        let mut region = json!({"region_id":"duskwood", "source_lighting":{
            "ambient":[0.5,0.5,0.5], "sun_diffuse":[0.2,0.3,0.4],
            "fog_color":[0.4,0.3,0.2], "fog_end":900., "fog_start_fraction":0.3,
            "sky":[[0.1,0.1,0.2],[0.,0.,0.],[0.,0.,0.],[0.,0.,0.],[0.2,0.2,0.3]]}});
        let dusk = RegionLighting::from_region(&region);
        assert!((dusk.ambient.x - 0.21404114).abs() < 1e-6);
        region["region_id"] = json!("elwynn");
        let elwynn = RegionLighting::from_region(&region);
        assert_eq!(elwynn.ambient, Vec3::new(0.56, 0.60, 0.65));
    }
}
