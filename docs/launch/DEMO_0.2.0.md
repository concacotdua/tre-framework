# Tre Dots walkthrough

Use a local Tre Dots database and run `tre dev --inspect`. Keep the desktop
viewport at 1440 × 900 for capture. The optional note body can contain
240 characters.

| Time | On screen |
| --- | --- |
| 0–5 s | Show the Tre Dots notebook and its Bụi Tre palette. |
| 5–14 s | Save `Ship Tre Dots` with a short note body. |
| 14–20 s | Filter the DataTable, open the new row and show its persisted body. |
| 20–30 s | Start a five-second Tre Dev capture and reopen the note. Open its trace and follow the TSX handler link. |

## Documentation preview and Pages

From the Tre checkout, run `sh scripts/build-docs.sh target/docs-preview` and
`python3 -m http.server 8088 --bind 127.0.0.1 --directory target/docs-preview`.
The site includes Install, Quickstart and Tre UI, and uses the UI kit's tokens.

The live site uses the root of the `gh-pages` branch. Build the static site
with the command above, and publish only that output and its license to
the branch. The site links contributors to a local PostgreSQL demo.
[Tre Docs](https://concacotdua.github.io/tre-framework/) · [GitHub Pages publishing source](https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site)
