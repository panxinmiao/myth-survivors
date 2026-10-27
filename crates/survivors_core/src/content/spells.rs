//! Common source spell schema, independent of any one class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpellBehavior {
    Chain,
    Totem,
    Projectile,
    RepeatedTargets,
    SelfArea,
    GroundArea,
    Cone,
    Barrier,
    Polymorph,
    Melee,
    TargetDot,
    Execute,
    Buff,
    Reactive,
}
#[derive(Clone, Copy, Debug)]
pub struct SpellDefinition {
    pub key: &'static str,
    pub name_zh: &'static str,
    pub icon: &'static str,
    pub spell_id: u32,
    pub damage: f32,
    pub cooldown: f32,
    pub range: f32,
    pub radius: f32,
    pub targets: u32,
    pub duration: f32,
    pub ticks: u32,
    pub speed: f32,
    pub status: u32,
    pub status_amount: f32,
    pub status_duration: f32,
    pub behavior: SpellBehavior,
    pub upgrade_tags: &'static [u8],
}
