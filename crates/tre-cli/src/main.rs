use std::path::Path;
use std::process;

use tre_cli::{build_project_with_typegen, StyleDelivery, check_project, explain_code, generate_error_docs, run_dev_server_with_inspect, run_release_server};

use tre_cli::pin;

mod auth;
mod doctor;
mod task_board;
mod starter;

const DEV_USAGE: &str = "Usage: tre dev [--inspect] [--mcp <addr>] [routes_dir] [addr]\n  Defaults: src/routes, 127.0.0.1:8080\n  --inspect shows Tre Dev on loopback; export TRE_MCP_TOKEN for Tre Dev tools over MCP.";

fn dev(args: &[String]) -> std::io::Result<()> {
    if args.len() == 1 && matches!(args[0].as_str(), "-h" | "--help") {
        println!("{DEV_USAGE}");
        return Ok(());
    }

    let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidInput, DEV_USAGE);
    let mut args = args.iter().map(String::as_str);
    let mut positionals = Vec::new();
    let mut inspect = false;
    let mut mcp = None;
    while let Some(arg) = args.next() {
        match arg {
            "--inspect" if !inspect => inspect = true,
            "--mcp" if mcp.is_none() => {
                mcp = Some(args.next().filter(|value| !value.starts_with('-')).ok_or_else(invalid)?);
            }
            _ if !arg.starts_with('-') => positionals.push(arg),
            _ => return Err(invalid()),
        }
    }
    if positionals.len() > 3 || (positionals.len() == 3 && mcp.is_some()) {
        return Err(invalid());
    }
    let root = positionals.first().copied().unwrap_or("src/routes");
    let addr = positionals.get(1).copied().unwrap_or("127.0.0.1:8080");
    let mcp = mcp.or_else(|| positionals.get(2).copied());
    run_dev_server_with_inspect(Path::new(root), addr, mcp, inspect)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("help");

    match cmd {
        "version" | "--version" | "-V" => println!("tre {}", env!("CARGO_PKG_VERSION")),
        "init" => {
            let (dir, template) = match &args[2..] {
                [dir] => (dir.as_str(), "postgres"),
                [dir, flag, tpl] if flag == "--template" => (dir.as_str(), tpl.as_str()),
                [flag, tpl, dir] if flag == "--template" => (dir.as_str(), tpl.as_str()),
                _ => {
                    eprintln!("tre init failed: usage: tre init <new-app-dir> [--template minimal|postgres]");
                    process::exit(1);
                }
            };
            let result = match template {
                "postgres" => starter::init_postgres(Path::new(dir)),
                "minimal" => starter::init_minimal(Path::new(dir)),
                other => Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unknown template `{other}` (expected `minimal` or `postgres`)"),
                )),
            };
            if let Err(error) = result {
                eprintln!("tre init failed: {error}");
                process::exit(1);
            }
            println!("Created {dir} from the `{template}` starter. Run `tre test` or `tre dev` to get started.");
        }
        "dev" => {
            if let Err(e) = dev(&args[2..]) {
                eprintln!("tre dev failed: {e}");
                process::exit(1);
            }
        }
        "doctor" => {
            if let Err(error) = doctor::run(&args[2..]) {
                eprintln!("tre doctor: {error}");
                process::exit(1);
            }
        }
        "serve" => {
            let out = args.get(2).map(String::as_str).unwrap_or("dist");
            let addr = args.get(3).map(String::as_str).unwrap_or("127.0.0.1:8080");
            let result = match args.get(4).map(String::as_str) {
                Some("task-board") => task_board::serve(Path::new(out), addr),
                None => run_release_server(Path::new(out), addr),
                Some(app) => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                    format!("unknown release application `{app}`"))),
            };
            if let Err(error) = result {
                eprintln!("tre serve failed: {error}");
                process::exit(1);
            }
        }
        "auth" => {
            if let Err(error) = auth::run(&args[2..]) {
                eprintln!("tre auth: {error}");
                process::exit(1);
            }
        }
        "migrate" => {
            let result = match &args[2..] {
                [target] if target == "task-board" => task_board::migrate(),
                [flag, file] if flag == "--file" => migrate_file(Path::new(file)),
                _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                    "usage: tre migrate --file <migration.sql> (or tre migrate task-board)")),
            };
            if let Err(error) = result {
                eprintln!("tre migrate failed: {error}");
                process::exit(1);
            }
        }
        "check" => {
            let root = args.get(2).map(String::as_str).unwrap_or("src/routes");
            match check_project(Path::new(root)) {
                Ok(mods) => {
                    println!("tre check: {} route module(s) verified clean", mods.len());
                }
                Err(errs) => {
                    for e in errs {
                        eprintln!("{}", e.explain());
                    }
                    process::exit(1);
                }
            }
        }
        "routes" => {
            let root = args.get(2).map(String::as_str).unwrap_or("src/routes");
            match check_project(Path::new(root)) {
                Ok(mods) => {
                    println!("{:<28} {:<12} {}", "ROUTE", "METHODS", "MODULE");
                    for m in &mods {
                        let methods = if m.output.has_action { "GET, POST" } else { "GET" };
                        println!("{:<28} {:<12} {}", m.route_pattern, methods, m.output.module_path);
                    }
                    println!("\n{} route(s) in {}", mods.len(), root);
                }
                Err(errs) => {
                    for e in errs {
                        eprintln!("{}", e.explain());
                    }
                    process::exit(1);
                }
            }
        }
        "build" => {
            let mut positionals = Vec::new();
            let mut delivery = StyleDelivery::InlineSmall;
            let mut emit_docker = false;
            for arg in args[2..].iter().map(String::as_str) {
                match arg {
                    "--css=inline-small" => delivery = StyleDelivery::InlineSmall,
                    "--css=external" => delivery = StyleDelivery::External,
                    "--docker" => emit_docker = true,
                    path if !path.starts_with('-') && positionals.len() < 2 => positionals.push(path),
                    _ => {
                        eprintln!("usage: tre build [routes_dir] [out_dir] [--css=inline-small|--css=external] [--docker]");
                        process::exit(1);
                    }
                }
            }
            let src = positionals.first().copied().unwrap_or("src/routes");
            let out = positionals.get(1).copied().unwrap_or("dist");
            if let Err(err) = pin::check_pin(Path::new(src)) {
                eprintln!("tre build blocked: {err}");
                process::exit(1);
            }
            match build_project_with_typegen(Path::new(src), Path::new(out), delivery) {
                Ok(artifact) => {
                    println!(
                        "tre build: {} route(s), {} QRL asset(s) written to {out}",
                        artifact.manifest.routes.len(),
                        artifact.assets.len()
                    );
                    if emit_docker {
                        match tre_cli::docker::write_docker_pack(Path::new(out)) {
                            Ok((df, _)) => println!("tre build: wrote container packaging to {}", df.display()),
                            Err(e) => {
                                eprintln!("tre build --docker failed: {e}");
                                process::exit(1);
                            }
                        }
                    }
                }
                Err(errs) => {
                    for e in errs {
                        eprintln!("{}", e.explain());
                    }
                    process::exit(1);
                }
            }
        }
        "explain" => {
            let code = args.get(2).map(String::as_str).unwrap_or("");
            match explain_code(code) {
                Some(text) => println!("{text}"),
                None => {
                    eprintln!("unknown Tre code `{code}` (expected e.g. TRE-Q0101)");
                    process::exit(1);
                }
            }
        }
        "gen-docs" => {
            let out = args.get(2).map(String::as_str).unwrap_or("docs/errors");
            match generate_error_docs(Path::new(out)) {
                Ok(n) => println!("generated {n} error docs in {out}"),
                Err(e) => {
                    eprintln!("gen-docs failed: {e}");
                    process::exit(1);
                }
            }
        }
        "llms-txt" => {
            println!("{}", tre_mcp::LLMS_TXT);
        }
        "test" => {
            let root = args.get(2).map(String::as_str).unwrap_or("src/routes");
            match tre_cli::test_runner::run_in_memory_tests(Path::new(root)) {
                Ok(summary) => {
                    println!(
                        "tre test: PASS ({} route(s) verified, {} static SSR page(s) rendered in-memory, {} media mount(s) validated in {}ms)",
                        summary.routes_checked,
                        summary.ssr_rendered,
                        summary.media_mounts_checked,
                        summary.elapsed_ms,
                    );
                }
                Err(e) => {
                    eprintln!("tre test failed: {e}");
                    process::exit(1);
                }
            }
        }
        "typegen" => {
            let root = args.get(2).map(String::as_str).unwrap_or("src/routes");
            let out = args.get(3).map(std::path::PathBuf::from)
                .unwrap_or_else(|| tre_cli::typegen::default_typegen_path(Path::new(root)));
            match tre_cli::typegen::write_route_types(Path::new(root), &out) {
                Ok(n) => println!("tre typegen: wrote typed declarations for {n} route(s) to {}", out.display()),
                Err(e) => {
                    eprintln!("tre typegen failed: {e}");
                    process::exit(1);
                }
            }
        }
        _ => {
            println!("Tre Framework CLI (`tre`)\nUsage:\n  tre --version\n  tre init <new-app-dir> [--template minimal|postgres]\n  tre dev [--inspect] [--mcp <addr>] [routes_dir] [addr]\n  tre serve <out_dir> [addr] [task-board]\n  tre migrate --file <migration.sql>\n  tre migrate task-board\n  tre auth create <email> [--password-stdin]\n  tre check <routes_dir>\n  tre typegen [routes_dir] [out_file]\n  tre test [routes_dir]\n  tre doctor --no-js [routes_dir]\n  tre build [routes_dir] [out_dir] [--css=inline-small|--css=external] [--docker]\n  tre explain <TRE-Qxxxx>\n  tre gen-docs [out_dir]\n  tre llms-txt\n\nSet TRE_MCP_ADDR and TRE_MCP_TOKEN to enable the release MCP listener.");
        }
    }
}

fn migrate_file(path: &Path) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    use tre_router::postgres::{Client, Config};

    let sql = std::fs::read_to_string(path)
        .map_err(|error| Error::new(error.kind(), format!("{}: {error}", path.display())))?;
    let url = std::env::var("TRE_DATABASE_URL")
        .map_err(|_| Error::new(ErrorKind::InvalidInput, "set TRE_DATABASE_URL for migrations"))?;
    let config = Config::from_url(&url)
        .map_err(|_| Error::new(ErrorKind::InvalidInput, "invalid TRE_DATABASE_URL"))?;

    giong::block_on(async move {
        let client = Client::connect(&config).await?;
        client.batch_execute(&sql).await
    }).map_err(Error::other)
}
