# Third-party notices

OpenPly is licensed under the GNU Affero General Public License, version 3 or (at your option) any
later version (`AGPL-3.0-or-later`, see [LICENSE](LICENSE)). The desktop app and its installers
also contain the third-party software and data listed here, each under its own licence. Every
licence below is compatible with distributing OpenPly under AGPL-3.0-or-later.

Licence identifiers are taken from each package's own metadata (`package.json` in
`apps/openply/ui/node_modules`, `Cargo.toml` via `cargo metadata` for the versions pinned in
`Cargo.lock`), or from the licence file shipped next to the data in this repository. The full
licence texts are in each package's source distribution. When you update a dependency, update this
file to match.

## Bundled data and artwork

| What | Where | Source | Licence |
| --- | --- | --- | --- |
| cburnett chess pieces (Colin M.L. Burnett) | `apps/openply/ui/src/assets/pieces/cburnett/` | lichess (`public/piece/cburnett` in lichess-org/lila) | GPL-2.0-or-later (author tri-licensed GPLv2+/BSD/GFDL; OpenPly uses the GPLv2+ terms). See the [LICENSE.md](apps/openply/ui/src/assets/pieces/cburnett/LICENSE.md) there. |
| Merida chess pieces (Armando Hernandez Marroquin) | `apps/openply/ui/src/assets/pieces/merida/` | Lichess, as a piece set and for board recognition training, fixtures and template matching | GPL-2.0-or-later. See [source and licence](apps/openply/ui/src/assets/pieces/merida/LICENSE.md). |
| Board recognition model (weights) | `apps/openply/ui/src/assets/board.onnx` | Trained by `apps/openply/ui/tools/train-board.py` on synthetic renderings of the cburnett and Merida pieces; no player data or screenshots | No separate licence is stated for the model. The artwork it was trained on is GPL-2.0-or-later (the cburnett and Merida rows above). |
| Chessnut chess pieces (Copyright 2015 Alexis Luengas) | `apps/openply/ui/src/assets/pieces/chessnut/` | [LexLuengas/chessnut-pieces](https://github.com/LexLuengas/chessnut-pieces), in the reduced form Lichess ships | Apache-2.0, installed with the app as `LICENSE-chessnut.txt`. See [source and licence](apps/openply/ui/src/assets/pieces/chessnut/LICENSE.md). |
| Celtic chess pieces (Copyright (c) Maurizio Monge) | `apps/openply/ui/src/assets/pieces/celtic/` | [maurimo/chess-art](https://github.com/maurimo/chess-art), in the form Lichess ships | MIT, full text below. See [source and licence](apps/openply/ui/src/assets/pieces/celtic/LICENSE.md). |
| Chess.com book-label corrections (positions only) | `crates/openply-analysis/data/openings/grading-book.txt` | Generated from the labels in [Dash1971/open-brilly-finder](https://github.com/Dash1971/open-brilly-finder) by `tools/openply-parity/tools/grading_book.py` | AGPL-3.0. See [PROVENANCE.md](crates/openply-analysis/data/openings/PROVENANCE.md). |
| Frequent tournament opening positions | `crates/openply-analysis/data/openings/master-book.txt` | Counted from [Lichess/tournament-chess-games](https://huggingface.co/datasets/Lichess/tournament-chess-games) at `03e83b60` by `tools/openply-parity/tools/master_book.py` | CC BY-SA 4.0, attribution: Lichess. See [PROVENANCE.md](crates/openply-analysis/data/openings/PROVENANCE.md). |
| Chess opening names (ECO, name, line) | `crates/openply-analysis/data/openings/` | [lichess-org/chess-openings](https://github.com/lichess-org/chess-openings) at commit `48a8c0e7` | CC0-1.0. See [COPYING.txt](crates/openply-analysis/data/openings/COPYING.txt) and [PROVENANCE.md](crates/openply-analysis/data/openings/PROVENANCE.md). |
| Starter puzzle set (300 rows) | `crates/openply-puzzles/data/lichess-starter.csv` | [Lichess puzzle database](https://database.lichess.org/#puzzles) | CC0-1.0 ("Database exports are released under the Creative Commons CC0 license") |

### Celtic chess pieces: MIT License

```text
MIT License

Copyright (c) Maurizio Monge

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Frontend (JavaScript and WebAssembly shipped in the app)

These are the runtime dependencies of `apps/openply/ui` (`npm ls --omit=dev`). Development-only
tools (Vite, TypeScript, Vitest, Playwright, pngjs, axe-core, the Tauri CLI) are not shipped.
Note: `package-lock.json` (`--omit=dev`) lists 23 packages total because `protobufjs` declares
`@types/node` (`26.6.11`, MIT) and its dependency `undici-types` (`8.9.0`, MIT) as non-dev
dependencies; those two type-definition packages are not bundled into `ui/dist`.

| Package | Version | Licence | Copyright / upstream |
| --- | --- | --- | --- |
| @lichess-org/chessground | 10.5.0 | GPL-3.0-or-later | Lichess Team, https://github.com/lichess-org/chessground |
| phonemizer | 1.2.1 | Apache-2.0 (the JavaScript wrapper), see the eSpeak NG row below | Xenova, https://github.com/xenova/phonemizer.js |
| eSpeak NG (compiled into phonemizer, with its `espeak-ng-data`) | as bundled by phonemizer 1.2.1 | GPL-3.0-or-later | The eSpeak NG contributors, https://github.com/espeak-ng/espeak-ng |
| eSpeak NG (compiled into @echogarden/espeak-ng-emscripten, with part of its `espeak-ng-data`) | as bundled by @echogarden/espeak-ng-emscripten 0.3.5 | GPL-3.0-or-later | The eSpeak NG contributors, https://github.com/espeak-ng/espeak-ng; Emscripten build by the Echogarden project, https://github.com/echogarden-project/espeak-ng-emscripten |
| onnxruntime-web | 1.31.1 | MIT | Microsoft Corporation, https://github.com/microsoft/onnxruntime (ships the `ort-wasm-simd-threaded*.wasm` runtime) |
| onnxruntime-common | 1.31.1 | MIT | Microsoft Corporation, https://github.com/microsoft/onnxruntime |
| chess.js | 1.4.0 | BSD-2-Clause | Copyright (c) 2025, Jeff Hlywa, https://github.com/jhlywa/chess.js |
| @tauri-apps/api | 2.13.0 | Apache-2.0 OR MIT | Copyright (c) 2017 - Present Tauri Apps Contributors, https://github.com/tauri-apps/tauri |
| flatbuffers | 25.9.23 | Apache-2.0 | The FlatBuffers project, https://github.com/google/flatbuffers |
| protobufjs | 7.6.6 | BSD-3-Clause | Copyright (c) 2016, Daniel Wirtz, https://github.com/protobufjs/protobuf.js |
| @protobufjs/aspromise, base64, codegen, eventemitter, fetch, float, path, pool, utf8 | 1.1.2, 1.1.2, 2.0.5, 1.1.1, 1.1.1, 1.0.2, 1.1.2, 1.1.0, 1.1.2 | BSD-3-Clause | Daniel Wirtz, https://github.com/protobufjs/protobuf.js |
| long | 5.3.2 | Apache-2.0 | Daniel Wirtz, https://github.com/dcodeIO/long.js |
| guid-typescript | 1.0.9 | ISC | https://github.com/NicolasDeveloper/guid-typescript |
| platform | 1.3.6 | MIT | Copyright 2014-2020 Benjamin Tan, Copyright 2011-2013 John-David Dalton |

`protobufjs` 7.6.6 also declares `@types/node` (26.6.11, MIT) and `undici-types` (8.9.0, MIT) as
transitive non-dev dependencies; both are TypeScript declaration-only packages stripped during the
Vite build and are not present in the bundled frontend.

## Rust crates (compiled into the desktop app)

The locked workspace metadata lists 600 crates.io packages across all targets, including build
dependencies. Each desktop build uses a platform-specific subset. Most of them are `MIT`, `Apache-2.0`, `Unlicense`, or
a disjunctive choice offering `MIT` or `Apache-2.0` (including `dpi`, `hyper-rustls`, `rustls`,
`rustls-native-certs`, `r-efi`, `num_enum`, `num_enum_derive`, `miniz_oxide`, `adler2`, `dunce`,
`linux-raw-sys`, `rustix`, `wasi`, `wasip2`, `wit-bindgen`, `bytemuck`, `dispatch2`, `objc2-*`,
and `tinyvec`). These are the ones whose terms require additional notices or go beyond MIT/Apache-2.0:

| Crates | Licence |
| --- | --- |
| shakmaty 0.30.3, pgn-reader 0.29.2 (chess rules and PGN parsing; https://github.com/niklasf/shakmaty) | GPL-3.0-or-later |
| cssparser 0.37.0 & 0.38.0, cssparser-macros 0.7.1, selectors 0.38.0 & 0.41.0 (Servo, via Tauri/wry), dtoa-short 0.3.5, option-ext 0.2.0 | MPL-2.0 |
| icu_collections 2.1.1, icu_locale_core 2.1.1, icu_normalizer 2.1.1, icu_normalizer_data 2.1.1, icu_properties 2.1.2, icu_properties_data 2.1.2, icu_provider 2.1.1, litemap 0.8.3, potential_utf 0.1.6, tinystr 0.8.5, writeable 0.6.4, yoke 0.8.4 (yoke-derive 0.8.4), zerofrom 0.1.8 (zerofrom-derive 0.1.8), zerotrie 0.2.5, zerovec 0.11.9 (zerovec-derive 0.11.7) (ICU4X), and unicode-ident 1.0.27 | Unicode-3.0 (unicode-ident: `(MIT OR Apache-2.0) AND Unicode-3.0`) |
| zstd 0.14.5, zstd-safe 8.4.0, zstd-sys 2.2.0+zstd.1.6.0 (bundles the Zstandard C library) | BSD-3-Clause (zstd-sys: `BSD-3-Clause AND BSD-2-Clause`) |
| brotli 9.1.3, brotli-decompressor 6.3.2, alloc-no-stdlib 3.0.0, alloc-stdlib 0.3.0, subtle 2.6.1, encoding_rs 0.8.35 (data part) | BSD-3-Clause, alone or combined with MIT / Apache-2.0 |
| aws-lc-rs 1.19.0, aws-lc-sys 0.47.0 (TLS crypto, bundles AWS-LC) | ISC, Apache-2.0, MIT, MIT-0, and BSD-3-Clause, per their licence expressions |
| ring 0.17.14 (TLS/crypto) | Apache-2.0 AND ISC |
| target-lexicon 0.12.16 | Apache-2.0 WITH LLVM-exception |
| rustls-webpki 0.103.17, untrusted 0.9.0, libloading 0.7.4 | ISC |
| webpki-root-certs 1.0.12 (Mozilla's CA certificate list) | CDLA-Permissive-2.0 |
| dpi 0.1.2 (window DPI scaling, via Tauri/tao) | `Apache-2.0 AND MIT` |
| tiny-keccak 2.0.2 | CC0-1.0 |
| foldhash 0.2.0, zlib-rs 0.6.8 | Zlib |
| libsqlite3-sys 0.41.0 (bundles SQLite, which is in the public domain) | MIT |

To list every crate with its licence:

```sh
cargo metadata --format-version 1 --locked \
  | python3 -c 'import json,sys; [print(p["name"], p["version"], p["license"], sep="\t") for p in sorted(json.load(sys.stdin)["packages"], key=lambda p: p["name"]) if p["source"]]'
```

## Downloaded on demand, not distributed with OpenPly

- **[Maia-2 Rapid](https://huggingface.co/xynokio/maia2-rapid-onnx).** Optional ONNX weights for human-like practice play (MIT).
- **Neural voices.** These are fetched from Hugging Face only when you pick one, and are checked
  against the sha256 pinned in `apps/openply/ui/src/tts/catalog.json`. Each catalogue entry names
  its licence. Kokoro-82M (`onnx-community/Kokoro-82M-v1.0-ONNX`) and Kitten TTS 0.8 (`KittenML/*`)
  are Apache-2.0. Piper voices follow each voice's model card; for example, `en_US-ryan-high` voice
  data is CC BY-NC-SA 4.0 (non-commercial), while `ljspeech` and `cori` are public domain.
- **Lichess puzzle database (full).** This is downloaded when you import it. It is CC0-1.0.
- **Chess engines.** OpenPly can download official [Stockfish releases](https://github.com/official-stockfish/Stockfish/releases)
  directly from the Stockfish project on request. [Stockfish source and licence](https://github.com/official-stockfish/Stockfish)
  are available under GPL-3.0, and each release archive includes its source. Engines run as separate UCI processes under their own licences.

## Repository test data (not shipped in the app)

- **open-brilly-finder held-out games.** `spec/grading/obf-heldout-games.json.gz` holds 191 games
  and 14,904 Chess.com Game Review labels from [Dash1971/open-brilly-finder](https://github.com/Dash1971/open-brilly-finder)
  (AGPL-3.0), with player names, game ids and links removed, plus Stockfish 18 lines computed for
  OpenPly. `tools/openply-parity/tools/obf_heldout.py` rebuilds it. It is used only by the
  move-class benchmark.
