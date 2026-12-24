use std::{fs, io, path::Path};

const POSTGRES: &[(&str, &str)] = &[
    (".gitignore", include_str!("../../../starters/postgres/.gitignore")),
    ("README.md", include_str!("../../../starters/postgres/README.md")),
    ("src/context.ts", include_str!("../../../starters/postgres/src/context.ts")),
    ("src/routes/layout.tsx", include_str!("../../../starters/postgres/src/routes/layout.tsx")),
    ("src/routes/dots.css", include_str!("../../../starters/postgres/src/routes/dots.css")),
    ("src/routes/index.tsx", include_str!("../../../starters/postgres/src/routes/index.tsx")),
    ("src/routes/notes/layout.tsx", include_str!("../../../starters/postgres/src/routes/notes/layout.tsx")),
    ("src/routes/notes/index.tsx", include_str!("../../../starters/postgres/src/routes/notes/index.tsx")),
    ("src/routes/notes/[id].tsx", include_str!("../../../starters/postgres/src/routes/notes/[id].tsx")),
    ("migrations/001_notes.sql", include_str!("../../../starters/postgres/migrations/001_notes.sql")),
    ("test/browser.mjs", include_str!("../../../starters/postgres/test/browser.mjs")),
];

pub fn init_postgres(root: &Path) -> io::Result<()> {
    use std::io::Write;

    // Claim only a new directory. Never truncate an existing app file.
    fs::create_dir(root).map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", root.display())))?;
    for (name, content) in POSTGRES {
        let path = root.join(name);
        fs::create_dir_all(path.parent().expect("starter file parent"))?;
        fs::OpenOptions::new().write(true).create_new(true).open(path)?.write_all(content.as_bytes())?;
    }
    Ok(())
}
