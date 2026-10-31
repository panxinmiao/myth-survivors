//! Focused CPU export entry point, independent of region/effect conversion.
use wow_assets_tool as model;

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let data = args
        .first()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| r"Data".into());
    let out = args
        .get(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "cache/original-client".into());
    let mut chain = benilla_formats::Chain::open(&data)?;
    anyhow::ensure!(
        args.len() <= 2,
        "model_probe [DATA] [CACHE]: historical stage switches are no longer supported"
    );
    let models = model::export_models(&mut chain, &out)?;
    let report = out.join("models-probe.json");
    std::fs::write(&report, serde_json::to_vec_pretty(&models)?)?;
    println!(
        "Exported {} actor models: {}",
        models.as_object().map_or(0, |v| v.len()),
        report.display()
    );
    Ok(())
}
