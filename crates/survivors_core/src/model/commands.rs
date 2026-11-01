//! Renderer-free public domain contract.
use crate::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    LearnTalent {
        index: usize,
    },
    UnlearnTalent {
        index: usize,
    },
    ResetTalents,
    ContinueEndless,
    SelectTalentLoadout {
        index: u8,
    },
    EquipGear {
        id: GearId,
    },
    UnequipGear {
        slot: usize,
    },
    ReturnToMenu,
    Start,
    /// Legacy world-space movement, retaining the original analog speed behavior.
    Move(Vec2),
    /// Local movement and independent authoritative facing, as in pinned benilla.
    Locomotion(MovementInput),
    /// Actual source pitch input; the authoritative mover owns its swim latch.
    SwimControl(menilla_movement::swim::Control),
    /// Cancel an unconsumed host mouse-pitch handoff without changing held movement.
    CancelPitchHandoff,
    /// A press edge, consumed once on the next fixed step; not a held auto-hop.
    Jump,
    ChooseEquipment {
        index: usize,
        revision: u64,
    },
    RerollEquipment {
        revision: u64,
    },
    SkipEquipment {
        revision: u64,
    },
    SkipUpgrade {
        offer_revision: u64,
    },
    ChooseUpgrade {
        index: usize,
        offer_revision: u64,
    },
    RerollUpgrade {
        offer_revision: u64,
    },
    TogglePause,
    Restart,
}

/// Net local controls. Positive axes mean forward, right strafe, and left turn.
/// Nonzero finite axes become signs, matching the source's digital movement flags.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovementInput {
    pub forward: f32,
    pub strafe: f32,
    pub turn: f32,
    /// Optional absolute yaw in radians, applied once on command receipt. Yaw 0
    /// faces -Z; positive yaw turns left. Clients set turn=0 during mouse steering.
    pub facing: Option<f32>,
    pub walking: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LocomotionSnapshot {
    /// False for world-space analog Move commands (for scripted drivers).
    pub active: bool,
    pub facing: f32,
    pub forward: f32,
    pub strafe: f32,
    pub turn: f32,
    pub walking: bool,
    /// Held keyboard turn or explicit mouse facing, for presentation body chase.
    pub turning: bool,
    /// Achieved world-space displacement / fixed step, including collisions.
    pub velocity: Vec2,
    pub speed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    WrongPhase,
    InvalidMovement,
    AlreadyAirborne,
    InvalidChoice,
    StaleOffer,
    NoRerolls,
    SkipLocked,
}
impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for CommandError {}
