//! Renderer-free public domain contract.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Menu,
    Playing,
    LevelUp,
    EquipmentChoice,
    Paused,
    Won,
    Lost,
}
