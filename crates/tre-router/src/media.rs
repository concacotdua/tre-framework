//! Safe dynamic media & file responses with HTTP Range (`206`/`416`), `HEAD`,
//! `Accept-Ranges`, `ETag`, `If-Range`, and symlink-escape protection.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use giong_http::{Body, Response};

/// Declarative, opt-in media mount configuration (from `[[media.mounts]]` in `tre.toml`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaMountConfig {
    /// URL prefix, e.g. `"/media/runs"` (must start with `/`, no trailing `/`).
    pub prefix: String,
    /// Filesystem root directory for this mount.
    pub root: PathBuf,
    /// Optional bounded segment matcher for intermediate directories, e.g. `"{hex32}/{version}"`.
    /// Supported tokens: `{hex32}`, `{hex16}`, `{uuid}`, `{version}` (`v1`..`v9999`), `{slug}` (`[a-zA-Z0-9_-]{1,64}`), or literal segments.
    pub segments: Option<String>,
    /// Exact allowlist of servable filenames (e.g. `["cut.mp4", "poster.jpg"]`).
    pub allow: Vec<String>,
    /// `Cache-Control` header value applied to `200`/`206` responses (defaults to `"no-store"`).
    pub cache_control: String,
}

impl MediaMountConfig {
    pub fn normalized_prefix(&self) -> String {
        let trimmed = self.prefix.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            "/".to_owned()
        } else {
            trimmed.to_owned()
        }
    }

    pub fn wildcard_route(&self) -> String {
        format!("{}/{{*path}}", self.normalized_prefix())
    }
}

/// Validates a set of declarative media mounts at startup, rejecting invalid
/// prefixes, reserved `/_tre` collisions, duplicate/overlapping prefixes,
/// empty filename allowlists, and collisions with compiled application routes.
pub fn validate_mounts(mounts: &[MediaMountConfig], route_patterns: &[&str]) -> Result<(), String> {
    let mut normalized: Vec<String> = Vec::with_capacity(mounts.len());
    for mount in mounts {
        let prefix = mount.normalized_prefix();
        if !prefix.starts_with('/') || prefix == "/" {
            return Err(format!(
                "invalid media mount prefix `{}`: must be a non-root path starting with `/`",
                mount.prefix
            ));
        }
        if prefix == "/_tre" || prefix.starts_with("/_tre/") {
            return Err(format!(
                "media mount prefix `{prefix}` conflicts with reserved `/_tre` namespace"
            ));
        }
        if mount.allow.is_empty() {
            return Err(format!(
                "media mount `{prefix}` must specify at least one allowed filename in `allow`"
            ));
        }
        for name in &mount.allow {
            if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
                return Err(format!(
                    "media mount `{prefix}` has invalid allowed filename `{name}`"
                ));
            }
        }
        for existing in &normalized {
            if existing == &prefix
                || existing.starts_with(&format!("{prefix}/"))
                || prefix.starts_with(&format!("{existing}/"))
            {
                return Err(format!(
                    "media mount prefix `{prefix}` conflicts with mount `{existing}`"
                ));
            }
        }
        for route in route_patterns {
            let r = route.trim_end_matches('/');
            if r == prefix || r.starts_with(&format!("{prefix}/")) {
                return Err(format!(
                    "media mount prefix `{prefix}` conflicts with application route `{route}`"
                ));
            }
        }
        normalized.push(prefix);
    }
    Ok(())
}

fn match_segment_token(spec: &str, actual: &str) -> bool {
    if actual.is_empty() || actual.len() > 128 {
        return false;
    }
    match spec {
        "{hex32}" => actual.len() == 32 && actual.bytes().all(|b| b.is_ascii_hexdigit()),
        "{hex16}" => actual.len() == 16 && actual.bytes().all(|b| b.is_ascii_hexdigit()),
        "{uuid}" => {
            actual.len() == 36
                && actual.bytes().enumerate().all(|(i, b)| match i {
                    8 | 13 | 18 | 23 => b == b'-',
                    _ => b.is_ascii_hexdigit(),
                })
        }
        "{version}" => {
            let Some(rest) = actual.strip_prefix('v') else {
                return false;
            };
            !rest.is_empty() && rest.len() <= 4 && rest.bytes().all(|b| b.is_ascii_digit())
        }
        "{slug}" => {
            !actual.is_empty()
                && actual.len() <= 64
                && actual
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }
        literal => actual == literal,
    }
}

/// Serves a file from a declarative `MediaMountConfig`, enforcing:
/// - No directory listings or empty paths
/// - Bounded intermediate segment matching (`segments`)
/// - Exact filename allowlist (`allow`)
/// - Confined symlink-safe resolution + HTTP Range (`206`/`416`) + `HEAD` + `ETag`
/// - Configured `Cache-Control` policy
pub fn serve_mounted_file(
    mount: &MediaMountConfig,
    rel_path: &str,
    method: &str,
    range_header: Option<&str>,
    if_range: Option<&str>,
) -> Response {
    let trimmed = rel_path.trim_start_matches('/');
    if trimmed.is_empty() || trimmed.ends_with('/') || trimmed.contains('\0') {
        return Response::new(404).header("cache-control", "no-store");
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
        return Response::new(403).header("cache-control", "no-store");
    }
    let (filename, dir_segments) = match parts.split_last() {
        Some((last, rest)) => (*last, rest),
        None => return Response::new(404).header("cache-control", "no-store"),
    };

    if !mount.allow.iter().any(|allowed| allowed == filename) {
        return Response::new(404).header("cache-control", "no-store");
    }

    if let Some(pattern) = &mount.segments {
        let specs: Vec<&str> = pattern
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        if specs.len() != dir_segments.len() {
            return Response::new(404).header("cache-control", "no-store");
        }
        for (spec, actual) in specs.iter().zip(dir_segments.iter()) {
            if !match_segment_token(spec, actual) {
                return Response::new(404).header("cache-control", "no-store");
            }
        }
    } else if !dir_segments.is_empty() {
        // Without an explicit segment pattern, only top-level allowed files are servable.
        return Response::new(404).header("cache-control", "no-store");
    }

    let res = serve_file(&mount.root, trimmed, method, range_header, if_range);
    if matches!(res.status(), 200 | 206) {
        let policy = if mount.cache_control.is_empty() {
            "no-store"
        } else {
            mount.cache_control.as_str()
        };
        return res.header("cache-control", policy);
    }
    res
}

/// Resolves `rel_path` strictly inside `root`, rejecting `..`, absolute paths,
/// and symlinks whose canonical target escapes `root`.
pub fn resolve_confined(root: &Path, rel_path: &str) -> Result<PathBuf, u16> {
    if rel_path.is_empty() || rel_path.contains('\0') {
        return Err(400);
    }
    let rel = Path::new(rel_path);
    let mut clean = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return Err(403),
        }
    }
    let canonical_root = fs::canonicalize(root).map_err(|_| 404u16)?;
    let candidate = canonical_root.join(&clean);
    let canonical_target = fs::canonicalize(&candidate).map_err(|_| 404u16)?;
    if !canonical_target.starts_with(&canonical_root) {
        return Err(403);
    }
    if !canonical_target.is_file() {
        return Err(404);
    }
    Ok(canonical_target)
}

pub fn mime_for_path(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "vtt" => "text/vtt; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "txt" | "log" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Parses a single HTTP `Range: bytes=...` header into inclusive `(start, end)`
/// for a file of `total_len` bytes.
pub fn parse_byte_range(header: &str, total_len: u64) -> Result<(u64, u64), ()> {
    if total_len == 0 {
        return Err(());
    }
    let spec = header.trim().strip_prefix("bytes=").ok_or(())?;
    if spec.contains(',') {
        // Multi-range not supported; reject cleanly.
        return Err(());
    }
    let (start_s, end_s) = spec.split_once('-').ok_or(())?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();

    if start_s.is_empty() {
        // Suffix range: bytes=-16
        let suffix: u64 = end_s.parse().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let start = total_len.saturating_sub(suffix);
        return Ok((start, total_len - 1));
    }

    let start: u64 = start_s.parse().map_err(|_| ())?;
    if start >= total_len {
        return Err(());
    }
    let end = if end_s.is_empty() {
        total_len - 1
    } else {
        let parsed: u64 = end_s.parse().map_err(|_| ())?;
        if parsed < start {
            return Err(());
        }
        parsed.min(total_len - 1)
    };
    Ok((start, end))
}

const STREAM_CHUNK_BYTES: usize = 64 * 1024;

/// Streams `len` bytes from `path` starting at `start` in 64 KiB chunks over a
/// Gióng `Body::channel()`, stopping immediately if the client disconnects.
fn stream_file_range(path: PathBuf, start: u64, len: u64) -> Body {
    let (sender, body) = Body::channel();
    drop(giong::spawn(async move {
        let Ok(mut file) = File::open(&path) else { return };
        if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
            return;
        }
        let mut remaining = len;
        let mut buf = vec![0u8; STREAM_CHUNK_BYTES.min(remaining.max(1) as usize)];
        while remaining > 0 {
            let want = (remaining as usize).min(buf.len());
            let Ok(read) = file.read(&mut buf[..want]) else { break };
            if read == 0 {
                break;
            }
            if sender.send(buf[..read].to_vec()).await.is_err() {
                sender.abort();
                break;
            }
            remaining -= read as u64;
        }
    }));
    body
}

/// Serves a confined file with `HEAD`, `Accept-Ranges`, `ETag`, `If-Range`,
/// `206 Partial Content`, `416 Range Not Satisfiable`, and 64 KiB chunked
/// streaming for large media files.
pub fn serve_file(
    root: &Path,
    rel_path: &str,
    method: &str,
    range_header: Option<&str>,
    if_range: Option<&str>,
) -> Response {
    let target = match resolve_confined(root, rel_path) {
        Ok(path) => path,
        Err(status) => return Response::new(status).header("cache-control", "no-store"),
    };
    let meta = match fs::metadata(&target) {
        Ok(m) => m,
        Err(_) => return Response::new(404),
    };
    let total_len = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let etag = format!("\"{total_len}-{mtime}\"");
    let mime = mime_for_path(&target);
    let is_head = method.eq_ignore_ascii_case("HEAD");

    let effective_range = match (range_header, if_range) {
        (Some(_r), Some(ir)) if ir.trim() != etag => None,
        (Some(r), _) => Some(r),
        (None, _) => None,
    };

    if let Some(raw_range) = effective_range {
        match parse_byte_range(raw_range, total_len) {
            Ok((start, end)) => {
                let slice_len = end - start + 1;
                let res = Response::new(206)
                    .header("content-type", mime)
                    .header("accept-ranges", "bytes")
                    .header("etag", &etag)
                    .header("content-range", &format!("bytes {start}-{end}/{total_len}"))
                    .header("content-length", &slice_len.to_string());
                if is_head {
                    return head_file(res, &target, start, slice_len);
                }
                if slice_len <= STREAM_CHUNK_BYTES as u64 {
                    match read_slice(&target, start, slice_len as usize) {
                        Ok(buf) => return res.body(Body::from(buf)),
                        Err(_) => return Response::new(500),
                    }
                }
                return res.body(stream_file_range(target, start, slice_len));
            }
            Err(()) => {
                return Response::new(416)
                    .header("content-range", &format!("bytes */{total_len}"))
                    .header("accept-ranges", "bytes");
            }
        }
    }

    let res = Response::new(200)
        .header("content-type", mime)
        .header("accept-ranges", "bytes")
        .header("etag", &etag)
        .header("content-length", &total_len.to_string());
    if is_head {
        return head_file(res, &target, 0, total_len);
    }
    if total_len <= STREAM_CHUNK_BYTES as u64 {
        match fs::read(&target) {
            Ok(buf) => return res.body(Body::from(buf)),
            Err(_) => return Response::new(500),
        }
    }
    res.body(stream_file_range(target, 0, total_len))
}

fn head_file(response: Response, path: &Path, start: u64, len: u64) -> Response {
    // Gióng derives Content-Length from the body and omits the body on the
    // wire for HEAD. A file body supplies the length without reading media.
    match File::open(path) {
        Ok(file) => response.body(Body::file_range(giong::fs::File::from_std(file), start, len)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Response::new(404),
        Err(_) => Response::new(500),
    }
}

fn read_slice(path: &Path, start: u64, len: usize) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_206_suffix_416_and_symlink_escape_are_enforced() {
        let base = std::env::temp_dir().join(format!("tre-media-test-{}", std::process::id()));
        let root = base.join("media");
        let outside = base.join("secret.txt");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&root).unwrap();

        let payload = b"0123456789abcdefghijklmnopqrstuvwxyz"; // 36 bytes
        fs::write(root.join("clip.mp4"), payload).unwrap();
        fs::write(&outside, b"top-secret").unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, root.join("escape.mp4")).unwrap();

        // 1. bytes=0-3 -> 206 with 4 bytes
        let r1 = serve_file(&root, "clip.mp4", "GET", Some("bytes=0-3"), None);
        assert_eq!(r1.status(), 206);
        assert_eq!(parse_byte_range("bytes=0-3", payload.len() as u64), Ok((0, 3)));

        // 2. bytes=-16 -> 206 with last 16 bytes
        let r2 = serve_file(&root, "clip.mp4", "GET", Some("bytes=-16"), None);
        assert_eq!(r2.status(), 206);
        assert_eq!(parse_byte_range("bytes=-16", payload.len() as u64), Ok((20, 35)));

        // 3. bytes=N- -> 416 Range Not Satisfiable
        let r3 = serve_file(&root, "clip.mp4", "GET", Some("bytes=36-"), None);
        assert_eq!(r3.status(), 416);

        // 4. HEAD returns 200 without body
        let r4 = serve_file(&root, "clip.mp4", "HEAD", None, None);
        assert_eq!(r4.status(), 200);

        // 5. Symlink escaping root is rejected (403)
        #[cfg(unix)]
        {
            let r5 = serve_file(&root, "escape.mp4", "GET", None, None);
            assert_eq!(r5.status(), 403);
        }

        // 6. Parent traversal is rejected (403)
        let r6 = serve_file(&root, "../secret.txt", "GET", None, None);
        assert_eq!(r6.status(), 403);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn declarative_media_mount_enforces_segments_allowlist_and_conflicts() {
        let base = std::env::temp_dir().join(format!("tre-media-mount-test-{}", std::process::id()));
        let root = base.join("runs");
        let outside = base.join("private.mp4");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&root).unwrap();

        let mount = MediaMountConfig {
            prefix: "/media/runs".to_owned(),
            root: root.clone(),
            segments: Some("{hex32}/{version}".to_owned()),
            allow: vec!["cut.mp4".to_owned()],
            cache_control: "private, max-age=3600".to_owned(),
        };

        // Conflict checks at startup
        assert!(validate_mounts(&[mount.clone()], &["/", "/notes"]).is_ok());
        assert!(validate_mounts(&[mount.clone()], &["/media/runs/extra"]).is_err());
        assert!(validate_mounts(&[mount.clone(), mount.clone()], &[]).is_err());
        let reserved = MediaMountConfig {
            prefix: "/_tre/media".to_owned(),
            ..mount.clone()
        };
        assert!(validate_mounts(&[reserved], &[]).is_err());

        // Create file AFTER mount config is initialized (external worker pattern)
        let run_id = "0123456789abcdef0123456789abcdef";
        let run_dir = root.join(run_id).join("v1");
        fs::create_dir_all(&run_dir).unwrap();
        fs::write(run_dir.join("cut.mp4"), b"0123456789abcdef").unwrap();
        fs::write(run_dir.join("plan.json"), b"{\"secret\":true}").unwrap();
        fs::write(&outside, b"outside-secret").unwrap();

        // Allowed file: GET, HEAD, Range 206, Range 416
        let rel = format!("{run_id}/v1/cut.mp4");
        assert_eq!(serve_mounted_file(&mount, &rel, "GET", None, None).status(), 200);
        assert_eq!(serve_mounted_file(&mount, &rel, "HEAD", None, None).status(), 200);
        assert_eq!(serve_mounted_file(&mount, &rel, "GET", Some("bytes=0-3"), None).status(), 206);
        assert_eq!(serve_mounted_file(&mount, &rel, "GET", Some("bytes=999-"), None).status(), 416);

        // Sibling private file denied (404)
        let sibling = format!("{run_id}/v1/plan.json");
        assert_eq!(serve_mounted_file(&mount, &sibling, "GET", None, None).status(), 404);

        // Directory listing / empty path denied (404)
        assert_eq!(serve_mounted_file(&mount, "", "GET", None, None).status(), 404);
        assert_eq!(serve_mounted_file(&mount, &format!("{run_id}/v1/"), "GET", None, None).status(), 404);

        // Invalid segment (short hex) denied (404)
        assert_eq!(serve_mounted_file(&mount, "shorthex/v1/cut.mp4", "GET", None, None).status(), 404);

        // Symlink escaping root denied (403)
        #[cfg(unix)]
        {
            let escape_dir = root.join("fedcba9876543210fedcba9876543210").join("v2");
            fs::create_dir_all(&escape_dir).unwrap();
            std::os::unix::fs::symlink(&outside, escape_dir.join("cut.mp4")).unwrap();
            let escape_rel = "fedcba9876543210fedcba9876543210/v2/cut.mp4";
            assert_eq!(serve_mounted_file(&mount, escape_rel, "GET", None, None).status(), 403);
        }

        let _ = fs::remove_dir_all(&base);
    }
}
