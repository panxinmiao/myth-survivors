//! Complete identity shared by appearance CPU and GPU publication caches.
use menilla_assets::CharacterAppearanceRequest;
use sha2::{Digest, Sha256};

/// Explicit inputs make omissions visible when adding another appearance knob.
/// Source identity binds DBCs/assets, class binds the cosmetic starter outfit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterAppearanceCacheKey {
    pub source_fingerprint: String,
    pub class_id: u8,
    pub request: CharacterAppearanceRequest,
}

impl CharacterAppearanceCacheKey {
    pub fn new(
        source_fingerprint: &str,
        class_id: u8,
        request: CharacterAppearanceRequest,
    ) -> Self {
        Self {
            source_fingerprint: source_fingerprint.to_owned(),
            class_id,
            request,
        }
    }

    /// Stable explicit encoding; never Rust's process-specific Hash output.
    pub fn asset_key(&self) -> String {
        let mut digest = Sha256::new();
        digest.update(b"myth-character-appearance-v4-full-identity");
        digest.update((self.source_fingerprint.len() as u64).to_le_bytes());
        digest.update(self.source_fingerprint.as_bytes());
        let r = self.request;
        digest.update([
            self.class_id,
            r.race_id,
            r.sex,
            r.skin,
            r.face,
            r.hair_style,
            r.hair_color,
            r.facial_hair,
        ]);
        for display in r.display_ids {
            digest.update(display.to_le_bytes());
        }
        digest.update([u8::from(r.weapon_sheathed), u8::from(r.show_helmet)]);
        format!(
            "character-{}-r{}-s{}-{:x}",
            self.class_id,
            r.race_id,
            r.sex,
            digest.finalize()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_appearance_and_source_input_separates_cpu_and_gpu_identity() {
        let request = menilla_assets::CharacterAppearanceRequest {
            race_id: 1,
            sex: 1,
            skin: 0,
            face: 0,
            hair_style: 0,
            hair_color: 0,
            facial_hair: 0,
            display_ids: [0; 10],
            weapon_sheathed: true,
            show_helmet: true,
        };
        let original = CharacterAppearanceCacheKey::new("bundle-a", 8, request);
        let baseline = original.asset_key();
        let mut variants = Vec::new();
        let mut next = original.clone();
        next.source_fingerprint = "bundle-b".into();
        variants.push(next);
        let mut next = original.clone();
        next.class_id = 1;
        variants.push(next);
        for field in 0..7 {
            let mut next = original.clone();
            match field {
                0 => next.request.race_id = 2,
                1 => next.request.sex = 0,
                2 => next.request.skin = 1,
                3 => next.request.face = 1,
                4 => next.request.hair_style = 1,
                5 => next.request.hair_color = 1,
                _ => next.request.facial_hair = 1,
            }
            variants.push(next);
        }
        for slot in 0..10 {
            let mut next = original.clone();
            next.request.display_ids[slot] = 563;
            variants.push(next);
        }
        let mut next = original.clone();
        next.request.weapon_sheathed = false;
        variants.push(next);
        let mut next = original.clone();
        next.request.show_helmet = false;
        variants.push(next);
        let keys: std::collections::BTreeSet<_> = variants.iter().map(|v| v.asset_key()).collect();
        assert_eq!(keys.len(), variants.len());
        assert!(!keys.contains(&baseline));
        assert_eq!(baseline, original.clone().asset_key());
    }
}
