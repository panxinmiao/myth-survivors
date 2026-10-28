//! Local WebGPU host: immutable owned MPQ reads and exact static-file serving.
mod http;
mod routing;

use anyhow::{ensure, Context, Result};
use benilla_formats::Chain;
use http::{Body, Request, Response};
use routing::{Route, RouteError};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, UNIX_EPOCH},
};

const MARKER: &str = r"Myth\AssetBundle.json";
const INVENTORY: &str = r"Myth\AssetInventory.json";
const WORKERS: usize = 4;

pub struct Config {
    pub data: PathBuf,
    pub www: PathBuf,
    pub bind: SocketAddr,
}

struct Host {
    chain: Chain,
    root: PathBuf,
    index: Arc<[u8]>,
    etag: String,
}

impl Host {
    fn open(data: &Path, www: &Path) -> Result<Self> {
        let data = data
            .canonicalize()
            .with_context(|| format!("opening owned MPQ {}", data.display()))?;
        ensure!(
            data.is_file(),
            "--data must be one independently built MPQ, not an installation directory"
        );
        let root = www.canonicalize().with_context(|| {
            format!(
                "opening web root {}; build the Web client first",
                www.display()
            )
        })?;
        ensure!(root.is_dir(), "--www must be a directory");
        let chain = Chain::open(&data)?;
        let marker_bytes = chain
            .read(MARKER)
            .context("MPQ is missing the Myth standalone bundle descriptor")?;
        let marker: serde_json::Value = serde_json::from_slice(&marker_bytes)?;
        ensure!(
            marker["format"] == "myth-survivors-mpq-v1"
                && marker["schema_version"] == 1
                && marker["external_fallback"] == false,
            "--data is not a supported independent Myth bundle with external fallback disabled"
        );
        ensure!(
            marker["inventory"] == INVENTORY
                && marker["files"].as_u64().is_some_and(|count| count > 0),
            "invalid standalone bundle inventory descriptor"
        );
        let inventory = chain.read(INVENTORY)?;
        let inventory_hash = format!("{:x}", Sha256::digest(&inventory));
        ensure!(
            marker["inventory_sha256"].as_str() == Some(inventory_hash.as_str()),
            "bundle inventory SHA256 mismatch"
        );
        let mut entries = chain.list()?;
        ensure!(
            !entries.is_empty(),
            "standalone bundle has no readable file index"
        );
        entries.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        });
        let index = serde_json::to_vec(
            &entries
                .into_iter()
                .map(|entry| json!({"name":entry.name.replace('/',"\\"),"size":entry.size}))
                .collect::<Vec<_>>(),
        )?;
        let metadata = fs::metadata(&data)?;
        let mut digest = Sha256::new();
        digest.update(&marker_bytes);
        digest.update(metadata.len().to_le_bytes());
        digest.update(
            metadata
                .modified()?
                .duration_since(UNIX_EPOCH)?
                .as_nanos()
                .to_le_bytes(),
        );
        let etag = format!("W/\"{:x}\"", digest.finalize());
        println!(
            "Serving standalone bundle {} ({} bytes); external source recovery disabled",
            data.display(),
            metadata.len()
        );
        Ok(Self {
            chain,
            root,
            index: index.into(),
            etag,
        })
    }

    fn response(&self, request: &Request) -> Response {
        match routing::route(&request.target) {
            Err(RouteError::Malformed) => Response::error(400),
            Err(RouteError::Forbidden) => Response::error(403),
            Ok(Route::Index) => {
                let mut response =
                    Response::bytes(200, "application/json; charset=utf-8", self.index.clone());
                response.etag = Some(self.etag.clone());
                conditional(response, request)
            }
            Ok(Route::Asset(name)) => self.asset(&name, request),
            Ok(Route::Static(relative)) => {
                let file = match routing::static_file(&self.root, &relative) {
                    Ok(file) => file,
                    Err(error) => {
                        return Response::error(if error.kind() == std::io::ErrorKind::NotFound {
                            404
                        } else {
                            403
                        })
                    }
                };
                let file = match File::open(&file) {
                    Ok(file) => file,
                    Err(_) => return Response::error(500),
                };
                let metadata = match file.metadata() {
                    Ok(metadata) => metadata,
                    Err(_) => return Response::error(500),
                };
                Response {
                    status: 200,
                    content_type: routing::mime(&relative),
                    length: metadata.len(),
                    body: Body::File(file),
                    etag: None,
                }
            }
        }
    }

    fn asset(&self, name: &str, request: &Request) -> Response {
        let archive = match self.chain.archive_for(name) {
            Ok(archive) => archive,
            Err(_) => return Response::error(404),
        };
        let Some(size) = archive.file_size(name) else {
            return Response::error(404);
        };
        let response = Response {
            status: 200,
            content_type: "application/octet-stream",
            length: u64::from(size),
            body: Body::Empty,
            etag: Some(self.etag.clone()),
        };
        let mut response = conditional(response, request);
        if request.head || response.status == 304 {
            return response;
        }
        match archive.read_file(name) {
            Ok(bytes) => {
                response.length = bytes.len() as u64;
                response.body = Body::Bytes(bytes.into());
                response
            }
            Err(error) => {
                eprintln!("Asset read failed for {name}: {error}");
                Response::error(500)
            }
        }
    }
}

fn conditional(mut response: Response, request: &Request) -> Response {
    if let (Some(current), Some(received)) = (&response.etag, &request.if_none_match) {
        if received
            .split(',')
            .map(str::trim)
            .any(|etag| etag == current || etag == "*")
        {
            response.status = 304;
            response.body = Body::Empty;
            // 304 is bodyless. Content-Length, if sent, still describes the
            // selected representation, not the omitted response body.
        }
    }
    response
}

fn handle(mut stream: TcpStream, host: &Host) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let (response, head) = match http::read_request(&mut stream) {
        Ok(request) => (host.response(&request), request.head),
        Err(status) => (Response::error(status), false),
    };
    if let Err(error) = response.send(&mut stream, head) {
        if !matches!(
            error.kind(),
            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
        ) {
            eprintln!("HTTP connection failed: {error}");
        }
    }
}

pub fn serve(config: Config) -> Result<()> {
    let host = Arc::new(Host::open(&config.data, &config.www)?);
    let listener =
        TcpListener::bind(config.bind).with_context(|| format!("binding {}", config.bind))?;
    let (send, receive) = mpsc::sync_channel::<TcpStream>(WORKERS * 4);
    let receive = Arc::new(Mutex::new(receive));
    for worker in 0..WORKERS {
        let receive = receive.clone();
        let host = host.clone();
        std::thread::Builder::new()
            .name(format!("web-host-{worker}"))
            .spawn(move || {
                while let Some(stream) = next_request(&receive) {
                    handle(stream, &host);
                }
            })?;
    }
    println!("Myth Survivors Web: http://{}/", listener.local_addr()?);
    println!(
        "Static root: {}; assets: /data/__index and /data/<encoded MPQ name>",
        host.root.display()
    );
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => send.send(stream).context("HTTP worker queue stopped")?,
            Err(error) => eprintln!("HTTP accept failed: {error}"),
        }
    }
    Ok(())
}

fn next_request(queue: &Mutex<mpsc::Receiver<TcpStream>>) -> Option<TcpStream> {
    // Drop the receiver mutex before servicing a socket; holding a temporary
    // guard in a while-let condition would serialize the entire worker pool.
    queue.lock().expect("request queue lock").recv().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conditional_reads_are_bodyless_without_changing_asset_mime_or_cache_identity() {
        let request = Request {
            head: false,
            target: "/data/a.blp".into(),
            if_none_match: Some("\"old\", W/\"snapshot\"".into()),
        };
        let mut response = Response::bytes(200, "application/octet-stream", b"payload".as_slice());
        response.etag = Some("W/\"snapshot\"".into());
        let response = conditional(response, &request);
        assert_eq!(response.status, 304);
        assert!(matches!(response.body, Body::Empty));
        assert_eq!(response.content_type, "application/octet-stream");
        assert_eq!(response.etag.as_deref(), Some("W/\"snapshot\""));
    }
}
