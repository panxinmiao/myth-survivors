//! Main-thread portion of a browser map transaction. Worker decoding never
//! touches GPU handles. Publish one model at a time and yield between stages,
//! retaining the old menu scene until the entire new scene is ready.
use super::*;
use map_lifecycle::PreparedMapViews;

const FRAME_BUDGET_MS: f64 = 4.0;

pub(super) struct MapPublication {
    pub prepared: map_loading::PreparedMap,
    keys: Vec<String>,
    roles: Vec<String>,
    next: usize,
    portrait: Option<unit_portrait::UnitPortrait>,
    attachments: Option<wow_attachments::AttachmentLibrary>,
    forms: Option<unit_portrait::PlayerFormModels>,
}

impl MapPublication {
    pub fn new(prepared: map_loading::PreparedMap) -> Self {
        let keys = prepared.package.models.keys().cloned().collect();
        let roles = prepared.package.manifest["models"]
            .as_object()
            .map(|v| v.keys().cloned().collect())
            .unwrap_or_default();
        Self {
            prepared,
            keys,
            roles,
            next: 0,
            portrait: None,
            attachments: None,
            forms: None,
        }
    }

    pub fn progress(&self) -> wow_assets::RegionLoadProgress {
        wow_assets::RegionLoadProgress {
            stage: "region_publish",
            completed: self.next,
            total: self.keys.len() + self.roles.len() + 2,
        }
    }

    /// The budget is cooperative: a single model or WebGPU allocation cannot
    /// be preempted. It bounds batches, not the worst-case size of one asset.
    pub fn advance(&mut self, engine: &Engine) -> Result<bool, String> {
        let started = Instant::now();
        let package = &self.prepared.package;
        let total = self.keys.len() + self.roles.len() + 2;
        while self.next < total {
            if self.next < self.keys.len() {
                let _timing = crate::presentation::loading_metrics::Stage::new(
                    "prefab",
                    &self.keys[self.next],
                );
                package
                    .prefab_lease(&engine.assets, &self.keys[self.next])
                    .map_err(|e| e.to_string())?;
            } else if self.next == self.keys.len() {
                let _timing =
                    crate::presentation::loading_metrics::Stage::new("portrait_scene", "");
                self.portrait =
                    Some(unit_portrait::UnitPortrait::empty(engine).map_err(|e| e.to_string())?);
                self.attachments = Some(wow_attachments::AttachmentLibrary::empty());
            } else if self.next < total - 1 {
                let role = &self.roles[self.next - self.keys.len() - 1];
                let _timing = crate::presentation::loading_metrics::Stage::new("actor_views", role);
                self.portrait
                    .as_mut()
                    .expect("portrait stage")
                    .prepare_model(engine, package, role)
                    .map_err(|e| e.to_string())?;
                self.attachments
                    .as_mut()
                    .expect("attachment stage")
                    .prepare_model(&package.source, role, &package.manifest["models"][role])
                    .map_err(|e| e.to_string())?;
            } else {
                let _timing = crate::presentation::loading_metrics::Stage::new("player_forms", "");
                self.forms = Some(
                    unit_portrait::UnitPortrait::prepare_player_forms(engine, package)
                        .map_err(|e| e.to_string())?,
                );
            }
            self.next += 1;
            if started.elapsed().as_secs_f64() * 1000. >= FRAME_BUDGET_MS {
                break;
            }
        }
        Ok(self.next == total)
    }

    pub fn take_views(&mut self) -> PreparedMapViews {
        PreparedMapViews {
            portrait: self.portrait.take().expect("finished portrait preparation"),
            attachments: self.attachments.take().expect("finished attachments"),
            forms: self.forms.take().expect("finished player forms"),
        }
    }
}
