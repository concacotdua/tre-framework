use std::{fs, io, path::Path};

const POSTGRES: &[(&str, &str)] = &[
    (".gitignore", include_str!("../embedded/starters/postgres/.gitignore")),
    ("README.md", include_str!("../embedded/starters/postgres/README.md")),
    ("src/context.ts", include_str!("../embedded/starters/postgres/src/context.ts")),
    ("src/routes/layout.tsx", include_str!("../embedded/starters/postgres/src/routes/layout.tsx")),
    ("src/routes/dots.css", include_str!("../embedded/starters/postgres/src/routes/dots.css")),
    ("src/routes/index.tsx", include_str!("../embedded/starters/postgres/src/routes/index.tsx")),
    ("src/routes/notes/layout.tsx", include_str!("../embedded/starters/postgres/src/routes/notes/layout.tsx")),
    ("src/routes/notes/index.tsx", include_str!("../embedded/starters/postgres/src/routes/notes/index.tsx")),
    ("src/routes/notes/[id].tsx", include_str!("../embedded/starters/postgres/src/routes/notes/[id].tsx")),
    ("migrations/001_notes.sql", include_str!("../embedded/starters/postgres/migrations/001_notes.sql")),
    ("src/routes/login.tsx", include_str!("../embedded/starters/postgres/src/routes/login.tsx")),
    ("src/routes/logout.tsx", include_str!("../embedded/starters/postgres/src/routes/logout.tsx")),
    ("migrations/002_sessions.sql", include_str!("../embedded/starters/postgres/migrations/002_sessions.sql")),
    ("test/fixtures.sql", include_str!("../embedded/starters/postgres/test/fixtures.sql")),
    ("test/browser.mjs", include_str!("../embedded/starters/postgres/test/browser.mjs")),
];

const MINIMAL: &[(&str, &str)] = &[
    (".gitignore", "dist/\n.tre/\n*.log\n"),
    (
        "tre.toml",
        concat!("[tre]\ncli = \"", env!("CARGO_PKG_VERSION"), "\"\n\n[security]\nenabled = true\n"),
    ),
    (
        "src/routes/index.tsx",
        "export default function Home() {\n  return (\n    <main>\n      <h1>Tre Framework</h1>\n      <p>Server-first TSX on Gióng with hybrid client islands.</p>\n    </main>\n  );\n}\n",
    ),
    (
        "README.md",
        "# Tre Minimal Starter\n\n```sh\ntre test\ntre dev\ntre build src/routes dist --docker\n```\n",
    ),
];

pub fn init_minimal(root: &Path) -> io::Result<()> {
    write_starter_files(root, MINIMAL)
}

pub fn init_postgres(root: &Path) -> io::Result<()> {
    write_starter_files(root, POSTGRES)
}

fn write_starter_files(root: &Path, files: &[(&str, &str)]) -> io::Result<()> {
    use std::io::Write;

    // Claim only a new directory. Never truncate an existing app file.
    fs::create_dir(root).map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", root.display())))?;
    for (name, content) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().expect("starter file parent"))?;
        fs::OpenOptions::new().write(true).create_new(true).open(path)?.write_all(content.as_bytes())?;
    }
    Ok(())
}
