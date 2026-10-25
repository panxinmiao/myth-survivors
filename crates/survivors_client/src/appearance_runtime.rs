//! One serial source-conversion worker. Core owns equipment; this owns cache work.
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
};
use survivors_core::GearId;
use wow_import::{export_mage_appearance, MageAppearanceExport, MageAppearanceRequest};

pub struct AppearanceReady {
    pub display_ids: [u32; 9],
    pub world: MageAppearanceExport,
    pub preview: MageAppearanceExport,
}

struct Reply {
    display_ids: [u32; 9],
    result: Result<AppearanceReady, String>,
}

pub struct AppearanceRuntime {
    requests: Sender<[u32; 9]>,
    replies: Receiver<Reply>,
    desired: Option<[u32; 9]>,
    error: Option<String>,
    requested: u64,
    completed: u64,
    discarded: u64,
}

impl AppearanceRuntime {
    pub fn new(data: PathBuf, cache: PathBuf) -> Self {
        let (requests, work) = mpsc::channel::<[u32; 9]>();
        let (done, replies) = mpsc::channel::<Reply>();
        std::thread::Builder::new()
            .name("myth-wardrobe".into())
            .spawn(move || {
                while let Ok(mut display_ids) = work.recv() {
                    // Collapse changes made during a previous conversion. A single
                    // worker writes cache files; never spawn per frame/equip click.
                    while let Ok(newer) = work.try_recv() {
                        display_ids = newer;
                    }
                    let result = (|| -> anyhow::Result<AppearanceReady> {
                        let world = export_mage_appearance(
                            &data,
                            &cache,
                            MageAppearanceRequest {
                                display_ids,
                                weapon_sheathed: true,
                            },
                        )?;
                        let preview = export_mage_appearance(
                            &data,
                            &cache,
                            MageAppearanceRequest {
                                display_ids,
                                weapon_sheathed: false,
                            },
                        )?;
                        Ok(AppearanceReady {
                            display_ids,
                            world,
                            preview,
                        })
                    })()
                    .map_err(|error| format!("Equipped character appearance: {error:#}"));
                    if done
                        .send(Reply {
                            display_ids,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .expect("starting wardrobe worker");
        Self {
            requests,
            replies,
            desired: None,
            error: None,
            requested: 0,
            completed: 0,
            discarded: 0,
        }
    }
    /// Safe to call every frame. A failed request is not retried until equipment
    /// changes, so unavailable source art never creates a busy retry loop.
    pub fn request(&mut self, equipped: &[Option<GearId>; 9]) {
        let displays = equipped.map(|id| id.map_or(0, |id| id.definition().display_id));
        if self.desired == Some(displays) {
            return;
        }
        self.desired = Some(displays);
        self.error = None;
        self.requested += 1;
        if self.requests.send(displays).is_err() {
            self.error = Some("Character appearance worker stopped".into());
            eprintln!("{}", self.error.as_deref().unwrap());
        }
    }
    /// The caller queues both returned prefabs and retains old actors until
    /// their asset handles resolve. Superseded requests never reach the view.
    pub fn poll(&mut self) -> Option<AppearanceReady> {
        let mut ready = None;
        while let Ok(reply) = self.replies.try_recv() {
            if self.desired != Some(reply.display_ids) {
                self.discarded += 1;
                continue;
            }
            match reply.result {
                Ok(value) => {
                    self.completed += 1;
                    self.error = None;
                    ready = Some(value);
                }
                Err(error) => {
                    eprintln!("{error}");
                    self.error = Some(error);
                }
            }
        }
        ready
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({
            "desired":self.desired,"requested":self.requested,"completed":self.completed,
            "discarded":self.discarded,"error":self.error,
        })
    }
}
