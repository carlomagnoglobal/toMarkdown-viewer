# Bundled libraries

Everything the app draws with is here, so it works without internet.

| Folder | Library | Version | Licence |
| --- | --- | --- | --- |
| `mermaid.min.js` | Mermaid | 12.4.1 | MIT |
| `plantuml/` | @plantuml/core, with `c4.min.js` (C4-PlantUML) from plantuml.github.io | 1.2026.10 | MIT |
| `viz/` | @viz-js/viz (Graphviz 16.1.3), also used by PlantUML | 3.32.0 | MIT |
| `d2/` | @terrastruct/d2 | 0.3.0 | MPL-2.0 |
| `excalidraw/` | @excalidraw/excalidraw | 0.18.1 | MIT |
| `three/` | three.js, with its loaders for models and OrbitControls; Draco decoder | 0.188.0 | MIT; Apache-2.0 |
| `occt/` | occt-import-js, with Open CASCADE (STEP and IGES), unchanged | 0.0.23 | LGPL-2.1 |
| `h5wasm/` | h5wasm, with HDF5 (HDF5 and NetCDF-4) | 0.11.1 | NIST and HDF5 licenses (BSD-style) |
| `togeojson/` | @tmcw/togeojson (GPX and KML), unchanged | 7.1.4 | BSD-2-Clause |
| `mail/` | postal-mime 4.3.0 (MIT-0), ical.js 2.2.1 (MPL-2.0, source: github.com/kewisch/ical.js), @kenjiuno/msgreader 1.29.0 (Apache-2.0), @kenjiuno/decompressrtf 0.1.4 (BSD-2-Clause), unchanged; the browser's own decoder is used in place of iconv-lite | see left | see left |
| `dxf/` | dxf (parser) | 5.3.1 | MIT |
| `maps/` | topojson-client; world-atlas (Natural Earth) | 3.1.0; 2.0.2 | ISC; public domain data |
| `abcjs/` | abcjs (sheet music in ABC notation) | 6.7.3 | MIT |
| `osmd/` | OpenSheetMusicDisplay (MusicXML) | 3.0.0 | BSD-3-Clause |
| `lz-string/` | lz-string | 1.5.0 | MIT |
| `katex/`, `pdfjs/`, `foliate/` | KaTeX, PDF.js, foliate-js | | MIT, Apache-2.0, MIT |

`excalidraw/`, `three/three-models.js`, `dxf/dxf.js`, `h5wasm/h5wasm.js`, `mail/mail.js` and `maps/topojson.js` were bundled with esbuild.
In `excalidraw/`, other interface languages, the Mermaid importer and the large
Chinese font are left out, and the fallback address for fonts is this folder
instead of a website.
