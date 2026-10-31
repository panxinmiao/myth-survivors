//! Native model-owned emitters are cold-decoded in the same asset job as their
//! model. Only definitions, textures and child geometry cross the Worker edge.
use anyhow::{ensure, Context, Result};
use menilla_assets::wire;
use menilla_world::effects::native::{NativeEffectAssets, NATIVE_EFFECT_ASSETS_VERSION};
use std::sync::Arc;

const MAX_PART: usize = 256 * 1024;
// total, offset, and slice length are fixint u64 values in the wire codec.
const FRAGMENT: usize = MAX_PART - 3 * 8;

pub(super) struct Part {
    encoded: Arc<Vec<u8>>,
    offset: usize,
    end: usize,
}
pub(super) fn parts(assets: &NativeEffectAssets) -> Result<Vec<Part>> {
    assets.validate_transport()?;
    let encoded = Arc::new(wire::encode(assets)?);
    Ok((0..encoded.len())
        .step_by(FRAGMENT)
        .map(|offset| Part {
            end: (offset + FRAGMENT).min(encoded.len()),
            encoded: encoded.clone(),
            offset,
        })
        .collect())
}
impl Part {
    pub(super) fn encode(self, kind: &'static str) -> Result<(&'static str, String, Vec<u8>)> {
        Ok((
            kind,
            self.offset.to_string(),
            wire::encode(&(
                self.encoded.len(),
                self.offset,
                &self.encoded[self.offset..self.end],
            ))?,
        ))
    }
}

#[derive(Default)]
pub(super) struct Receiver {
    total: Option<usize>,
    bytes: Vec<u8>,
    assets: Option<Arc<NativeEffectAssets>>,
}
impl Receiver {
    pub(super) fn receive(&mut self, bytes: &[u8]) -> Result<()> {
        ensure!(self.assets.is_none(), "Duplicate native effect assets");
        ensure!(
            bytes.len() <= MAX_PART,
            "Native effects fragment exceeds transfer budget"
        );
        let (total, offset, data): (usize, usize, Vec<u8>) = wire::decode(bytes)?;
        ensure!(
            total > 0 && total <= wire::MAX_PAYLOAD && !data.is_empty(),
            "Invalid native effect assets byte count"
        );
        if self.total.is_none() {
            ensure!(offset == 0, "First native effect assets fragment missing");
            self.total = Some(total);
            self.bytes = Vec::with_capacity(total);
        }
        ensure!(
            self.total == Some(total)
                && offset == self.bytes.len()
                && offset
                    .checked_add(data.len())
                    .is_some_and(|end| end <= total),
            "Native effect assets fragment is duplicate, out of order or too large"
        );
        self.bytes.extend_from_slice(&data);
        if self.bytes.len() == total {
            let assets: NativeEffectAssets = wire::decode(&self.bytes)?;
            ensure!(
                assets.version == NATIVE_EFFECT_ASSETS_VERSION,
                "Native effect assets version mismatch"
            );
            assets.validate_transport()?;
            self.assets = Some(Arc::new(assets));
            self.bytes.clear();
        }
        Ok(())
    }
    pub(super) fn finish(self) -> Result<Arc<NativeEffectAssets>> {
        self.assets
            .context("Native effect assets missing or incomplete")
    }
}
