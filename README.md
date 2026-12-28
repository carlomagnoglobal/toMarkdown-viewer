# toMarkdown-viewer

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)
[![Rust](https://img.shields.io/badge/Rust-1.98+-ce422b?logo=rust)](https://www.rust-lang.org/)
[![Node.js](https://img.shields.io/badge/Node.js-18+-339933?logo=node.js)](https://nodejs.org/)

Desktop Markdown vault viewer for [toMarkdownMCP](https://github.com/carlomagnoglobal/toMarkdownMCP).

A cross-platform Tauri application that provides a beautiful, feature-rich viewer for exploring Markdown vaults with advanced features including:

- **Multi-tab interface** with keyboard shortcuts and navigation
- **Recycle bin** for safe file deletion with configurable retention
- **Clipboard operations** with multiple encoding formats (Base64, Hex, Markdown)
- **Image zoom** with pan capability (1x to 15x magnification)
- **Images**: PNG, JPEG, GIF, WebP, AVIF, SVG, BMP, ICO, TIFF, JPEG XL and Photoshop (.psd, .psb), also inside notes, with a clear message when a file is damaged. On Linux, HEIC and often AVIF need `heif-dec` (`sudo apt install libheif-examples libheif-plugin-libde265`)
- **Fonts** (.ttf, .otf, .woff, .woff2): sample text in several sizes and all their characters
- **Syntax highlighting** for code files
- **Rich text (RTF) and web page (HTML) editors** with formatting toolbars; the original file is backed up before the first save
- **Readers** for PDF, EPUB, KEPUB, AZW, AZW3, MOBI, FB2, CBZ, CBR, CB7 and CBT. PostScript (.ps, .eps) needs [Ghostscript](https://ghostscript.com/), and CHM and KFX need [Calibre](https://calibre-ebook.com/), KFX also its KFX Input plugin. Books with DRM cannot be opened
- **Reading mode** (F9): whole pages instead of scrolling, for texts, PDF files, e-books and comics. One page in a vertical window; one, two or three in a horizontal one
- **Word and OpenDocument text** (.doc, .docx, .docm, .dot, .dotx, .dotm, .odt, .ott) through [LibreOffice](https://www.libreoffice.org/), and **DVI** through dvipdfmx (`sudo apt install texlive-binaries texlive-fonts-recommended`)
- **Tool bars for each kind of text**: Notepad menus for plain text, a tree view and source for XML, LaTeX, and code with an outline
- **DjVu** scans (.djvu, .djv) with selectable text, and DjVu-XML text files as pages, and **SVG** drawings with an XML source editor
- **Diagrams, drawn without internet**: Mermaid, PlantUML (with C4), Graphviz (DOT), D2 and Excalidraw, plus GitHub's `geojson`, `topojson`, `stl` and `math` blocks. In notes and as files (.mmd, .puml, .gv, .dot, .d2, .excalidraw, .excalidraw.md, .geojson, .topojson), with zoom, full screen, a live preview while you type, templates to insert, and copying or saving as PNG or SVG
- **Maps**, also embedded in notes: GeoJSON, TopoJSON, GPX tracks, KML and KMZ, GML and WKT, on a world map that is part of the app. Coordinates in Web Mercator and UTM are converted; those of other systems are drawn without the world
- **Scientific data**: HDF5, NetCDF (classic, NetCDF-4 and its text form CDL) and FITS. What is in the file as a list, and each part as a picture or line, as values and with its notes, with sliders for more dimensions
- **E-mail, calendars and contacts**: messages (.eml, .emlx, Outlook .msg) and mailboxes (.mbox) with their text, pictures, attachments and headers; calendars (.ics, .vcs) as a month with events, tasks and what repeats; contacts (.vcf) with photos. Scripts in messages never run, and pictures from the internet are only loaded when you ask
- **3D models and CAD drawings**, also embedded in notes: STL, OBJ (with its .mtl), glTF and GLB, COLLADA (.dae), FBX, 3DS, 3MF, PLY, G-code, STEP, IGES and DXF (text form), to turn, zoom, see as wireframe and save as a picture. Of Blender files, the preview saved in them
- **Tables**: spreadsheets (.xlsx, .xlsm, .xlsb, .xls, .ods), CSV, TSV, PSV, JSON Lines, fixed-width and ARFF text (also packed, as .csv.gz), SQLite databases, Parquet, ORC, Avro, Arrow and Feather files, NumPy arrays (.npy, .npz) and Hadoop's .seq, with a row filter; large files open a page at a time
- **Archives and packages**: ZIP, 7z, RAR, TAR and CPIO, also packed with gzip, bzip2, xz, LZMA or zstd; .jar, .apk, .deb, .rpm, .msi, .pkg and disc images (.iso). See what is inside, open a file or extract all. A note tells when a file is not what its name says. Of a macOS .dmg, only its parts are listed; archives with a password need their own app
- **Programs** (.exe, .dll, .so, .dylib, .wasm): their processor, libraries, sections and functions. They are never run
- **Data files as a tree**: CBOR, MessagePack, BSON, Protocol Buffers (with the names of a .desc file in the same folder), property lists, Python pickles and Java objects. Pickles and Java objects are only read, never loaded, so nothing in them can run
- **Jupyter notebooks** (.ipynb) with their text, code, results and pictures
- **Source code** in more than 200 languages and template formats, with colors
- **Video and audio** (.mp4, .webm, .mkv, .mov, .avi, .mpeg, .mp3, .wav and more), as far as the system has the codecs, with a clear message when there is nothing to play
- **Playlists** (.m3u, .m3u8, .pls): their tracks in order; the ones on your computer play in the app, and the text can be edited
- **Subtitles** (.srt, .vtt, .ass, .ssa, .ttml, .dfxp, .itt, .smi, .scc, .sbv): every text with its times, speaker, colors and styles; the source can be edited
- **Sheet music** in ABC notation (.abc, and `abc` blocks in notes) and MusicXML (.musicxml, .mxl). LilyPond files (.ly) open as source
- **Web archives** (.mht, .mhtm, .mhtml) with their pictures, read and edited like web pages
- **Wiki pages** in MediaWiki's wikitext (.wiki, .wikitext, .mediawiki, .mw): headings, lists, tables, links between pages, references and conditions, with a preview next to the source. Templates are shown by their name and values, as their look is in the wiki, not in the file
- **LaTeX** (.tex, .ltx, .bib): a finished page with formulas, tables, references and citations, without TeX installed; the source with a live preview, completion and a check for mistakes; and the real PDF with a list of problems (needs TeX)
- **DocLang** ([doclang.ai](https://www.doclang.ai)) documents (.dclg, .dclx packages, and .xml files with DocLang in them): a finished page with headings, lists, tables with joined cells, pictures, charts, formulas, code, forms and transcripts; the source with a live preview, a tool bar, completion and a check for mistakes. Saving a package keeps everything else in it
- **Text files** (.txt) open as what they hold: plain text, Markdown, a wiki page, LaTeX or a table (CSV, TSV). **As: …** in the tool bar changes it
- **Task lists**: write `- [ ] text` for a task and `- [x] text` for a done one, or use the ☑ Task button. Click a box to tick it or clear it; the file is saved
- **Left bar tabs** for vaults, files, the contents of the open document, recent files, search, tags and tasks
- **Vault search** like [Obsidian's](https://obsidian.md/help/plugins/search) (Ctrl+Shift+F): `OR`, `-`, "exact text", `/regex/`, `[property:value]`, and `file:`, `path:`, `tag:`, `line:`, `block:`, `section:` and `task:` operators, with sorting, search terms explained in plain words, and `query` blocks that show results inside a note
- **Move files and folders** to another folder of the vault (Ctrl+Shift+M): one or several, with their links updated, nothing ever replaced, and Undo
- **Rename files and folders** (F2, in the File menu and in the menu of the left bar), with the links to them updated, and Undo
- **File type settings** to choose how each extension opens
- **Vault graphs**: links between notes, words used together, tags, properties with the values notes share, and AI tokens
- **Dark/Light/Sepia themes** with full keyboard navigation
- **Advanced file operations** including search, preview, and recent files

## Installation

### macOS
```bash
# Apple Silicon
wget https://github.com/carlomagnoglobal/toMarkdown-viewer/releases/download/gui-v0.6.9/toMarkdown.Viewer_0.6.9_aarch64.dmg
open toMarkdown.Viewer_0.6.9_aarch64.dmg

# Intel
wget https://github.com/carlomagnoglobal/toMarkdown-viewer/releases/download/gui-v0.6.9/toMarkdown.Viewer_0.6.9_x64.dmg
open toMarkdown.Viewer_0.6.9_x64.dmg
```
The app is unsigned, so macOS Gatekeeper will block it on first launch. Right-click
the app in Finder and choose **Open** to bypass this once.

### Windows
Download and run the installer from the
[latest release](https://github.com/carlomagnoglobal/toMarkdown-viewer/releases/latest):
`toMarkdown.Viewer_0.6.9_x64-setup.exe` (or the `.msi`).

### Linux
Download from the
[latest release](https://github.com/carlomagnoglobal/toMarkdown-viewer/releases/latest):
`.deb`, `.AppImage`, or `.rpm`, matching your distribution.

### With Cargo
If you use Rust, install it straight from this repository. It needs Rust 1.98+ and compiles for several minutes:
```bash
cargo install --git https://github.com/carlomagnoglobal/toMarkdown-viewer --tag gui-v0.6.9 --locked
```
Then start it with `to_markdown_gui`. On Debian and Ubuntu, install these first:
```bash
sudo apt install build-essential libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev libxdo-dev libssl-dev
```
On Linux, audio and video files may not play in an app installed this way; the installers above include what they need.

The `to_markdown_gui` package on crates.io is an older version (0.6.4): newer ones are larger than crates.io allows.

### Docker
Run toMarkdown Viewer in Docker with browser-based access (works on any OS):
```bash
docker run -d -p 127.0.0.1:6080:6080 --name tomarkdown-viewer carlomagnoglobal/tomarkdown-viewer
```
Then open http://localhost:6080 in your browser. The app runs headless with a virtual X display, accessible via noVNC.

`127.0.0.1` keeps it private to your computer. There is no password by default, so do not leave it out unless you set one: anyone on your network could use the app and the files in it.

To set a password, or to use a native VNC client on `localhost:5900` (which needs one):
```bash
docker run -d -p 127.0.0.1:6080:6080 -p 127.0.0.1:5900:5900 -e VNC_PASSWORD=secret12 --name tomarkdown-viewer carlomagnoglobal/tomarkdown-viewer
```
VNC only uses the first 8 characters of the password, and does not encrypt the connection. To reach the app from another computer, use a VPN or an SSH tunnel.

To work with your own notes, share their folder with `-v /path/to/vault:/vault` and open `/vault` in the app.

Stop the container:
```bash
docker stop tomarkdown-viewer
```

## Building from Source

### Requirements
- Rust 1.98+ (via [rustup](https://rustup.rs/))
- Node.js 18+
- Tauri CLI: `npm install -g @tauri-apps/cli@next`

### Build
```bash
git clone https://github.com/carlomagnoglobal/toMarkdown-viewer.git
cd toMarkdown-viewer

# Install dependencies
npm install

# Build desktop app
npm run tauri build
```

Binary will be in `src-tauri/target/release/bundle/`.

## Development

### Run in dev mode
```bash
npm run tauri dev
```

### Run tests
```bash
cargo test -p to_markdown_gui
```

### Generate release bundle
```bash
npm run tauri build --release
```

### Bumping the version

To bump the version consistently across all files (Cargo.toml, package.json, tauri.conf.json, README.md, package-lock.json):

```bash
scripts/bump-version.sh 0.6.5
```

This updates the version, syncs `package-lock.json`, and prints next steps (review changes, test, and commit). **Note**: you must run `cargo build` once after bumping to refresh `Cargo.lock`.

## Version Compatibility

| Viewer | toMarkdownMCP |
|--------|---------------|
| 0.6.9  | ≥0.1.0        |
| 0.6.8  | ≥0.1.0        |
| 0.6.7  | ≥0.1.0        |
| 0.6.6  | ≥0.1.0        |
| 0.6.5  | ≥0.1.0        |
| 0.6.4  | ≥0.1.0        |
| 0.6.3  | ≥0.1.0        |
| 0.6.2  | ≥0.1.0        |
| 0.6.1  | ≥0.1.0        |
| 0.6.0  | ≥0.1.0        |
| 0.5.1  | ≥0.1.0        |
| 0.5.0  | ≥0.1.0        |

## Architecture

- **Backend**: Rust (Tauri 2) with SQLite vault indexing
- **Frontend**: TypeScript + HTML/CSS with vanilla JS
- **Core Dependencies**: syntect, pulldown-cmark, tauri, rusqlite

## License

MIT — See [LICENSE](./LICENSE) file.

## Contributing

Contributions welcome! Please open issues for bugs or feature requests.

## Related Projects

- [toMarkdownMCP](https://github.com/carlomagnoglobal/toMarkdownMCP) — Markdown conversion toolkit (CLI + MCP server)
- [toMarkdownMCP on crates.io](https://crates.io/crates/to_markdown_mcp)
