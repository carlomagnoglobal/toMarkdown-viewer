# toMarkdown Viewer — User Guide

toMarkdown Viewer is the desktop app for reading, editing, and organizing Markdown notes and Obsidian-style vaults — and for converting anything else (PDF, DOCX, XLSX, EPUB, web pages, …) into Markdown. This guide covers everyday use; to install the app see [INSTALL.md](INSTALL.md), and for architecture/build details see [GUI.md](GUI.md).

## Contents

1. [Getting started](#getting-started)
2. [Opening files and vaults](#opening-files-and-vaults)
3. [Reading view](#reading-view)
4. [Localizing external links](#localizing-external-links)
5. [Editing](#editing)
6. [Dropping files into notes](#dropping-files-into-notes)
7. [Importing & converting (files and URLs)](#importing--converting-files-and-urls)
8. [Search, tags, and tasks](#search-tags-and-tasks)
9. [Navigation: switcher, graph, backlinks](#navigation-switcher-graph-backlinks)
10. [Text analysis & document statistics](#text-analysis--document-statistics)
11. [AI actions](#ai-actions)
12. [Export & sharing](#export--sharing)
13. [Themes & appearance](#themes--appearance)
14. [Settings](#settings)
15. [Keyboard shortcuts](#keyboard-shortcuts)
16. [Troubleshooting](#troubleshooting)

---

## Getting started

Launch the app (`cargo run -p to_markdown_gui`, or the installed bundle). You'll see a sidebar on the left and an empty content pane: **open a folder or file — or drop one onto the window**.

- A **folder** becomes your *vault*: the file tree, search, tags, tasks, graph, and wikilinks all work vault-wide.
- A **single file** opens for reading without vault features.

The app remembers recents, pinned notes, open tabs (per vault), window size, and — if enabled in Settings — reopens the last vault on launch.

## Opening files and vaults

| How | What it does |
| --- | --- |
| **Open Folder** button | Native picker; opens a vault |
| **Open File** button | Native picker; opens one document |
| Drag & drop onto the window | Folder → vault; `.md` → opens; other formats → converted to Markdown (see [Importing](#importing--converting-files-and-urls)) |
| Finder double-click on a `.md` | Opens in the app (file association) |
| Recents / Pinned / Known vaults | One click to reopen |

The tree filters out hidden and build directories and refreshes automatically when files change on disk. Right-click a tree item for **New note here / New folder / Pin / Rename / Copy path / Reveal in Finder / Delete**.

**Rename…** (F2) gives a file or a folder another name. It is in the menu of the left bar, of the tabs and in the **File** menu, where it means the file or folder selected in the left bar, or else the open document. If you leave out the ending, such as `.md`, it is kept. In a vault, the links to it are updated, for a folder those to everything in it. A name that is taken is refused, and **Undo** takes the change back.

## Reading view

Markdown renders with headings, tables, task lists, footnotes, syntax-highlighted code, Obsidian callouts, `==highlights==`, KaTeX math, Mermaid diagrams, sheet music (`abc` blocks), local images/PDF/audio/video, and `![[Note]]` transclusions.

- **Live reload** — edit the file in any external editor; the pane re-renders on save, keeping your scroll position.
- **Wikilinks** are clickable; hover one for an Obsidian-style page preview.
- **Checkboxes** in the reading view toggle the task in the file.
- **Image lightbox** — click an image to zoom it full-screen in a centered overlay; press Esc or click the overlay to close.
- **Reading-progress bar** — a thin bar at the top of the window shows how far you've scrolled through the document (hidden in print).
- **Table of contents** appears in the Files pane for documents with 2+ headings.
- The **status bar** shows words · characters · estimated tokens · read time. Click it for the full [Text analysis](#text-analysis--document-statistics).

## Localizing external links

In the reading view, you can convert external links and remote images to vault-local copies:

- **Right-click an external link or remote image** → **"Store in vault"** saves the resource (image or URL document) locally and rewrites the link in the note
- **Right-click → "Convert to markdown note"** converts a URL's content to Markdown, saves it as a new note, and rewrites the link as a wikilink
- **Palette command "Localize External Links…"** scans the entire note for external targets and shows a list with per-item actions (images default to Store, links default to Skip); processes sequentially and skips failed downloads with a toast message

Localizing is useful for building a self-contained, offline vault and for capturing web content that might disappear.

## Editing

Three view modes, cycled with the **Edit** button:

| Mode | Shortcut | Description |
| --- | --- | --- |
| Reading | — | Rendered document |
| **Live editing** | Cmd+E | Typora-style: every block rendered; click a paragraph to edit its Markdown in place; Escape or click away to re-render |
| **Split source** | Cmd+Shift+E | Raw Markdown beside an instant preview with synced scrolling |

### Live editing mode

Click any paragraph, heading, code block, or list to edit its Markdown source in place. The active block is highlighted. Press Escape or click elsewhere to re-render and move to the next block. Links, checkboxes, and tags stay interactive around the editing area — click a checkbox to toggle the task, or a wikilink to navigate.

### Split source mode

Raw Markdown in the editor pane on the left; rendered output on the right with **proportional scroll sync** — scroll the editor and the preview stays aligned. The editor shows **Rust-computed syntax highlighting** as a backdrop layer, highlighting:

- Headings, bold, italic, inline code
- Wikilinks (`[[…]]`)
- Links, blockquotes, list markers
- Fenced code blocks, frontmatter

Autosave fires silently **1.2 seconds after you stop typing**, preserving your position; the status bar shows "editing…" while unsaved changes exist.

### Shared editing features

Everything autosaves (debounced, atomic writes). Editing extras:

- **`[[` wikilink autocomplete**: Start typing `[[` in either live or split mode; a popup shows ranked matches (title prefix, substring, alias). Navigate with Arrow Up/Down, accept with Enter or Tab, close with Escape.
- **`#` tag autocomplete** at the caret
- **Formatting**: Cmd+B bold, Cmd+I italic, Cmd+Shift+X strikethrough, Cmd+Shift+K link; lists auto-continue; Tab indents lists and jumps table cells
- **Paste** an image → filed into the vault's attachment folder as an `![[embed]]`; paste a URL over selected text → Markdown link
- **Find and replace** (see below), table skeleton insertion, YAML **Properties** editor, **Rename** (F2) with inbound-link rewriting
- **Zen mode** (Cmd+Shift+Z) hides the sidebar, tabs, and status bar; **typewriter mode** keeps the caret centered

## Reading mode

**F9**, the 📖 button at the end of the tabs, or **View → Reading Mode (Pages)** shows the open document as whole pages instead of one long page to scroll. Everything else is hidden.

- A **vertical** window (or a turned screen) shows **one page**.
- A **horizontal** window shows **one, two or three pages** next to each other: choose in the bar at the bottom, or press 1, 2 or 3. The choice is remembered.

| To | Use |
|---|---|
| Turn pages | → ← · ↓ ↑ · Page Down / Page Up · Space / Shift+Space · mouse wheel · swipe · the ‹ › at the sides |
| Go to the first or last page | Home · End |
| Change the text size | A− and A+ in the bar (texts and e-books) |
| Leave | Esc or F9 |

It works for Markdown, wiki pages, LaTeX, plain text and code, PDF files, e-books and comics. Links and the search (Cmd+F) go to the right page, and the place is kept when the window or the text size changes. In code, long lines are wrapped and line numbers are hidden. Pictures, tables of data, audio and video have no pages. An e-book made with fixed pages keeps its own arrangement.

## Dropping files into notes

When a note is open in the editor, you can drag files into the note area to add their content:

- **Image files** (PNG, JPG, GIF, WebP, SVG, BMP) are **instantly embedded** — copied into the vault's attachment folder and referenced as `![[image.png]]`
- **Other files & URLs** show a **four-action dialog**:
  - **Copy into vault & link** — save the file (or URL resource) to attachments and link it
  - **Link original location** — insert a link to the file or URL as-is
  - **Convert to new linked note** — convert to Markdown and save as a new note, link it with `[[Note]]`
  - **Convert inline** — embed the converted Markdown directly in the current note (files over 200 KB ask for confirmation)
  - Press **Esc** to cancel
- **Multi-file drops** apply a single action to all files
- **Safari/browser image drags** (raw image data) download and embed; if offline or the URL is unreachable, a link is inserted instead
- **Drops on the sidebar or with no note open** keep the original behavior (open the file or import as a new note)

## Importing & converting (files and URLs)

The **Import…** button (also Cmd+K → "Import") turns anything the converter pipeline understands into Markdown:

- **Choose file…** or **drag & drop** a PDF, DOCX, XLSX, PPTX, EPUB, EML, HTML, CSV, AsciiDoc, Org, LaTeX, … file
- **Paste a URL** into the field and press Enter — the page is fetched and converted (with YAML frontmatter metadata)

Where the result goes:

- **Vault open** → saved to `Imports/` (filenames deduped) and opened in a new tab
- **No vault** → a Save As dialog asks where to put it
- Tick **Save As…** in the Import panel to always choose the destination

Files over 10 MB in structured formats are refused with guidance (this protects the converter).

## Search, tags, and tasks

The sidebar has four panes: **Files · Search · Tags · Tasks**.

- **Search** modes: Full text, Tag (nested-prefix aware), Alias, Frontmatter field, and **Semantic** (vector similarity over the persistent `.tomarkdown` embedding index)
- **Tags** — vault-wide browser sorted by count; click to search
- **Tasks** — every checkbox task with state, due date, and source note

## Navigation: switcher, graph, backlinks

- **Quick switcher** — Cmd+O or Cmd+P; fuzzy-match by title or alias
- **Command palette** — Cmd+K; run any app action by name
- **Graph** — force-directed link graph (global or current note); drag nodes, filter, click to open. Other views of the same window:
  - **Word** — frequent words, linked when notes use them together; click one to highlight its notes in the file tree
  - **Tags** — tags linked to their notes, nested tags to their parents; click a tag to search for it
  - **Properties** — each property, the values that two or more notes share, and the notes; click a property or value to search for it. Tags are left out, as they have their own graph
  - **Tokens** — the 100 most used AI tokens (gpt-4o tokenizer) of the notes, linked when one follows the other, without punctuation, numbers and common words like "the"; click one to highlight its notes in the file tree
  - **Topics** — notes grouped by what they are about, each group named by its most typical words; click one to highlight its notes in the file tree
  - **Color by** — in the global and current graphs, color the notes by length, language or reading ease
- **Note panel** (below the sidebar) — frontmatter properties, tags, backlinks with context, outgoing links, related notes (vector similarity), and unlinked mentions
- **Tabs** — Cmd+click opens in a new tab; Cmd+W closes; Cmd+1…9 switches; persisted per vault
- **Daily note** — Cmd+D creates/opens today's note

## Find and replace in a document

| Action | Windows, Linux | macOS |
| --- | --- | --- |
| Find | Ctrl+F | Cmd+F |
| Find and replace | Ctrl+H | Cmd+Option+F |
| Next / previous | F3 / Shift+F3, or Enter / Shift+Enter in the Find field | the same |
| Replace this place / all | Enter / Ctrl+Enter in the Replace field | Enter / Cmd+Enter |
| Close | Esc | Esc |

Also in the **Edit** menu, the command palette and the **Find** button of the editing toolbar. Selected text is used as the text to find.

- All places are highlighted, with a counter ("3 of 12"). **Aa** matches capitals, **Word** finds whole words only.
- **Find** works while reading, in live editing, in the source and in the visual editor. PDF files and tables keep their own search.
- **Replace** changes the source, so from reading or live editing it first switches to **Split Source**. Undo (Ctrl+Z) takes back **Replace all** in one step there. In the visual editor of web pages and rich text, each place is a step.
- To search the whole vault, use Ctrl+Shift+F.

On macOS, **Export RTF** is now Cmd+Option+E.

## LaTeX and TeX

LaTeX documents (.tex, .ltx, .latex) open as a finished page. This view is made by the app: **TeX does not have to be installed**. The tabs below the document change between:

- **Page**: title, contents, sections, lists, tables, figures, footnotes, references, citations from .bib files, theorems, code and formulas. Your own commands (`\newcommand`, `\def`, `\newenvironment`, `\newtheorem`) and other files (`\input`, `\include`, your own .sty) are used too. Its aim is reading; for the exact layout, use the PDF.
- **Source** (Ctrl+E): the text, with the page next to it, updated as you type. Double-click a paragraph on the page to go to its line.
- **PDF**: the real pages, made with the TeX on your computer, with the bibliography and the index. **Problems** lists what TeX reported; choose one to go to its line. If a package is missing, the message says what to install.

While editing:

- The **LaTeX tool bar** has headings, bold (Ctrl+B), italic (Ctrl+I), lists, formulas, symbols, and **Insert** with tables, figures, matrices, theorems, citations and more. **Check** looks for braces and environments that are not closed, and for labels that are missing or used twice.
- **Completion**: type `\` and two letters for commands, `\begin{` for environments (the end is added), `\ref{` for your labels, and `\cite{` for the references of your .bib files. Enter or Tab accepts, Esc closes.

Bibliographies (.bib) open as a list of references; keys used twice are marked. Classes and packages (.cls, .sty, .dtx, .bst) are shown as source.

Good to know:

- Drawings in TikZ and similar, and PDF or EPS pictures, are only in the PDF; the page shows a note in their place. Commands the page does not know are listed at its end.
- To see the PDF of a part of a larger document, put `% !TEX root = main.tex` in its first line. `% !TEX program = lualatex` (or `xelatex`) chooses the program; without it, the app chooses one by the packages of the document.
- For the PDF of most documents on Ubuntu: `sudo apt install texlive-latex-recommended texlive-latex-extra texlive-fonts-recommended texlive-science texlive-bibtex-extra biber cm-super`. Documents cannot start other programs, so the package `minted` does not work in the PDF.

## DocLang documents

[DocLang](https://www.doclang.ai) is a format for documents as XML. Files that end in .dclg, packages (.dclx, a ZIP file with the document and its pictures) and .xml files with DocLang in them open as a finished page: headings, lists, tables with joined cells, pictures, charts with their data, formulas, code, forms, footnotes, page breaks, and transcripts with their times.

- **Source** (Ctrl+E) shows the XML with the page next to it, updated as you type. While a tag is half written, the last page stays, with a note about what is missing. Double-click a paragraph on the page to go to its line.
- The **tool bar** has the style of the text at the cursor (normal or a heading), bold (Ctrl+B), italic (Ctrl+I), underline (Ctrl+U), lists, a table, and **Insert** with pictures, charts, forms and more. **Format** indents the document, and **Tree** shows it as XML.
- **Completion**: `<` offers the elements that fit there, `</` closes the open one, and between quotes there are the values that can be used. Enter or Tab accepts, Esc closes.
- **Check** looks for mistakes by the main rules of DocLang 0.12, such as rows with different numbers of cells; choose one to go to its line.
- **New DocLang document** is in the menu of the left bar. End the name in `.dclx` for a package.
- Saving a package changes only the document in it; pictures and other parts stay as they are. To add pictures to a package, use a ZIP program.

Good to know: positions on the page (`<location>`) are kept but not used for the layout. Pictures on the internet are shown as links. Elements that are not part of DocLang are shown by their text and listed at the end.

## Wiki pages (wikitext)

Files in the markup of MediaWiki, the software of Wikipedia (.wiki, .wikitext, .mediawiki, .mw), open as a finished page. **Edit** (Ctrl+E) shows the source with a preview next to it.

The **wiki tool bar** is shown for wiki pages only, also while reading: headings, bold (Ctrl+B), italic (Ctrl+I), lists and their levels, links, pictures, tables, templates and references. **Insert** has more, such as categories, galleries and conditions. While reading, select a text first and the button works on it in the source.

- Links between pages open the file with that name, next to the page or elsewhere in the vault. Capitals do not matter, and `_` is a space.
- References are numbered and lead to their text and back. Categories are listed at the end.
- **Templates** are in the wiki, not in the file, so they are shown by their name and values. `#if`, `#ifeq` and `#switch` are worked out; parameters such as `{{{1|default}}}` show their default. Other functions are shown as they are written.
- Colors chosen in the page are left out, as they are made for a white background.
- If your .wiki files are of another kind of wiki, choose **Plain text** for that extension in the file type settings.

## Text files (.txt)

A .txt file can hold plain text, Markdown, a wiki page, LaTeX or a table (CSV or TSV). The app looks at the text and opens it as what it is; when the signs are not clear, it stays plain text. **As: …** in the tool bar changes it, and the app remembers your choice for that file. The file itself is not changed.

To always see .txt files as plain text, choose **Plain text** for `txt` in the file type settings.

## Text analysis & document statistics

### One document

**Text Analysis** — in the command palette, or click the status-bar counter. The tabs are in groups:

| Group | Tabs |
| --- | --- |
| **Overview** | **Summary**: words (in the text, in code, and the rest), characters, exact OpenAI (gpt-4o) tokens, an estimate for Claude, language, sentences, reading ease and time. **Structure**: the length of each section, skipped heading levels, empty and very long sections |
| **Content** | **Words** and **Characters**. **Key terms**: what the text is about, compared with your vault. **Phrases**: groups of two and three words used more than once. **Names and dates**: found with simple rules, so expect mistakes |
| **Writing** | **Writing hints**: long sentences and paragraphs, the same word twice in a row, words repeated within a paragraph |
| **Tokens** | **Tokens**, and **AI size**: tokens of each section, and how much of what an AI model can read the document takes |

Click a word, phrase or name to list its places, and a place, heading or hint to go there. Click a column title to sort. **Filter…** and **Save as CSV…** work on each table.

**Document Statistics** (palette) shows reading ease, sentences and top words; pair it with **Keyword Highlights** to see repetitions in the text. Words are counted without code, links, symbols and properties. Reading ease is for English (Flesch) and Spanish (Szigriszt-Pazos); other languages show "not available".

### The whole vault

Open the **Graph** and choose **Text analysis**. Choose the whole vault, a folder or a tag, and tick **Notes only** to leave other files out.

| Group | Tabs |
| --- | --- |
| **Overview** | **Summary**, **Files** by type, **Folders** (click one to analyze only that folder) with the longest and shortest notes, **Languages**, and **Changes**: the size of the vault by week, kept on this computer from your first analysis on |
| **Health** | **Problems**: links to what does not exist or that fit several notes, notes without links, notes under 50 words, notes without properties. **Similar**: notes with 70% or more of the same text, and paragraphs found in several notes. Nothing is changed or deleted |
| **Content** | **Words** (click one to search for it), **Characters**, **Key terms**, **Phrases**, and **Compare**: what is typical of a folder, a tag or the open note, and what it lacks |
| **Tokens** | **Tokens** |

### What can leave this computer

Everything above is worked out on your computer. Two buttons send text to Anthropic, need an API key, and ask you first:

- **Exact Claude tokens** sends the document to count its tokens.
- **AI review** sends the document (at most its first 40,000 characters) and says what to improve. For a vault, **AI review of the topics** sends key terms and topic names, not the notes.

Once you allow it you are not asked again; turn it off in **Settings**.

## AI actions

Set an Anthropic API key in Settings (Cmd+,), then use the palette: **Summarize**, **Suggest Tags**, **Translate…**, **Ask About Document…**. Results open in an overlay with **Copy** and (while editing) **Insert into note**.

## Export & sharing

| Action | Where |
| --- | --- |
| Export HTML (standalone, current theme + user CSS inlined) | Toolbar / palette / File menu |
| Print / save as PDF | Toolbar / Cmd+K |
| Copy as rich text (paste into email/docs) | Toolbar |
| Export DOCX (Word) / RTF | Palette / File menu |

**Print & PDF improvements** — the print stylesheet hides all UI chrome (sidebar, tabs, toolbars), sets optimal page breaks to avoid splitting code blocks, tables, and headings, and adjusts text sizing and spacing for print readability.

## Themes & appearance

**System / Light / Dark / Sepia**, switchable from the toolbar, Settings, palette, or View menu. All UI colors — including syntax highlighting, callouts, errors, and highlights — follow the active theme. A **custom CSS** file can be layered on top (persisted). Content font size is adjustable in Settings. Scrollbars are always visible and theme-tinted.

## Settings

Cmd+, opens Settings: theme, content font size (adjustable with Cmd+=/−/0; clamps to 11–24 px), line-height (Compact/Normal/Relaxed/Airy), Anthropic API key (stored locally), reopen-last-vault, open-notes-in-Live-mode default, and the known-vaults list (click to open, × to forget). All settings persist across app launches.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| Cmd+O / Cmd+P | Quick switcher |
| Cmd+K | Command palette |
| ? | Keyboard shortcut cheat sheet |
| Cmd+E | Reading ↔ Live editing |
| Cmd+Shift+E | Split source editor |
| Cmd+S | Save now |
| Cmd+D | Daily note |
| Cmd+W · Cmd+1…9 | Close tab · switch tab |
| Cmd+B / Cmd+I / Cmd+Shift+X / Cmd+Shift+K | Bold / italic / strikethrough / link |
| F9 | Reading mode: whole pages (see below) |
| Cmd+Shift+Z | Zen mode |
| Cmd+= / Cmd+− / Cmd+0 | Increase / decrease / reset text size |
| Cmd+, | Settings |
| Escape | Close overlay / commit block edit / close lightbox |
| Enter / Space | Activate the focused tree item, tab, or result (full keyboard navigation) |

*(Use Ctrl instead of Cmd on Linux/Windows.)*

## Troubleshooting

- **"Open a vault folder first"** — vault features (search, graph, wikilinks, tags) need a folder open, not a single file.
- **Import of a URL fails** — check the address includes `http(s)://`; some heavily scripted pages convert with less fidelity (the fetcher reads the served HTML).
- **AI actions error** — add an Anthropic API key in Settings.
- **Large file refused** — structured formats over 10 MB are rejected by design; convert externally or split the file.
- **Unsigned app warning (macOS)** — right-click → Open on first launch; signing/notarization is not configured.
- Errors appear as **toasts** (transient actions) or a red banner (document-level); both show human-readable messages.
