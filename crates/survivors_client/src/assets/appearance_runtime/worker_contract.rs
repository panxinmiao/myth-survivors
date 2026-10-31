//! Pure JSON identity contract, shared by Worker sender/receiver and native tests.
use crate::assets::content::CharacterAppearanceCacheKey;
use anyhow::{ensure, Context, Result};
use menilla_assets::{CharacterAppearanceRequest, NativeAppearance};
use serde::Deserialize;
use serde_json::{json, Value};
use survivors_core::ClassId;

const SCHEMA: u8 = 2;

pub(crate) fn request(
    data: &str,
    fingerprint: &str,
    class_id: ClassId,
    appearance: CharacterAppearanceRequest,
) -> Value {
    json!({"kind":"appearance","appearance_schema":SCHEMA,"data":data,"source_fingerprint":fingerprint,"class":class_id.raw(),"appearance":appearance})
}

pub(crate) fn parse_request(
    value: &Value,
    fingerprint: &str,
) -> Result<(ClassId, CharacterAppearanceRequest)> {
    #[derive(Deserialize)]
    struct Request {
        appearance_schema: u8,
        class: u8,
        source_fingerprint: String,
        appearance: CharacterAppearanceRequest,
    }
    let request: Request = serde_json::from_value(value.clone())?;
    ensure!(
        value["kind"] == "appearance" && request.appearance_schema == SCHEMA,
        "Unsupported appearance Worker schema"
    );
    ensure!(
        request.source_fingerprint == fingerprint,
        "Resource bundle changed before appearance decode; reload the page"
    );
    let class = ClassId::from_raw(request.class).context("invalid appearance class")?;
    Ok((class, request.appearance))
}

pub(crate) fn header(
    fingerprint: &str,
    class_id: ClassId,
    request: CharacterAppearanceRequest,
    world: &NativeAppearance,
    preview: &NativeAppearance,
) -> Value {
    json!({"appearance_schema":SCHEMA,"source_fingerprint":fingerprint,"class":class_id.raw(),"request":request,
        "world_key":world.key,"preview_key":preview.key,"world":world.model,"preview":preview.model})
}

pub(crate) fn validate_header(
    value: &Value,
    fingerprint: &str,
    class_id: ClassId,
    request: CharacterAppearanceRequest,
) -> Result<()> {
    ensure!(
        value["appearance_schema"] == SCHEMA
            && value["source_fingerprint"] == fingerprint
            && value["class"] == class_id.raw(),
        "Appearance reply source/class/schema differs from request"
    );
    let actual: CharacterAppearanceRequest = serde_json::from_value(value["request"].clone())?;
    ensure!(
        actual == request,
        "Appearance reply identity differs from request"
    );
    for (role, look) in [
        ("world", request),
        (
            "preview",
            CharacterAppearanceRequest {
                weapon_sheathed: false,
                ..request
            },
        ),
    ] {
        let expected =
            CharacterAppearanceCacheKey::new(fingerprint, class_id.raw(), look).asset_key();
        ensure!(
            value[format!("{role}_key")] == expected,
            "Appearance {role} cache key differs from complete request identity"
        );
        ensure!(
            value[role]["asset_key"] == expected && value[role]["source_snapshot"] == fingerprint,
            "Appearance {role} model belongs to a different asset/source"
        );
        let model_request: CharacterAppearanceRequest =
            serde_json::from_value(value[role]["appearance_request"].clone())?;
        ensure!(
            model_request == look,
            "Appearance {role} model identity differs from request"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn look() -> CharacterAppearanceRequest {
        CharacterAppearanceRequest {
            race_id: 8,
            sex: 0,
            skin: 3,
            face: 2,
            hair_style: 4,
            hair_color: 6,
            facial_hair: 1,
            display_ids: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            weapon_sheathed: true,
            show_helmet: false,
        }
    }
    fn model(request: CharacterAppearanceRequest) -> NativeAppearance {
        let key = CharacterAppearanceCacheKey::new("bundle", 8, request).asset_key();
        let metadata =
            json!({"asset_key":key,"source_snapshot":"bundle","appearance_request":request});
        NativeAppearance {
            key,
            model: metadata.clone(),
            decoded: std::sync::Arc::new(menilla_assets::DecodedModel {
                meshes: vec![],
                textures: Default::default(),
                bones: vec![],
                clips: vec![],
                source_rig: None,
                source_info: None,
                metadata,
            }),
        }
    }
    #[test]
    fn complete_identity_round_trips_and_missing_legacy_fields_cannot_default() {
        let r = request(
            "https://example.invalid/data",
            "bundle",
            ClassId::Mage,
            look(),
        );
        let wire = serde_json::to_string(&r).unwrap();
        let copied: Value = serde_json::from_str(&wire).unwrap();
        assert_eq!(
            parse_request(&copied, "bundle").unwrap(),
            (ClassId::Mage, look())
        );
        assert!(parse_request(&copied, "changed").is_err());
        let mut bad = copied.clone();
        bad["class"] = 264.into();
        assert!(parse_request(&bad, "bundle").is_err());
        bad = copied.clone();
        bad["appearance_schema"] = (SCHEMA + 1).into();
        assert!(parse_request(&bad, "bundle").is_err());
        for field in [
            "race_id",
            "sex",
            "skin",
            "face",
            "hair_style",
            "hair_color",
            "facial_hair",
            "display_ids",
            "weapon_sheathed",
            "show_helmet",
        ] {
            bad = copied.clone();
            bad["appearance"].as_object_mut().unwrap().remove(field);
            assert!(
                parse_request(&bad, "bundle").is_err(),
                "missing {field} must not become the legacy body"
            );
        }
    }
    #[test]
    fn reply_must_echo_full_identity_and_both_source_bound_asset_keys() {
        let world = model(look());
        let preview = model(CharacterAppearanceRequest {
            weapon_sheathed: false,
            ..look()
        });
        let h = header("bundle", ClassId::Mage, look(), &world, &preview);
        validate_header(&h, "bundle", ClassId::Mage, look()).unwrap();
        for field in [
            "race_id",
            "sex",
            "skin",
            "face",
            "hair_style",
            "hair_color",
            "facial_hair",
        ] {
            let mut bad = h.clone();
            bad["request"][field] = 255.into();
            assert!(validate_header(&bad, "bundle", ClassId::Mage, look()).is_err());
        }
        assert!(validate_header(&h, "another-source", ClassId::Mage, look()).is_err());
        assert!(validate_header(&h, "bundle", ClassId::Warrior, look()).is_err());
        let mut bad = h.clone();
        bad["preview_key"] = world.key.into();
        assert!(validate_header(&bad, "bundle", ClassId::Mage, look()).is_err());
        let mut bad = h.clone();
        bad["world"]["appearance_request"]["face"] = 0.into();
        assert!(validate_header(&bad, "bundle", ClassId::Mage, look()).is_err());
    }
}
