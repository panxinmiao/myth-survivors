//! Offline static/CDN export through the production MPQ and release reader.
use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use survivors_web_host::export::{export, inspect, Scope};

fn main() -> Result<()> {
    let mut data = PathBuf::from("assets/packs/myth-survivors.mpq");
    let mut www = PathBuf::from("web/dist");
    let mut out = None;
    let mut scope = Scope::All;
    let mut inspect_only = false;
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--help" => {
                println!("survivors-web-export [--data OWNED-BUNDLE.mpq] [--www web/dist] [--out DIRECTORY] [--scope assets|web|all] [--inspect]\nExports exact decoded MPQ entries and verified Web snapshots for static/CDN upload.\n--inspect reads metadata only; --scope web refreshes a release without decoding the assets again.\nObject keys preserve canonical MPQ backslashes; local files use portable content-hash paths.");
                return Ok(());
            }
            "--inspect" => inspect_only = true,
            _ => {
                let value = args
                    .next()
                    .with_context(|| format!("missing value for {argument}"))?;
                match argument.as_str() {
                    "--data" => data = value.into(),
                    "--www" => www = value.into(),
                    "--out" => out = Some(PathBuf::from(value)),
                    "--scope" => {
                        scope = match value.as_str() {
                            "assets" => Scope::Assets,
                            "web" => Scope::Web,
                            "all" => Scope::All,
                            _ => bail!("--scope must be assets, web or all"),
                        }
                    }
                    _ => bail!("unknown argument {argument}"),
                }
            }
        }
    }
    let report = if inspect_only {
        inspect(&data, &www)?
    } else {
        export(
            &data,
            &www,
            &out.context("--out is required for export")?,
            scope,
        )?
    };
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
