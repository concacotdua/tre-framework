use std::fs;
use std::path::{Path, PathBuf};

use tre_router::media::MediaMountConfig;

pub const CLI_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RUNTIME_VERSION: &str = "1.6.45";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityConfig {
    pub enabled: bool,
    pub csp: Option<String>,
    pub hsts_max_age_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorsConfig {
    pub allow_origins: Vec<String>,
    pub allow_credentials: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitConfig {
    pub max_requests: u32,
    pub window_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectPin {
    pub source_path: PathBuf,
    pub cli: Option<String>,
    pub runtime: Option<String>,
    pub media_mounts: Vec<MediaMountConfig>,
    pub security: Option<SecurityConfig>,
    pub cors: Option<CorsConfig>,
    pub rate_limit: Option<RateLimitConfig>,
}

pub fn platform_driver() -> &'static str {
    if cfg!(target_os = "macos") {
        "kqueue"
    } else if cfg!(target_os = "linux") {
        "io_uring/epoll"
    } else {
        "unknown"
    }
}

pub fn find_pin(start: &Path) -> Option<ProjectPin> {
    let mut current = if start.is_file() {
        start.parent()?.to_path_buf()
    } else {
        start.to_path_buf()
    };
    if current.as_os_str().is_empty() {
        current = std::env::current_dir().ok()?;
    }
    if current.is_relative() {
        if let Ok(cwd) = std::env::current_dir() {
            current = cwd.join(current);
        }
    }
    loop {
        let candidate = current.join("tre.toml");
        if candidate.is_file() {
            if let Ok(content) = fs::read_to_string(&candidate) {
                return Some(parse_pin(&candidate, &content));
            }
        }
        if !current.pop() {
            break;
        }
    }
    None
}

fn parse_toml_string_array(raw: &str) -> Vec<String> {
    let inner = raw.trim().trim_start_matches('[').trim_end_matches(']');
    inner
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn parse_pin(source_path: &Path, content: &str) -> ProjectPin {
    #[derive(PartialEq, Eq)]
    enum Section {
        Tre,
        MediaMount,
        Security,
        Cors,
        RateLimit,
        Other,
    }

    let base_dir = source_path.parent().unwrap_or_else(|| Path::new("."));
    let mut cli = None;
    let mut runtime = None;
    let mut media_mounts: Vec<MediaMountConfig> = Vec::new();
    let mut security: Option<SecurityConfig> = None;
    let mut cors: Option<CorsConfig> = None;
    let mut rate_limit: Option<RateLimitConfig> = None;
    let mut section = Section::Tre;

    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line == "[[media.mounts]]" {
            section = Section::MediaMount;
            media_mounts.push(MediaMountConfig {
                prefix: String::new(),
                root: base_dir.to_path_buf(),
                segments: None,
                allow: Vec::new(),
                cache_control: "no-store".to_owned(),
            });
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = match line {
                "[tre]" => Section::Tre,
                "[security]" => {
                    security.get_or_insert(SecurityConfig {
                        enabled: true,
                        csp: None,
                        hsts_max_age_secs: Some(31_536_000),
                    });
                    Section::Security
                }
                "[cors]" => {
                    cors.get_or_insert(CorsConfig {
                        allow_origins: Vec::new(),
                        allow_credentials: false,
                    });
                    Section::Cors
                }
                "[rate_limit]" => {
                    rate_limit.get_or_insert(RateLimitConfig {
                        max_requests: 120,
                        window_secs: 60,
                    });
                    Section::RateLimit
                }
                _ => Section::Other,
            };
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let raw_val = v.trim();
        let val = raw_val
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| raw_val.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(raw_val)
            .to_owned();

        match section {
            Section::Tre => {
                if val.is_empty() {
                    continue;
                }
                match key {
                    "cli" => cli = Some(val),
                    "runtime" => runtime = Some(val),
                    _ => {}
                }
            }
            Section::MediaMount => {
                if let Some(mount) = media_mounts.last_mut() {
                    match key {
                        "prefix" => mount.prefix = val,
                        "root" => {
                            let p = PathBuf::from(&val);
                            mount.root = if p.is_absolute() { p } else { base_dir.join(p) };
                        }
                        "segments" if !val.is_empty() => mount.segments = Some(val),
                        "allow" => mount.allow = parse_toml_string_array(raw_val),
                        "cache_control" if !val.is_empty() => mount.cache_control = val,
                        _ => {}
                    }
                }
            }
            Section::Security => {
                if let Some(cfg) = security.as_mut() {
                    match key {
                        "enabled" => cfg.enabled = raw_val == "true",
                        "csp" if !val.is_empty() => cfg.csp = Some(val),
                        "hsts_max_age_secs" => cfg.hsts_max_age_secs = raw_val.parse().ok(),
                        _ => {}
                    }
                }
            }
            Section::Cors => {
                if let Some(cfg) = cors.as_mut() {
                    match key {
                        "allow_origins" => cfg.allow_origins = parse_toml_string_array(raw_val),
                        "allow_credentials" => cfg.allow_credentials = raw_val == "true",
                        _ => {}
                    }
                }
            }
            Section::RateLimit => {
                if let Some(cfg) = rate_limit.as_mut() {
                    match key {
                        "max_requests" => {
                            if let Ok(n) = raw_val.parse() {
                                cfg.max_requests = n;
                            }
                        }
                        "window_secs" => {
                            if let Ok(n) = raw_val.parse() {
                                cfg.window_secs = n;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Section::Other => {}
        }
    }

    ProjectPin {
        source_path: source_path.to_path_buf(),
        cli,
        runtime,
        media_mounts,
        security,
        cors,
        rate_limit,
    }
}

pub fn check_pin(start: &Path) -> Result<Option<ProjectPin>, String> {
    let Some(pin) = find_pin(start) else {
        return Ok(None);
    };
    if let Some(expected_cli) = &pin.cli {
        if expected_cli != CLI_VERSION {
            let exe = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "tre".to_owned());
            return Err(format!(
                "version mismatch: {} pins cli = \"{}\", but active executable ({}) is tre {}\n\
                 Hint: run the project-local ./tre binary or install tre-cli {} before building dist.",
                pin.source_path.display(),
                expected_cli,
                exe,
                CLI_VERSION,
                expected_cli,
            ));
        }
    }
    if let Some(expected_runtime) = &pin.runtime {
        if expected_runtime != RUNTIME_VERSION {
            return Err(format!(
                "runtime mismatch: {} pins runtime = \"{}\", but this tre binary is built against Gióng {}\n\
                 Hint: rebuild tre against Gióng {} or update [tre] runtime in tre.toml.",
                pin.source_path.display(),
                expected_runtime,
                RUNTIME_VERSION,
                expected_runtime,
            ));
        }
    }
    Ok(Some(pin))
}

pub fn print_diagnostics(start: &Path) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "tre".to_owned());
    println!("executable : {exe}");
    println!("cli        : {CLI_VERSION}");
    println!("compiler   : {CLI_VERSION}");
    println!("runtime    : giong {RUNTIME_VERSION}");
    println!("driver     : {}", platform_driver());

    match find_pin(start) {
        Some(pin) => {
            println!("pin file   : {}", pin.source_path.display());
            if let Some(cli) = &pin.cli {
                let status = if cli == CLI_VERSION { "ok" } else { "MISMATCH" };
                println!("pin cli    : {cli} ({status})");
            }
            if let Some(rt) = &pin.runtime {
                let status = if rt == RUNTIME_VERSION { "ok" } else { "MISMATCH" };
                println!("pin runtime: {rt} ({status})");
            }
            if pin.media_mounts.is_empty() {
                println!("media mount: none");
            } else {
                for mount in &pin.media_mounts {
                    let exists = if mount.root.is_dir() { "exists" } else { "pending" };
                    println!(
                        "media mount: {} -> {} ({exists}) segments={} allow=[{}] cache=\"{}\"",
                        mount.normalized_prefix(),
                        mount.root.display(),
                        mount.segments.as_deref().unwrap_or("<root-only>"),
                        mount.allow.join(", "),
                        mount.cache_control,
                    );
                }
            }
            if let Some(sec) = &pin.security {
                println!(
                    "security   : enabled={} hsts={:?}",
                    sec.enabled, sec.hsts_max_age_secs
                );
            }
            if let Some(cors) = &pin.cors {
                println!(
                    "cors       : origins=[{}] credentials={}",
                    cors.allow_origins.join(", "),
                    cors.allow_credentials
                );
            }
            if let Some(rl) = &pin.rate_limit {
                println!(
                    "rate_limit : {} req / {}s",
                    rl.max_requests, rl.window_secs
                );
            }
            check_pin(start).map(|_| ())
        }
        None => {
            println!("pin file   : none (add tre.toml with [tre] cli = \"{CLI_VERSION}\" to lock project version)");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tre_toml_cli_and_runtime_pins() {
        let content = r#"
            [tre]
            cli = "1.0.0"
            runtime = "1.6.41" # pinned giong
        "#;
        let pin = parse_pin(Path::new("/tmp/app/tre.toml"), content);
        assert_eq!(pin.cli.as_deref(), Some("1.0.0"));
        assert_eq!(pin.runtime.as_deref(), Some("1.6.41"));
        assert!(pin.media_mounts.is_empty());
    }

    #[test]
    fn parses_declarative_media_mounts_from_tre_toml() {
        let content = r#"
            [tre]
            cli = "1.1.1"

            [[media.mounts]]
            prefix = "/media/runs"
            root = "runs"
            segments = "{hex32}/{version}"
            allow = ["cut.mp4", "poster.jpg"]
            cache_control = "private, max-age=3600"
        "#;
        let pin = parse_pin(Path::new("/tmp/app/tre.toml"), content);
        assert_eq!(pin.media_mounts.len(), 1);
        let m = &pin.media_mounts[0];
        assert_eq!(m.prefix, "/media/runs");
        assert_eq!(m.root, PathBuf::from("/tmp/app/runs"));
        assert_eq!(m.segments.as_deref(), Some("{hex32}/{version}"));
        assert_eq!(m.allow, vec!["cut.mp4".to_owned(), "poster.jpg".to_owned()]);
        assert_eq!(m.cache_control, "private, max-age=3600");
    }

    #[test]
    fn parses_security_cors_and_rate_limit_from_tre_toml() {
        let content = r#"
            [tre]
            cli = "1.2.0"

            [security]
            enabled = true
            csp = "default-src 'self'"
            hsts_max_age_secs = 86400

            [cors]
            allow_origins = ["https://app.example.com"]
            allow_credentials = true

            [rate_limit]
            max_requests = 60
            window_secs = 30
        "#;
        let pin = parse_pin(Path::new("/tmp/app/tre.toml"), content);
        let sec = pin.security.expect("security section");
        assert!(sec.enabled);
        assert_eq!(sec.csp.as_deref(), Some("default-src 'self'"));
        assert_eq!(sec.hsts_max_age_secs, Some(86400));
        let cors = pin.cors.expect("cors section");
        assert_eq!(cors.allow_origins, vec!["https://app.example.com".to_owned()]);
        assert!(cors.allow_credentials);
        let rl = pin.rate_limit.expect("rate_limit section");
        assert_eq!(rl.max_requests, 60);
        assert_eq!(rl.window_secs, 30);
    }

    #[test]
    fn check_pin_rejects_mismatched_cli_version() {
        let dir = std::env::temp_dir().join(format!("tre-pin-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        fs::write(dir.join("tre.toml"), "[tre]\ncli = \"0.1.0\"\n").unwrap();
        let err = check_pin(&dir).unwrap_err();
        assert!(err.contains("pins cli = \"0.1.0\""));
        assert!(err.contains(CLI_VERSION));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_pin_rejects_mismatched_runtime_version() {
        let dir = std::env::temp_dir().join(format!("tre-rt-pin-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        fs::write(
            dir.join("tre.toml"),
            format!("[tre]\ncli = \"{CLI_VERSION}\"\nruntime = \"1.0.0\"\n"),
        )
        .unwrap();
        let err = check_pin(&dir).unwrap_err();
        assert!(err.contains("pins runtime = \"1.0.0\""));
        assert!(err.contains(RUNTIME_VERSION));
        let _ = fs::remove_dir_all(&dir);
    }
}
