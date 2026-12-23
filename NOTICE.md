# Third-party material

uyuflow is released under the MIT licence (see `LICENSE`). It contains:

| Part | Origin | Licence |
| --- | --- | --- |
| EPANET 2.3 engine, `crates/cepanet-sys/vendor` | [OpenWaterAnalytics/EPANET](https://github.com/OpenWaterAnalytics/EPANET) | MIT, `licenses/EPANET.txt` |
| SWMM 5.2 engine, `crates/cswmm-sys/vendor` | [OpenWaterAnalytics/Stormwater-Management-Model](https://github.com/OpenWaterAnalytics/Stormwater-Management-Model) | MIT and public domain, `licenses/SWMM.txt` |
| Colours, sizes and icons, `crates/openbridge-egui` | [OpenBridge web components](https://github.com/Ocean-Industries-Concept-Lab/openbridge-webcomponents), npm package `@oicl/openbridge-webcomponents` 2.0.0-next.155 | Apache 2.0, `licenses/OpenBridge-Apache-2.0.txt` |
| Noto Sans, `crates/openbridge-egui/assets/NotoSans.ttf` | [The Noto Project Authors](https://github.com/notofonts/latin-greek-cyrillic) | SIL OFL 1.1, `licenses/NotoSans-OFL.txt` |
| Rust libraries | see `Cargo.lock` | mostly MIT or Apache 2.0; `cargo about` or `cargo license` lists them |

Changes to the OpenBridge material: the palettes were converted to Rust constants, and the icons were made
single-colour so that they can be tinted. Later versions of the package (from 2.0.0-next.156) are published under
AGPL 3.0; `tools/openbridge_assets.py` refuses to import them. The icons in `crates/openbridge-egui/assets/own` were
drawn for uyuflow.

Street maps are © OpenStreetMap contributors (ODbL). They are downloaded while the program runs and are not part
of it.
