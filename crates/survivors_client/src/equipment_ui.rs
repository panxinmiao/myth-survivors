//! Snapshot-only jewelry inventory and original-style three-card loot selection.
//! Returns an intent; the caller dispatches it once after egui layout completes.
use benilla_formats::Chain;
use myth::egui::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::{collections::BTreeMap, error::Error, path::Path};
use survivors_core::{
    Command, EquipmentChoice, EquippedJewelry, JewelryEffect, JewelryId, JewelryKind, Phase,
    Snapshot,
};

use crate::survivors_ui::choice_motion::{self, Action as ChoiceAction, ChoiceMotion};

pub struct EquipmentUi {
    motion: ChoiceMotion,
    icons: BTreeMap<JewelryId, egui::TextureHandle>,
    input_frame: u64,
    pub(crate) armory: crate::armory_ui::ArmoryUi,
}
impl EquipmentUi {
    #[cfg(test)]
    pub fn empty() -> Self {
        Self {
            icons: BTreeMap::new(),
            input_frame: u64::MAX,
            motion: ChoiceMotion::default(),
            armory: crate::armory_ui::ArmoryUi::empty(),
        }
    }
    pub fn armory_open(&self) -> bool {
        self.armory.is_open()
    }
    pub fn new(ctx: &egui::Context, data: &Path) -> Result<Self, Box<dyn Error>> {
        let chain = Chain::open(data)?;
        let mut icons = BTreeMap::new();
        for id in JewelryId::ALL {
            let name = id.definition().icon;
            let bytes = chain.read(&format!("Interface\\Icons\\{name}.blp"))?;
            let decoded = benilla_blp::decode(&bytes)?;
            let mip = decoded.mips.first().ok_or("empty equipment icon")?;
            icons.insert(
                id,
                ctx.load_texture(
                    format!("jewelry:{name}"),
                    egui::ColorImage::from_rgba_unmultiplied(
                        [mip.width as usize, mip.height as usize],
                        &mip.rgba,
                    ),
                    egui::TextureOptions::LINEAR,
                ),
            );
        }
        Ok(Self {
            icons,
            input_frame: u64::MAX,
            motion: ChoiceMotion::default(),
            armory: crate::armory_ui::ArmoryUi::new(ctx, data)?,
        })
    }
    pub fn draw(&mut self, ui: &mut egui::Ui, state: &Snapshot) -> crate::ui::Intent {
        let mut intent = crate::ui::Intent::default();
        if state.phase != Phase::EquipmentChoice {
            self.motion.reset();
        }
        if state.phase == Phase::Menu || self.armory.is_open() {
            return self.armory.draw(ui, state);
        }
        let screen = ui.ctx().content_rect();
        let s = (screen.width() / 1600.0)
            .min(screen.height() / 900.0)
            .clamp(0.45, 1.8);
        if let Some(offer) = &state.equipment.offer {
            if state.phase != Phase::EquipmentChoice {
                return intent;
            }
            // The reference's compact-window reward modal fills about 60% of
            // the viewport height with cards. Keep HUD scaling independent.
            let s = equipment_modal_scale(screen, offer.choices.len());
            let now = ui.input(|i| i.time);
            self.motion.sync(state.run_id, offer.revision, now);
            self.motion.animate(ui.ctx(), offer.choices.len(), now);
            let p = ui.painter();
            p.rect_filled(screen, 0.0, Color32::from_black_alpha(222));
            let center = screen.center() - Vec2::new(0., 12. * s);
            rays(p, screen, Pos2::new(center.x, center.y - 238.0 * s), now);
            let badge = Rect::from_center_size(
                Pos2::new(center.x, center.y - 293.0 * s),
                Vec2::new(92.0 * s, 23.0 * s),
            );
            p.rect_filled(badge, 3.0 * s, Color32::from_rgb(103, 211, 245));
            p.text(
                badge.center(),
                Align2::CENTER_CENTER,
                if offer.source == survivors_core::EquipmentSource::Guardian {
                    "守卫奖励"
                } else {
                    "战场宝箱"
                },
                FontId::proportional(15.0 * s),
                Color32::from_rgb(5, 23, 32),
            );
            p.text(
                Pos2::new(center.x + 2.0 * s, center.y - 237.0 * s),
                Align2::CENTER_CENTER,
                "宝藏！",
                FontId::proportional(65.0 * s),
                Color32::from_rgb(105, 66, 16),
            );
            p.text(
                Pos2::new(center.x, center.y - 240.0 * s),
                Align2::CENTER_CENTER,
                "宝藏！",
                FontId::proportional(65.0 * s),
                Color32::from_rgb(255, 222, 145),
            );
            p.text(
                Pos2::new(center.x, center.y - 193.0 * s),
                Align2::CENTER_CENTER,
                "选择一枚戒指、一件饰品或一条项链。",
                FontId::proportional(19.0 * s),
                Color32::from_rgb(185, 166, 122),
            );
            let width = 265.0 * s;
            let gap = 28.0 * s;
            let count = offer.choices.len();
            let cards = crate::survivors_ui::native_cards::row(
                Rect::from_min_size(
                    Pos2::new(screen.left(), center.y - 164.0 * s),
                    Vec2::new(screen.width(), 408.0 * s),
                ),
                Vec2::new(width, 408.0 * s),
                gap,
                count,
            );
            let input_ready = self.motion.input_ready(now);
            let card_input = self.motion.interact(ui, &cards, s, now, None);
            let mut choice_index = card_input.clicked;
            for (i, choice) in offer.choices.iter().enumerate() {
                let rect = cards[i];
                ui.interact(
                    rect,
                    egui::Id::new(("equipment-card", offer.revision, i)),
                    if !input_ready {
                        Sense::hover()
                    } else {
                        Sense::click()
                    },
                );
                let hovered = card_input.hovered == Some(i);
                let motion = self.motion.prepared_card(i);
                choice_motion::paint_card(
                    ui.painter(),
                    egui::Id::new(("equipment-motion", i)),
                    motion,
                    quality_color(choice.quality),
                    |p, base| self.card(p, choice, i, base, s, hovered),
                );
            }
            let frame = ui.ctx().cumulative_frame_nr();
            if input_ready && self.input_frame != frame {
                for (i, key) in [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3]
                    .into_iter()
                    .enumerate()
                {
                    if choice_index.is_none()
                        && i < count
                        && crate::survivors_ui::pressed(ui.ctx(), key)
                    {
                        choice_index = Some(i);
                    }
                }
            }
            if let Some(index) = choice_index {
                self.input_frame = frame;
                intent.command = Some(Command::ChooseEquipment {
                    index,
                    revision: offer.revision,
                });
            }
            let footer = Pos2::new(center.x - 204.0 * s, center.y + 283.0 * s);
            p.text(
                footer - Vec2::new(25.0 * s, 0.0),
                Align2::RIGHT_CENTER,
                "J E W E L R Y",
                FontId::proportional(14.0 * s),
                Color32::from_rgb(178, 161, 113),
            );
            for (slot, item) in ordered_items(state).into_iter().enumerate() {
                let r = Rect::from_center_size(
                    footer + Vec2::new(slot as f32 * 39.0 * s, 0.0),
                    Vec2::splat(33.0 * s),
                );
                p.rect_filled(r, 3.0 * s, Color32::from_rgb(5, 5, 4));
                p.rect_stroke(
                    r,
                    3.0 * s,
                    Stroke::new(s, Color32::from_rgb(109, 87, 40)),
                    egui::StrokeKind::Inside,
                );
                if let Some(item) = item {
                    self.icon(p, item.id, r.shrink(s));
                }
            }
            let can_reroll = state.rerolls_remaining > 0 || state.loot.gold >= state.reroll_cost;
            let reroll_rect = Rect::from_center_size(
                Pos2::new(center.x + 230.0 * s, center.y + 283.0 * s),
                Vec2::new(174.0 * s, 40.0 * s),
            );
            let reroll_text = if state.rerolls_remaining > 0 {
                format!("重抽 {}  R", state.rerolls_remaining)
            } else {
                format!("重抽 {} 金币  R", state.reroll_cost)
            };
            let reroll_response = loot_button(ui, reroll_rect, &reroll_text, s, can_reroll);
            let reroll_click = crate::survivors_ui::source_button_pressed(ui, &reroll_response);
            let reroll_key =
                self.input_frame != frame && crate::survivors_ui::pressed(ui.ctx(), egui::Key::R);
            if intent.command.is_none() && can_reroll && (reroll_click || reroll_key) {
                self.input_frame = frame;
                intent.command = Some(Command::RerollEquipment {
                    revision: offer.revision,
                });
            }
            if let Some(gold) = state.skip_gold {
                let r = Rect::from_center_size(
                    Pos2::new(center.x + 59.0 * s, center.y + 283.0 * s),
                    Vec2::new(138.0 * s, 40.0 * s),
                );
                if loot_button(ui, r, &format!("跳过 +{gold} 金币"), s, true).clicked()
                    && intent.command.is_none()
                {
                    self.input_frame = frame;
                    intent.command = Some(Command::SkipEquipment {
                        revision: offer.revision,
                    });
                }
            }
            if let Some(command) = intent.command.take() {
                let action = match command {
                    Command::ChooseEquipment { index, .. } => ChoiceAction::Choose(index),
                    Command::RerollEquipment { .. } => ChoiceAction::Reroll,
                    _ => ChoiceAction::Skip,
                };
                self.motion.request(action, command, now);
                ui.ctx().request_repaint();
            }
            intent.choice_acknowledgement = self.motion.acknowledgement(now);
            intent.command = self.motion.intent(now);
            intent.pointer_regions.push(screen);
            return intent;
        }
        // Original HUD: compact equipped-item icons immediately below the spell row.
        let rect = Rect::from_min_size(
            Pos2::new(screen.left() + 7.0 * s, screen.top() + 139.0 * s),
            Vec2::new(178.0 * s, 32.0 * s),
        );
        let p = ui.painter();
        for (slot, item) in ordered_items(state).into_iter().flatten().enumerate() {
            let r = Rect::from_min_size(
                rect.min + Vec2::new(slot as f32 * 35.0 * s, 0.0),
                Vec2::splat(31.0 * s),
            );
            p.rect_filled(r, 3.0 * s, Color32::from_rgb(15, 13, 10));
            p.rect_stroke(
                r,
                3.0 * s,
                Stroke::new(s, quality_color(item.quality)),
                egui::StrokeKind::Inside,
            );
            self.icon(p, item.id, r.shrink(s));
            ui.interact(r, egui::Id::new(("equipped-jewelry", slot)), Sense::hover())
                .on_hover_text(format!(
                    "{}  等级 {}\n{}",
                    item.id.definition().name_zh,
                    item.rank,
                    item_description(item)
                ));
        }
        intent.pointer_regions.push(rect);
        intent
    }
    pub fn motion_stats(&self, now: f64) -> serde_json::Value {
        self.motion.evidence(now)
    }
    fn icon(&self, p: &egui::Painter, id: JewelryId, r: Rect) {
        if let Some(icon) = self.icons.get(&id) {
            p.image(
                icon.id(),
                r,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }
    fn card(
        &self,
        p: &egui::Painter,
        c: &EquipmentChoice,
        index: usize,
        r: Rect,
        s: f32,
        hover: bool,
    ) {
        let color = quality_color(c.quality);
        let center = r.center().x;
        let top = Color32::from_rgb(
            (color.r() as f32 * 0.14) as u8,
            (color.g() as f32 * 0.14) as u8,
            (color.b() as f32 * 0.14) as u8,
        );
        p.rect_filled(r, 14.0 * s, top);
        let mut mesh = egui::Mesh::default();
        let inset = r.shrink(2.0 * s);
        mesh.colored_vertex(inset.left_top(), top);
        mesh.colored_vertex(inset.right_top(), top);
        mesh.colored_vertex(inset.left_bottom(), Color32::from_rgb(6, 5, 3));
        mesh.colored_vertex(inset.right_bottom(), Color32::from_rgb(6, 5, 3));
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 3, 2);
        p.add(mesh);
        p.rect_stroke(
            r,
            14.0 * s,
            Stroke::new(if hover { 3.0 * s } else { 1.7 * s }, color),
            egui::StrokeKind::Inside,
        );
        let number = r.min + Vec2::splat(25.0 * s);
        p.circle_filled(number, 13.0 * s, Color32::from_black_alpha(150));
        p.circle_stroke(number, 13.0 * s, Stroke::new(s, Color32::from_gray(64)));
        p.text(
            number,
            Align2::CENTER_CENTER,
            (index + 1).to_string(),
            FontId::proportional(18.0 * s),
            Color32::from_rgb(204, 187, 139),
        );
        let existing = c.previous.filter(|i| i.id == c.id);
        let badge = Rect::from_min_size(
            r.right_top() + Vec2::new(-61.0 * s, 12.0 * s),
            Vec2::new(48.0 * s, 21.0 * s),
        );
        p.rect_stroke(
            badge,
            2.0 * s,
            Stroke::new(s, color.gamma_multiply(0.7)),
            egui::StrokeKind::Inside,
        );
        p.text(
            badge.center(),
            Align2::CENTER_CENTER,
            if existing.is_some() {
                format!("等级 {}", c.result.rank)
            } else {
                kind_name(c.id.definition().kind).into()
            },
            FontId::proportional(12.0 * s),
            color,
        );
        let icon =
            Rect::from_center_size(Pos2::new(center, r.top() + 95.0 * s), Vec2::splat(84.0 * s));
        for n in (1..=12).rev() {
            p.circle_filled(
                icon.center(),
                (43.0 + n as f32 * 3.2) * s,
                Color32::from_rgba_unmultiplied(
                    color.r(),
                    color.g(),
                    color.b(),
                    if hover { 5 } else { 3 },
                ),
            );
        }
        self.icon(p, c.id, icon);
        p.rect_stroke(
            icon,
            5.0 * s,
            Stroke::new(2.0 * s, Color32::from_rgb(135, 151, 152)),
            egui::StrokeKind::Outside,
        );
        p.text(
            Pos2::new(center, r.top() + 158.0 * s),
            Align2::CENTER_CENTER,
            ["普通", "优秀", "精良", "史诗", "传说"][c.quality.min(4) as usize],
            FontId::proportional(15.0 * s),
            color,
        );
        let mut name = p.layout(
            c.id.definition().name_zh.into(),
            FontId::proportional(22.0 * s),
            color,
            r.width() - 24.0 * s,
        );
        if name.size().y > 30.0 * s {
            name = p.layout(
                c.id.definition().name_zh.into(),
                FontId::proportional(18.0 * s),
                color,
                r.width() - 24.0 * s,
            );
        }
        p.galley(
            Pos2::new(center, r.top() + 189.0 * s) - name.rect.center().to_vec2(),
            name,
            color,
        );
        p.text(
            Pos2::new(center, r.top() + 223.0 * s),
            Align2::CENTER_CENTER,
            kind_name(c.id.definition().kind),
            FontId::proportional(14.0 * s),
            Color32::from_rgb(185, 166, 122),
        );
        p.line_segment(
            [
                Pos2::new(r.left() + 22.0 * s, r.top() + 241.0 * s),
                Pos2::new(r.right() - 22.0 * s, r.top() + 241.0 * s),
            ],
            Stroke::new(s, Color32::from_white_alpha(13)),
        );
        let desc = choice_description(c);
        let body = Rect::from_min_max(
            Pos2::new(r.left() + 18.0 * s, r.top() + 251.0 * s),
            Pos2::new(r.right() - 18.0 * s, r.bottom() - 45.0 * s),
        );
        crate::survivors_ui::texts::paint_card_text(p, body, &desc, 16.0 * s, true);
        p.line_segment(
            [
                Pos2::new(r.left(), r.bottom() - 38.0 * s),
                Pos2::new(r.right(), r.bottom() - 38.0 * s),
            ],
            Stroke::new(s, Color32::from_white_alpha(15)),
        );
        let footer = if let Some(previous) = c.previous.filter(|i| i.id != c.id) {
            format!("替换 {}", previous.id.definition().name_zh)
        } else if existing.is_some() {
            format!("强化你佩戴的{}", kind_name(c.id.definition().kind))
        } else {
            format!("占用{}栏位", kind_name(c.id.definition().kind))
        };
        crate::survivors_ui::texts::paint_card_text(
            p,
            Rect::from_min_max(
                Pos2::new(r.left() + 12. * s, r.bottom() - 30. * s),
                Pos2::new(r.right() - 12. * s, r.bottom() - 5. * s),
            ),
            &footer,
            13. * s,
            false,
        );
    }
}
fn equipment_modal_scale(screen: Rect, choices: usize) -> f32 {
    let cards_width = choices as f32 * 265. + choices.saturating_sub(1) as f32 * 28.;
    (screen.width() / 1180.)
        .min(screen.height() / 675.)
        .min((screen.width() - 32.).max(1.) / cards_width.max(1.))
        .clamp(0.1, 1.6)
}
fn ordered_items(state: &Snapshot) -> [Option<EquippedJewelry>; 5] {
    let find = |kind, index| {
        state
            .equipment
            .items
            .iter()
            .copied()
            .filter(|i| i.id.definition().kind == kind)
            .nth(index)
    };
    [
        find(JewelryKind::Ring, 0),
        find(JewelryKind::Ring, 1),
        find(JewelryKind::Trinket, 0),
        find(JewelryKind::Trinket, 1),
        find(JewelryKind::Amulet, 0),
    ]
}
fn kind_name(kind: JewelryKind) -> &'static str {
    match kind {
        JewelryKind::Ring => "戒指",
        JewelryKind::Trinket => "饰品",
        JewelryKind::Amulet => "项链",
    }
}
fn rays(p: &egui::Painter, screen: Rect, center: Pos2, now: f64) {
    let radius = screen.width().hypot(screen.height());
    let rotation = choice_motion::rays_angle(now);
    p.ctx().request_repaint();
    for i in 0..28 {
        let angle = rotation + i as f32 * std::f32::consts::TAU / 28.0;
        let a = center + Vec2::angled(angle) * radius;
        let b = center + Vec2::angled(angle + 0.045) * radius;
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(center, Color32::from_rgba_unmultiplied(190, 154, 65, 18));
        mesh.colored_vertex(a, Color32::TRANSPARENT);
        mesh.colored_vertex(b, Color32::TRANSPARENT);
        mesh.add_triangle(0, 1, 2);
        p.add(mesh);
    }
}
fn choice_description(c: &EquipmentChoice) -> String {
    let Some(previous) = c.previous.filter(|p| p.id == c.id) else {
        return item_description(c.result);
    };
    let before = item_description(previous);
    let after = item_description(c.result);
    let lines: Vec<_> = before
        .lines()
        .zip(after.lines())
        .filter(|(a, b)| a != b)
        .map(|(a, b)| numeric_delta(a, b))
        .collect();
    if lines.is_empty() {
        after
    } else {
        lines.join("\n")
    }
}
/// Keep the localized sentence, replacing each changed value with its frozen delta.
fn numeric_delta(before: &str, after: &str) -> String {
    let spans = |s: &str| {
        let mut out = Vec::new();
        let mut start = None;
        for (i, ch) in s.char_indices() {
            if ch.is_ascii_digit() || matches!(ch, '+' | '-' | '.' | '%') {
                if start.is_none() {
                    start = Some(i);
                }
            } else if let Some(a) = start.take() {
                out.push(a..i);
            }
        }
        if let Some(a) = start {
            out.push(a..s.len());
        }
        out
    };
    let old = spans(before);
    let new = spans(after);
    if old.len() != new.len() {
        return after.into();
    }
    let mut out = String::new();
    let mut cursor = 0;
    for (a, b) in old.into_iter().zip(new) {
        out.push_str(&after[cursor..b.start]);
        if before[a.clone()] != after[b.clone()] {
            out.push_str(&before[a]);
            out.push_str(" » ");
        }
        out.push_str(&after[b.clone()]);
        cursor = b.end;
    }
    out.push_str(&after[cursor..]);
    out
}
fn quality_color(q: u8) -> Color32 {
    match q {
        0 => Color32::from_rgb(202, 202, 198),
        1 => Color32::from_rgb(30, 255, 0),
        2 => Color32::from_rgb(45, 144, 245),
        3 => Color32::from_rgb(174, 67, 230),
        _ => Color32::from_rgb(247, 145, 25),
    }
}
pub fn item_description(item: EquippedJewelry) -> String {
    use JewelryEffect::*;
    let v = item.value;
    match item.id.definition().effect {
        Damage => format!("+{:.0}% 伤害", v * 100.0),
        CooldownHaste => format!("-{:.0}% 冷却时间", (1.0 - 1.0 / (1.0 + v)) * 100.0),
        MaxHealth => format!("+{:.1}% 最大生命", v * 100.0),
        CritChance => format!("+{:.1}% 暴击几率", v * 100.0),
        CritDamage => format!("+{:.1}% 暴击伤害", v * 100.0),
        ReductionAndHealth => format!(
            "+{:.1}% 减伤\n+{:.1}% 最大生命",
            v.min(3.0 * item.id.definition().base_value) * 100.0,
            v * 400.0
        ),
        HealthAndReduction => format!(
            "+{:.1}% 最大生命\n+{:.1}% 减伤",
            v * 100.0,
            (v * 0.16).min(0.12) * 100.0
        ),
        Regeneration => format!("每秒恢复 {:.2} 生命", v),
        Area => format!("+{:.1}% 法术范围", v * 100.0),
        DoubleCast => format!("+{:.1}% 双重施法几率", v * 100.0),
        MovementSpeed => format!("+{:.1}% 移动速度", v * 100.0),
        PickupRange => format!("+{:.1}% 拾取范围", v * 100.0),
        Experience => format!("+{:.1}% 经验获取", v * 100.0),
        Gold => format!("+{:.1}% 金币获取", v * 100.0),
        Luck => format!("+{:.1}% 幸运", v * 100.0),
        HealOnKill => format!("击杀恢复 {:.2} 生命", v),
        Revivals => "获得复活机会（最多 2 次）".into(),
        BuffStrength => format!("+{:.1}% 增益效果强度", v * 100.0),
        Lifesteal => format!("造成伤害的 {:.2}% 转为生命", v * 100.0),
        DotHaste => format!("持续伤害触发加快 {:.1}%", v.min(0.4) * 100.0),
        Amulet => survivors_core::amulet_description(item).join("\n"),
    }
}

fn loot_button(ui: &egui::Ui, r: Rect, text: &str, s: f32, enabled: bool) -> egui::Response {
    let response = ui.interact(
        r,
        egui::Id::new(("loot-action", text)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    p.rect_filled(
        r,
        4.0 * s,
        Color32::from_rgb(
            if response.hovered() && enabled {
                65
            } else {
                40
            },
            12,
            9,
        ),
    );
    p.rect_stroke(
        r,
        4.0 * s,
        Stroke::new(s, Color32::from_rgb(170, 126, 44)),
        egui::StrokeKind::Inside,
    );
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(18.0 * s),
        if enabled {
            Color32::from_rgb(241, 207, 99)
        } else {
            Color32::from_gray(100)
        },
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armory_entry_remains_clickable_above_a_raised_full_screen_menu() {
        let ctx = egui::Context::default();
        let mut equipment = EquipmentUi::empty();
        let snapshot = survivors_core::Simulation::new(4).snapshot();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.));
        let canvas = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("test-menu-canvas"));
        let mut frame = |events| {
            let mut entry = None;
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |root| {
                    egui::Area::new(canvas.id)
                        .order(canvas.order)
                        .fixed_pos(screen.min)
                        .show(&ctx, |ui| {
                            ui.set_min_size(screen.size());
                            ui.interact(
                                screen,
                                egui::Id::new("test-menu-background"),
                                Sense::click(),
                            );
                        });
                    let intent = equipment.draw(root, &snapshot);
                    entry = intent.pointer_regions.first().copied();
                },
            );
            entry.unwrap()
        };
        frame(vec![]);
        // A click elsewhere in the main menu raises its Area. The armory entry
        // must reclaim its own hit layer instead of becoming visually present
        // but unreachable beneath the transparent full-screen canvas.
        ctx.move_to_top(canvas);
        frame(vec![]);
        // Area's initial sizing pass is constrained using its default 400px
        // height; use the final visible button rect, not that temporary rect.
        let entry = frame(vec![]);
        let point = entry.center();
        assert_eq!(
            ctx.layer_id_at(point),
            Some(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("armory-entry")
            ))
        );
        frame(vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            frame(vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert!(equipment.armory_open());
    }

    #[test]
    fn reference_reward_modal_fills_compact_view_without_losing_controls() {
        for (w, h) in [(960., 540.), (1316., 756.), (1600., 900.), (2560., 1440.)] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            for count in [3, 4] {
                let s = equipment_modal_scale(screen, count);
                let center = screen.center() - Vec2::new(0., 12. * s);
                let width = (count as f32 * 265. + count.saturating_sub(1) as f32 * 28.) * s;
                let cards = Rect::from_min_size(
                    Pos2::new(center.x - width * 0.5, center.y - 164. * s),
                    Vec2::new(width, 408. * s),
                );
                assert!(screen.contains_rect(cards));
                assert!(center.y - 304.5 * s >= screen.top());
                assert!(center.y + 303. * s <= screen.bottom());
                if w == 1316. && count == 3 {
                    assert!((265. * s - 296.).abs() < 2.);
                    assert!((408. * s - 456.).abs() < 2.);
                }
            }
        }
    }

    #[test]
    fn every_jewelry_description_stays_centered_inside_the_card_body() {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        for scale in [0.6, 0.8, 1.0, 1.6] {
            let _ = ctx.run_ui(egui::RawInput::default(), |root| {
                let body = Rect::from_min_max(
                    Pos2::new(118., 251.) * scale,
                    Pos2::new(347., 363.) * scale,
                );
                for id in JewelryId::ALL {
                    let description = item_description(id.initial_item(4));
                    let (at, galley) = crate::survivors_ui::texts::card_text_geometry(
                        root.painter(),
                        body,
                        &description,
                        16. * scale,
                        true,
                    );
                    let drawn = galley.rect.translate(at.to_vec2());
                    assert!(
                        (drawn.center().x - body.center().x).abs() < 0.1,
                        "{} center drift",
                        id.key()
                    );
                    assert!(
                        body.expand(0.1).contains_rect(drawn),
                        "{} text {:?} outside {:?}",
                        id.key(),
                        drawn,
                        body
                    );
                    assert!(
                            galley
                                .job
                                .sections
                                .iter()
                                .any(|section| section.format.color
                                    == Color32::from_rgb(224, 218, 192)),
                            "stat names must retain paper color"
                        );
                }
            });
        }
    }

    #[test]
    fn every_equipment_name_has_visible_space_above_its_type_label() {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let ui = EquipmentUi::empty();
        for s in [0.6, 1., 1.6] {
            for id in JewelryId::ALL {
                let r = Rect::from_min_size(Pos2::new(40., 40.), Vec2::new(265., 408.) * s);
                let c = EquipmentChoice {
                    id,
                    quality: 4,
                    previous: None,
                    increment: 0.,
                    result: id.initial_item(4),
                };
                let output = ctx.run_ui(egui::RawInput::default(), |root| {
                    ui.card(root.painter(), &c, 0, r, s, false);
                });
                let text_rect = |value: &str, min_y: f32| {
                    output
                        .shapes
                        .iter()
                        .find_map(|shape| {
                            if let egui::Shape::Text(t) = &shape.shape {
                                let bounds = t.galley.rect.translate(t.pos.to_vec2());
                                if t.galley.job.text == value && bounds.top() >= min_y {
                                    return Some(bounds);
                                }
                            }
                            None
                        })
                        .unwrap()
                };
                let name = text_rect(id.definition().name_zh, r.top());
                let kind = text_rect(kind_name(id.definition().kind), r.top() + 200. * s);
                assert!(
                    kind.top() - name.bottom() >= 5. * s,
                    "{} name {:?} touches type {:?}",
                    id.key(),
                    name,
                    kind
                );
                assert!(
                    kind.bottom() < r.top() + 241. * s,
                    "{} type touches description separator",
                    id.key()
                );
            }
        }
    }

    #[test]
    fn loot_hotkey_returns_frozen_revision_once_across_repeated_layout() {
        let ctx = egui::Context::default();
        let mut ui_state = EquipmentUi::empty();
        let mut snapshot = survivors_core::Simulation::new(42).snapshot();
        let mut equipment = survivors_core::EquipmentState::default();
        let revision = equipment
            .open_offer(
                survivors_core::EquipmentSource::Cache,
                &[
                    (JewelryId::from_key("accuria").unwrap(), 1),
                    (JewelryId::from_key("quick_strike").unwrap(), 2),
                ],
            )
            .unwrap()
            .revision;
        snapshot.phase = Phase::EquipmentChoice;
        snapshot.equipment = equipment.snapshot();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 900.0));
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.),
                ..Default::default()
            },
            |root| {
                ui_state.draw(root, &snapshot);
            },
        );
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(1.),
            events: vec![egui::Event::Key {
                key: egui::Key::Num2,
                physical_key: Some(egui::Key::Num2),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut commands = Vec::new();
        let mut acknowledgements = Vec::new();
        let _ = ctx.run_ui(input, |ui| {
            for _ in 0..2 {
                let intent = ui_state.draw(ui, &snapshot);
                commands.extend(intent.command);
                acknowledgements.extend(intent.choice_acknowledgement);
            }
        });
        assert_eq!(
            acknowledgements,
            vec![Command::ChooseEquipment { index: 1, revision }; 2],
            "keyboard choice acknowledges immediately and every layout returns the same cue"
        );
        assert!(
            commands.is_empty(),
            "choice flash must be visible before commit"
        );
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.35),
                ..Default::default()
            },
            |ui| {
                let intent = ui_state.draw(ui, &snapshot);
                assert!(intent.choice_acknowledgement.is_none());
                let first = intent.command;
                let repeated = ui_state.draw(ui, &snapshot).command;
                assert_eq!(
                    first, repeated,
                    "repeated layout must preserve the same revisioned intent"
                );
                commands.extend(first);
            },
        );
        assert_eq!(
            commands,
            vec![Command::ChooseEquipment { index: 1, revision }]
        );
        assert_eq!(snapshot.equipment, equipment.snapshot());
    }

    #[test]
    fn equipment_cards_keep_fonts_wraps_and_glyphs_stable_through_repeated_hover() {
        let mut state = survivors_core::Simulation::new(42).snapshot();
        let mut equipment = survivors_core::EquipmentState::default();
        equipment
            .open_offer(
                survivors_core::EquipmentSource::Cache,
                &[
                    (JewelryId::from_key("accuria").unwrap(), 1),
                    (JewelryId::from_key("quick_strike").unwrap(), 2),
                    (JewelryId::from_key("earthstrike").unwrap(), 3),
                ],
            )
            .unwrap();
        state.phase = Phase::EquipmentChoice;
        state.equipment = equipment.snapshot();
        for (w, h) in [(1280., 720.), (1600., 900.)] {
            let ctx = egui::Context::default();
            crate::ui::configure(&ctx);
            let mut ui = EquipmentUi::empty();
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            let s = equipment_modal_scale(screen, 3);
            let point = screen.center() + Vec2::new(-293. * s, 28. * s);
            let ids: Vec<_> = (0..3_usize)
                .map(|i| egui::Id::new(("equipment-motion", i)))
                .collect();
            choice_motion::assert_hover_sequence_is_stable(&ctx, screen, &ids, point, |root| {
                ui.draw(root, &state).command
            });
        }
        assert_eq!(state.equipment, equipment.snapshot());
    }

    #[test]
    fn equipment_pointer_choice_ignores_old_focus_fake_keyboard_click() {
        for key in [egui::Key::Space, egui::Key::Enter] {
            let ctx = egui::Context::default();
            let mut ui_state = EquipmentUi::empty();
            let mut state = survivors_core::Simulation::new(42).snapshot();
            let mut equipment = survivors_core::EquipmentState::default();
            let revision = equipment
                .open_offer(
                    survivors_core::EquipmentSource::Cache,
                    &[
                        (JewelryId::from_key("accuria").unwrap(), 1),
                        (JewelryId::from_key("quick_strike").unwrap(), 2),
                        (JewelryId::from_key("earthstrike").unwrap(), 3),
                    ],
                )
                .unwrap()
                .revision;
            state.phase = Phase::EquipmentChoice;
            state.equipment = equipment.snapshot();
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.));
            let point = screen.center();
            let mut draw = |time, events| {
                let mut command = None;
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |root| command = ui_state.draw(root, &state).command,
                );
                command
            };
            draw(0., vec![]);
            draw(0.1, vec![]);
            draw(1., vec![]);
            let button = |pressed| egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            assert!(draw(1.01, vec![egui::Event::PointerMoved(point), button(true)]).is_none());
            ctx.memory_mut(|m| {
                m.request_focus(egui::Id::new(("equipment-card", revision, 2_usize)))
            });
            assert!(draw(
                1.02,
                vec![
                    egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: true,
                        modifiers: Default::default()
                    },
                    button(false)
                ]
            )
            .is_none());
            assert_eq!(
                draw(1.36, vec![]),
                Some(Command::ChooseEquipment { index: 1, revision })
            );
            assert_eq!(state.equipment, equipment.snapshot());
        }
    }
}
