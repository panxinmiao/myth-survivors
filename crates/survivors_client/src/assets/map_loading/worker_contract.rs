//! Shared request contract, kept CPU-only so source/region/cache boundaries can
//! be tested without a browser, installed MPQs or GPU resources.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use survivors_core::RegionId;

pub(crate) fn request(
    data: &str,
    source: &str,
    region: RegionId,
    audio: bool,
    cached_manifest: Option<&Value>,
) -> Value {
    let mut request =
        json!({"kind":"map","data":data,"source":source,"region":region.raw(),"audio":audio});
    if let Some(manifest) = cached_manifest {
        request["cached_manifest"] = manifest.clone();
    }
    request
}
pub(crate) fn cached_manifest<'a>(
    request: &'a Value,
    source: &str,
    region: RegionId,
) -> Result<Option<&'a Value>> {
    ensure!(
        request["source"].as_str() == Some(source),
        "Resource bundle changed while loading; reload the page before retrying"
    );
    let Some(manifest) = request.get("cached_manifest") else {
        return Ok(None);
    };
    let expected = crate::assets::content_selection::native_region(region).key();
    ensure!(
        manifest["region"]["loaded"] == true
            && manifest["region"]["region_id"].as_str() == Some(expected),
        "Cached map metadata does not match the requested region"
    );
    manifest["models"]
        .as_object()
        .context("Cached map actor metadata missing")?;
    Ok(Some(manifest))
}
pub(crate) fn accepts_payload(cached: bool, kind: &str) -> bool {
    !cached || (kind != "model" && !kind.starts_with("package_"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manifest() -> Value {
        json!({"region":{"loaded":true,"region_id":crate::assets::content_selection::native_region(RegionId::Elwynn).key(),"effect_doodads":[]},"models":{},"native_loading":{"retained":true}})
    }
    #[test]
    fn cached_map_requests_only_metadata_and_fresh_fx_audio() {
        let metadata = manifest();
        let req = request(
            "https://localhost/data",
            "bundle",
            RegionId::Elwynn,
            true,
            Some(&metadata),
        );
        assert_eq!(
            cached_manifest(&req, "bundle", RegionId::Elwynn).unwrap(),
            Some(&metadata)
        );
        assert!(req["audio"].as_bool().unwrap());
        assert!(req.get("models").is_none());
        assert!(req.get("ground").is_none());
        for kind in [
            "identity",
            "raw_batch",
            "audio",
            "effects_header",
            "effects_texture",
            "effects_model",
            "done",
        ] {
            assert!(accepts_payload(true, kind));
        }
        for kind in [
            "model",
            "package_header",
            "package_ground",
            "package_bins",
            "package_gameplay",
            "package_camera",
            "package_terrain",
            "package_atmosphere",
        ] {
            assert!(!accepts_payload(true, kind));
        }
    }
    #[test]
    fn changed_bundle_wrong_region_and_incomplete_metadata_are_rejected() {
        let mut req = request("data", "old", RegionId::Elwynn, false, Some(&manifest()));
        assert!(cached_manifest(&req, "new", RegionId::Elwynn).is_err());
        assert!(cached_manifest(&req, "old", RegionId::Duskwood).is_err());
        req["cached_manifest"]["region"]["loaded"] = json!(false);
        assert!(cached_manifest(&req, "old", RegionId::Elwynn).is_err());
        let cold = request("data", "bundle", RegionId::Elwynn, false, None);
        assert!(cached_manifest(&cold, "bundle", RegionId::Elwynn)
            .unwrap()
            .is_none());
        assert!(accepts_payload(false, "model"));
    }
}
