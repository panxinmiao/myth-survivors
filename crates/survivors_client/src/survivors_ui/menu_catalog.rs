//! Original-client menu presentation data; extraction evidence lives beside this module.
//! Playability comes only from core identity resolution, never from the visible catalog.
use benilla_formats::Chain;
use myth::egui::egui;
use std::{collections::BTreeMap, error::Error, path::Path};

#[derive(Clone, Copy, Debug)]
pub struct ClassEntry {
    pub raw: u8,
    pub name: &'static str,
    pub icon: &'static str,
    pub color: [u8; 3],
    pub blurb: &'static str,
}
#[derive(Clone, Copy, Debug)]
pub struct RegionEntry {
    pub raw: u8,
    pub key: &'static str,
    pub name: &'static str,
    pub art: &'static str,
}

pub const CLASSES: [ClassEntry; 9] = [
    ClassEntry {
        raw: 1,
        name: "战士",
        icon: "INV_Sword_27",
        color: [199, 156, 110],
        blurb: "在乱战中势不可挡。巨量生命值、横扫的挥砍，每一次击杀都在助长怒火。",
    },
    ClassEntry {
        raw: 2,
        name: "圣骑士",
        icon: "Spell_Holy_HolyBolt",
        color: [245, 140, 186],
        blurb: "神圣之地与正义之锤。能自我治疗，偶尔还能躲过死亡。",
    },
    ClassEntry {
        raw: 3,
        name: "猎人",
        icon: "INV_Weapon_Bow_07",
        color: [171, 212, 115],
        blurb: "远程的死亡。箭矢、陷阱与齐射，只要你保持距离。",
    },
    ClassEntry {
        raw: 4,
        name: "潜行者",
        icon: "INV_ThrowingKnife_04",
        color: [255, 245, 105],
        blurb: "迅捷、脆弱而致命。速度最快的英雄，暴击能秒杀精英。",
    },
    ClassEntry {
        raw: 5,
        name: "牧师",
        icon: "INV_Staff_30",
        color: [255, 255, 255],
        blurb: "圣光与暗影。护盾和治疗让你活下去，痛苦在敌群中蔓延。",
    },
    ClassEntry {
        raw: 7,
        name: "萨满祭司",
        icon: "Spell_Nature_BloodLust",
        color: [0, 112, 222],
        blurb: "在敌人间跳跃的风暴，以及与你并肩作战的图腾。",
    },
    ClassEntry {
        raw: 8,
        name: "法师",
        icon: "INV_Staff_13",
        color: [105, 204, 240],
        blurb: "玻璃大炮。艾泽拉斯最强的范围伤害，却无处藏身。",
    },
    ClassEntry {
        raw: 9,
        name: "术士",
        icon: "Spell_Nature_FaerieFire",
        color: [148, 130, 201],
        blurb: "诅咒与火焰。持续伤害叠加在每一个追逐你的敌人身上。",
    },
    ClassEntry {
        raw: 11,
        name: "德鲁伊",
        icon: "Ability_Druid_Maul",
        color: [255, 125, 10],
        blurb: "月亮、风暴与生长。缠绕、飓风，以及最稳定的自我治疗。",
    },
];

pub const REGIONS: [RegionEntry; 12] = [
    RegionEntry {
        raw: 0,
        key: "elwynn",
        name: "艾尔文森林",
        art: "Interface\\Glues\\LoadingScreens\\loadscreeneasternkingdom.blp",
    },
    RegionEntry {
        raw: 1,
        key: "duskwood",
        name: "暮色森林",
        art: "Interface\\Glues\\LoadingScreens\\loadscreenshadowfangkeep.blp",
    },
    RegionEntry {
        raw: 2,
        key: "wsg",
        name: "战歌峡谷",
        art: "Interface\\Glues\\LoadingScreens\\loadscreenwarsonggulch.blp",
    },
    RegionEntry {
        raw: 3,
        key: "ungoro",
        name: "安戈洛环形山",
        art: "Interface\\Glues\\LoadingScreens\\loadscreenkalimdor.blp",
    },
    RegionEntry {
        raw: 4,
        key: "ab",
        name: "阿拉希盆地",
        art: "Interface\\Glues\\LoadingScreens\\loadscreenarathibasin.blp",
    },
    RegionEntry {
        raw: 5,
        key: "feralas",
        name: "菲拉斯",
        art: "Interface\\Glues\\LoadingScreens\\loadscreendiremaul.blp",
    },
    RegionEntry {
        raw: 6,
        key: "arena",
        name: "古拉巴什竞技场",
        art: "Interface\\Glues\\LoadingScreens\\loadscreenzulgurub.blp",
    },
    RegionEntry {
        raw: 7,
        key: "sm",
        name: "血色修道院",
        art: "Interface\\Glues\\LoadingScreens\\loadscreenmonastery.blp",
    },
    RegionEntry {
        raw: 8,
        key: "av",
        name: "奥特兰克山谷",
        art: "Interface\\Glues\\LoadingScreens\\loadscreenpvpbattleground.blp",
    },
    RegionEntry {
        raw: 9,
        key: "brm",
        name: "黑石山",
        art: "Interface\\Glues\\LoadingScreens\\loadscreenblackrockspire.blp",
    },
    RegionEntry {
        raw: 10,
        key: "aq",
        name: "安其拉之门",
        art: "Interface\\Glues\\LoadingScreens\\loadscreenahnqiraj40man.blp",
    },
    RegionEntry {
        raw: 11,
        key: "naxx",
        name: "纳克萨玛斯",
        art: "Interface\\Glues\\LoadingScreens\\loadscreennaxxramas.blp",
    },
];

/// Source Duskwood loading art, reused as the menu's backdrop. This is a Myth
/// composition choice, not a claim that the original used this full-screen image.
pub const BACKGROUND: &str = REGIONS[1].art;

#[derive(Default)]
pub struct MenuArt {
    textures: BTreeMap<String, egui::TextureHandle>,
}
impl MenuArt {
    pub fn new(ctx: &egui::Context, data: &Path) -> Result<Self, Box<dyn Error>> {
        let chain = Chain::open(data)?;
        let mut out = Self::default();
        for entry in CLASSES {
            out.load(
                ctx,
                &chain,
                entry.icon,
                &format!(r"Interface\Icons\{}.blp", entry.icon),
            )?;
        }
        out.load(
            ctx,
            &chain,
            "Spell_Nature_Sleep",
            r"Interface\Icons\Spell_Nature_Sleep.blp",
        )?;
        for entry in REGIONS {
            out.load(ctx, &chain, entry.art, entry.art)?;
        }
        Ok(out)
    }
    fn load(
        &mut self,
        ctx: &egui::Context,
        chain: &Chain,
        key: &str,
        path: &str,
    ) -> Result<(), Box<dyn Error>> {
        if self.textures.contains_key(key) {
            return Ok(());
        }
        let decoded = benilla_blp::decode(&chain.read(path)?)?;
        let mip = decoded.mips.first().ok_or("empty menu texture mip chain")?;
        let texture = ctx.load_texture(
            format!("menu:{key}"),
            egui::ColorImage::from_rgba_unmultiplied(
                [mip.width as usize, mip.height as usize],
                &mip.rgba,
            ),
            egui::TextureOptions::LINEAR,
        );
        self.textures.insert(key.to_owned(), texture);
        Ok(())
    }
    pub fn image(&self, name: &str) -> Option<egui::TextureId> {
        self.textures.get(name).map(egui::TextureHandle::id)
    }
    pub fn size(&self, name: &str) -> egui::Vec2 {
        self.textures
            .get(name)
            .map_or(egui::Vec2::splat(1.), egui::TextureHandle::size_vec2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_matches_original_records_and_only_core_content_is_available() {
        let source: serde_json::Value =
            serde_json::from_str(include_str!("original-menu-catalog.json")).unwrap();
        for (entry, original) in CLASSES.iter().zip(source["classes"].as_array().unwrap()) {
            assert_eq!(entry.raw, original["raw"].as_u64().unwrap() as u8);
            assert_eq!(entry.name, original["name"]);
            assert_eq!(entry.icon, original["icon"]);
            assert_eq!(entry.blurb, original["blurb"]);
            assert_eq!(
                format!(
                    "#{:02X}{:02X}{:02X}",
                    entry.color[0], entry.color[1], entry.color[2]
                ),
                original["color"]
            );
        }
        for (entry, original) in REGIONS.iter().zip(source["regions"].as_array().unwrap()) {
            assert_eq!(entry.raw, original["raw"].as_u64().unwrap() as u8);
            assert_eq!(entry.key, original["key"]);
            assert_eq!(entry.name, original["name"]);
            assert_eq!(entry.art, original["art"]);
        }
        let classes: Vec<_> = CLASSES
            .iter()
            .filter_map(|e| survivors_core::ClassId::from_raw(e.raw))
            .collect();
        let regions: Vec<_> = REGIONS
            .iter()
            .filter_map(|e| survivors_core::RegionId::from_raw(e.raw))
            .collect();
        assert_eq!(classes.len(), survivors_core::ClassId::ALL.len());
        assert_eq!(regions.len(), survivors_core::RegionId::ALL.len());
        for id in survivors_core::ClassId::ALL {
            assert!(classes.contains(&id));
        }
        for id in survivors_core::RegionId::ALL {
            assert!(regions.contains(&id));
        }
    }
}
