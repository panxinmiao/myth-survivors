//! Read-only provenance inspection of the installed client's UI assets.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let chain = benilla_formats::Chain::open(std::path::Path::new("Data"))?;
    let out = std::path::Path::new("artifacts/ui-combat-restoration/framexml");
    std::fs::create_dir_all(out)?;
    for name in [
        "MainMenuBar.xml",
        "MainMenuBar.lua",
        "TargetFrame.xml",
        "TargetFrame.lua",
        "MainMenuBarMicroButtons.xml",
        "MainMenuBarMicroButtons.lua",
        "BuffFrame.xml",
        "BuffFrame.lua",
        "CastingBarFrame.xml",
        "CastingBarFrame.lua",
    ] {
        std::fs::write(
            out.join(name),
            chain.read(&format!("Interface\\FrameXML\\{name}"))?,
        )?;
    }
    for name in [
        "UI-XP-Bar",
        "UI-MainMenuBar-Human",
        "UI-MainMenuBar-Dwarf",
        "UI-MainMenuBar-Gnome",
        "UI-MainMenuBar-NightElf",
    ] {
        let Ok(data) = chain.read(&format!("Interface\\MainMenuBar\\{name}.blp")) else {
            continue;
        };
        let mut image = benilla_blp::decode(&data)?;
        let mip = image.mips.remove(0);
        image::save_buffer(
            out.join(format!("{name}.png")),
            &mip.rgba,
            mip.width,
            mip.height,
            image::ColorType::Rgba8,
        )?;
    }
    Ok(())
}
