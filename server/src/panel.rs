use std::{collections::BTreeMap, path::Path, sync::Arc};

use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use sha2::{Digest, Sha256};

use crate::transport::TransportError;

const MAX_BYTES: u64 = 32 << 20;
const MAX_DEPTH: usize = 3;
// The terminal inserts its own style sheets; scripts only ever come from the panel's files.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; media-src 'self' blob:; connect-src 'self'; manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

struct Asset {
    body: Bytes,
    gzip: Option<Bytes>,
    kind: &'static str,
    tag: HeaderValue,
    /// Built files carry a hash of their contents in their name.
    immutable: bool,
}

/// The built web panel, held in memory so that a request never touches the file system.
pub struct Panel {
    assets: BTreeMap<String, Asset>,
}

impl Panel {
    pub fn open(directory: &Path) -> Result<Self, TransportError> {
        let mut files = BTreeMap::new();
        let mut left = MAX_BYTES;
        collect(directory, "", 0, &mut left, &mut files)?;
        if !files.contains_key("/index.html") {
            return Err("the web panel directory has no index.html".into());
        }
        let mut assets = BTreeMap::new();
        for (path, body) in &files {
            if path.ends_with(".gz") {
                continue;
            }
            let kind = kind(path)
                .ok_or_else(|| format!("the web panel has a file of an unknown kind: {path}"))?;
            assets.insert(
                path.clone(),
                Asset {
                    body: body.clone(),
                    gzip: files.get(&format!("{path}.gz")).cloned(),
                    kind,
                    tag: HeaderValue::from_str(&format!(
                        "\"{}\"",
                        hex::encode(&Sha256::digest(body)[..16])
                    ))?,
                    immutable: path.starts_with("/assets/"),
                },
            );
        }
        Ok(Self { assets })
    }

    pub fn router(self) -> Router {
        let mut router = Router::new();
        for (path, asset) in self.assets {
            let asset = Arc::new(asset);
            let answer = move |headers: HeaderMap| {
                let asset = asset.clone();
                async move { asset.answer(&headers) }
            };
            if path == "/index.html" {
                router = router.route("/", get(answer.clone()));
            }
            router = router.route(&path, get(answer));
        }
        router
    }
}

impl Asset {
    fn answer(&self, request: &HeaderMap) -> Response {
        let mut response = if request.get(header::IF_NONE_MATCH) == Some(&self.tag) {
            StatusCode::NOT_MODIFIED.into_response()
        } else if let Some(gzip) = self.gzip.as_ref().filter(|_| accepts_gzip(request)) {
            let mut response = gzip.clone().into_response();
            response
                .headers_mut()
                .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            response
        } else {
            self.body.clone().into_response()
        };
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(self.kind));
        headers.insert(header::ETAG, self.tag.clone());
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(if self.immutable {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            }),
        );
        for (name, value) in [
            (header::VARY, "accept-encoding"),
            (header::CONTENT_SECURITY_POLICY, POLICY),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::STRICT_TRANSPORT_SECURITY, "max-age=31536000"),
        ] {
            headers.insert(name, HeaderValue::from_static(value));
        }
        for (name, value) in [
            ("cross-origin-opener-policy", "same-origin"),
            ("cross-origin-resource-policy", "same-origin"),
            (
                "permissions-policy",
                "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), hid=()",
            ),
        ] {
            headers.insert(name, HeaderValue::from_static(value));
        }
        response
    }
}

fn accepts_gzip(request: &HeaderMap) -> bool {
    request
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|coding| {
            let mut parts = coding.split(';').map(str::trim);
            parts.next() == Some("gzip")
                && !parts.any(|weight| {
                    weight
                        .strip_prefix("q=")
                        .is_some_and(|q| q.parse() == Ok(0.0))
                })
        })
}

fn kind(path: &str) -> Option<&'static str> {
    Some(match path.rsplit_once('.')?.1 {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "webmanifest" => "application/manifest+json",
        _ => return None,
    })
}

fn collect(
    directory: &Path,
    prefix: &str,
    depth: usize,
    left: &mut u64,
    files: &mut BTreeMap<String, Bytes>,
) -> Result<(), TransportError> {
    for entry in std::fs::read_dir(directory)
        .map_err(|error| format!("the web panel directory cannot be read: {error}"))?
    {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .ok()
            .filter(|name| {
                name.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
            .ok_or("the web panel has a file with an unusual name")?;
        let path = format!("{prefix}/{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() && depth < MAX_DEPTH {
            collect(&entry.path(), &path, depth + 1, left, files)?;
        } else if kind.is_file() {
            *left = left
                .checked_sub(entry.metadata()?.len())
                .ok_or("the web panel is too large")?;
            files.insert(path, std::fs::read(entry.path())?.into());
        } else {
            return Err(format!("the web panel has something other than a file: {path}").into());
        }
    }
    Ok(())
}
