use anyhow::{bail, Context, Result};
use std::{net::SocketAddr, path::PathBuf};
use survivors_web_host::{serve, Config};

fn main() -> Result<()> {
    let mut config = Config {
        data: PathBuf::from("assets/packs/myth-survivors.mpq"),
        www: PathBuf::from("web/dist"),
        bind: SocketAddr::from(([127, 0, 0, 1], 8090)),
    };
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        if argument == "--help" {
            println!("survivors-web-host [--data OWNED-BUNDLE.mpq] [--www web/dist] [--bind 127.0.0.1:8090]\nReads only the standalone Myth MPQ; never searches original installations.\nHTTP localhost provides WebGPU's development secure context. Public hosting requires HTTPS at the hosting layer.");
            return Ok(());
        }
        let value = args
            .next()
            .with_context(|| format!("missing value for {argument}"))?;
        match argument.as_str() {
            "--data" => config.data = value.into(),
            "--www" => config.www = value.into(),
            "--bind" => {
                config.bind = value
                    .parse()
                    .context("--bind must be an IP address and port")?
            }
            _ => bail!("unknown argument {argument}"),
        }
    }
    serve(config)
}
