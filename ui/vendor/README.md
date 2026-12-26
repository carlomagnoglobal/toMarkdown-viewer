# Bundled libraries

Everything the app draws with is here, so it works without internet.

| Folder | Library | Version | Licence |
| --- | --- | --- | --- |
| `mermaid.min.js` | Mermaid | 12.4.1 | MIT |
| `plantuml/` | @plantuml/core, with `c4.min.js` (C4-PlantUML) from plantuml.github.io | 1.2026.10 | MIT |
| `viz/` | @viz-js/viz (Graphviz 16.1.3), also used by PlantUML | 3.32.0 | MIT |
| `d2/` | @terrastruct/d2 | 0.3.0 | MPL-2.0 |
| `excalidraw/` | @excalidraw/excalidraw | 0.18.1 | MIT |
| `three/` | three.js, with STLLoader and OrbitControls | 0.188.0 | MIT |
| `maps/` | topojson-client; world-atlas (Natural Earth) | 3.1.0; 2.0.2 | ISC; public domain data |
| `abcjs/` | abcjs (sheet music in ABC notation) | 6.7.3 | MIT |
| `osmd/` | OpenSheetMusicDisplay (MusicXML) | 3.0.0 | BSD-3-Clause |
| `lz-string/` | lz-string | 1.5.0 | MIT |
| `katex/`, `pdfjs/`, `foliate/` | KaTeX, PDF.js, foliate-js | | MIT, Apache-2.0, MIT |

`excalidraw/`, `three/three-stl.js` and `maps/topojson.js` were bundled with esbuild.
In `excalidraw/`, other interface languages, the Mermaid importer and the large
Chinese font are left out, and the fallback address for fonts is this folder
instead of a website.
