//! The menu selects a run; gameplay receives these identities through Config.
use survivors_core::{ClassId, Config, RegionId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunSelection {
    pub class_id: ClassId,
    pub region_id: RegionId,
    pub seed: u64,
}
impl Default for RunSelection {
    fn default() -> Self {
        Self {
            class_id: ClassId::Mage,
            region_id: RegionId::Elwynn,
            seed: 42,
        }
    }
}
impl RunSelection {
    pub fn config(self, terrain: &Config) -> Config {
        let mut config = Config::for_content(self.class_id, self.region_id);
        config.arena_half_size = terrain.arena_half_size;
        config.battlefield_radius = terrain.battlefield_radius;
        config.start_position = terrain.start_position;
        config.obstacles = terrain.obstacles.clone();
        config.ground_triangles = terrain.ground_triangles.clone();
        config.body_geometry = terrain.body_geometry.clone();
        config.hero_speed = terrain.hero_speed;
        config
    }
}
pub fn class_name(id: ClassId) -> &'static str {
    survivors_i18n::content_name(survivors_i18n::ContentKind::Class, id.key())
}
pub fn region_name(id: RegionId) -> &'static str {
    survivors_i18n::content_name(survivors_i18n::ContentKind::Region, id.key())
}
pub fn native_region(id: RegionId) -> crate::assets::content::native_region::RegionIdentity {
    crate::assets::content::native_region::RegionIdentity::from_key(id.key())
        .expect("core and native region identities must agree")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_content_replaces_rules_while_retaining_loaded_terrain() {
        let terrain = Config {
            start_position: survivors_core::Vec2::new(4., -7.),
            arena_half_size: 130.,
            ..Config::default()
        };
        for class_id in ClassId::ALL {
            for region_id in RegionId::ALL {
                let selection = RunSelection {
                    class_id,
                    region_id,
                    seed: 123,
                };
                let config = selection.config(&terrain);
                let expected = Config::for_content(class_id, region_id);
                assert_eq!(config.class_id, class_id);
                assert_eq!(config.region_id, region_id);
                assert_eq!(config.start_position, terrain.start_position);
                assert_eq!(config.arena_half_size, terrain.arena_half_size);
                assert_eq!(config.hero_hp, expected.hero_hp);
                assert_eq!(config.enemy_types, expected.enemy_types);
                assert_eq!(config.bosses, expected.bosses);
            }
        }
    }
}
