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
| Chess opening names (ECO, name, line) | `crates/openply-analysis/data/openings/` | [lichess-org/chess-openings](https://github.com/lichess-org/chess-openings) at commit `48a8c0e7` | CC0-1.0. See [COPYING.txt](crates/openply-analysis/data/openings/COPYING.txt) and [PROVENANCE.md](crates/openply-analysis/data/openings/PROVENANCE.md). |
| Starter puzzle set (300 rows) | `crates/openply-puzzles/data/lichess-starter.csv` | [Lichess puzzle database](https://database.lichess.org/#puzzles) | CC0-1.0 ("Database exports are released under the Creative Commons CC0 license") |

## Frontend (JavaScript and WebAssembly shipped in the app)

These are the runtime dependencies of `apps/openply/ui` (`npm ls --omit=dev`). Development-only
tools (Vite, TypeScript, Vitest, Playwright, axe-core, the Tauri CLI) are not shipped.

| Package | Version | Licence | Copyright / upstream |
| --- | --- | --- | --- |
| @lichess-org/chessground | 10.5.0 | GPL-3.0-or-later | Lichess Team, https://github.com/lichess-org/chessground |
| phonemizer | 1.2.1 | Apache-2.0 (the JavaScript wrapper), see the eSpeak NG row below | Xenova, https://github.com/xenova/phonemizer.js |
| eSpeak NG (compiled into phonemizer, with its `espeak-ng-data`) | as bundled by phonemizer 1.2.1 | GPL-3.0-or-later | The eSpeak NG contributors, https://github.com/espeak-ng/espeak-ng |
| onnxruntime-web | 1.31.1 | MIT | Microsoft Corporation, https://github.com/microsoft/onnxruntime (ships the `ort-wasm-simd-threaded*.wasm` runtime) |
| onnxruntime-common | 1.31.1 | MIT | Microsoft Corporation, https://github.com/microsoft/onnxruntime |
| chess.js | 1.4.0 | BSD-2-Clause | Copyright (c) 2025, Jeff Hlywa, https://github.com/jhlywa/chess.js |
| @tauri-apps/api | 2.12.5 | Apache-2.0 OR MIT | Copyright (c) 2017 - Present Tauri Apps Contributors, https://github.com/tauri-apps/tauri |
| flatbuffers | 25.9.23 | Apache-2.0 | The FlatBuffers project, https://github.com/google/flatbuffers |
| protobufjs | 7.6.6 | BSD-3-Clause | Copyright (c) 2016, Daniel Wirtz, https://github.com/protobufjs/protobuf.js |
| @protobufjs/aspromise, base64, codegen, eventemitter, fetch, float, path, pool, utf8 | 1.0.2 – 2.0.5 | BSD-3-Clause | Daniel Wirtz, https://github.com/protobufjs/protobuf.js |
| long | 5.3.2 | Apache-2.0 | Daniel Wirtz, https://github.com/dcodeIO/long.js |
| guid-typescript | 1.0.9 | ISC | https://github.com/NicolasDeveloper/guid-typescript |
| platform | 1.3.6 | MIT | Copyright 2014-2020 Benjamin Tan, Copyright 2011-2013 John-David Dalton |

`protobufjs` 7.6.6 also declares `@types/node` (26.6.11, MIT) and `undici-types` (8.9.0, MIT) as
transitive non-dev dependencies; both are TypeScript declaration-only packages stripped during the
Vite build and are not present in the bundled frontend.

## Rust crates (compiled into the desktop app)

The `openply-app` binary statically links 558 crates from crates.io (normal and build dependencies,
all targets, at the versions in `Cargo.lock`). Most of them are `MIT`, `Apache-2.0`, or a choice
of `MIT OR Apache-2.0`. These are the ones whose terms go beyond that:

| Crates | Licence |
| --- | --- |
| shakmaty 0.30.3, pgn-reader 0.29.2 (chess rules and PGN parsing; https://github.com/niklasf/shakmaty) | GPL-3.0-or-later |
| cssparser, cssparser-macros, selectors (Servo, via Tauri/wry), dtoa-short, option-ext | MPL-2.0 |
| icu_*, litemap, potential_utf, tinystr, writeable, yoke, yoke-derive, zerofrom, zerofrom-derive, zerotrie, zerovec, zerovec-derive (ICU4X), and unicode-ident | Unicode-3.0 (unicode-ident: `(MIT OR Apache-2.0) AND Unicode-3.0`) |
| zstd, zstd-safe, zstd-sys (bundles the Zstandard C library) | BSD-3-Clause (zstd-sys: `BSD-3-Clause AND BSD-2-Clause`) |
| brotli, brotli-decompressor, alloc-no-stdlib, alloc-stdlib, subtle, encoding_rs (data part) | BSD-3-Clause, alone or combined with MIT |
| aws-lc-rs, aws-lc-sys (TLS crypto, bundles AWS-LC) | ISC, Apache-2.0, MIT and BSD-3-Clause, per their licence expressions |
| ring 0.17.14 (TLS/cryptography) | `Apache-2.0 AND ISC` |
| rustls-webpki, untrusted, libloading | ISC |
| webpki-root-certs (Mozilla's CA certificate list) | CDLA-Permissive-2.0 |
| dpi 0.1.2 (window DPI scaling, via Tauri/tao) | `Apache-2.0 AND MIT` |
| target-lexicon 0.12.16 (build-time target triple parser) | `Apache-2.0 WITH LLVM-exception` |
| tiny-keccak | CC0-1.0 |
| foldhash, zlib-rs | Zlib |
| libsqlite3-sys 0.40.0 (bundles SQLite, which is in the public domain) | MIT |

To list every crate with its licence:

```sh
cargo metadata --format-version 1 --locked \
  | python3 -c 'import json,sys; [print(p["name"], p["version"], p["license"], sep="\t") for p in sorted(json.load(sys.stdin)["packages"], key=lambda p: p["name"]) if p["source"]]'
```

## Downloaded on demand, not distributed with OpenPly

- **Neural voices.** These are fetched from Hugging Face only when you pick one, and are checked
  against the sha256 pinned in `apps/openply/ui/src/tts/catalog.json`. Each catalogue entry names
  its licence. Kokoro-82M (`onnx-community/Kokoro-82M-v1.0-ONNX`) and Kitten TTS 0.8 (`KittenML/*`)
  are Apache-2.0. Piper voices follow each voice's model card; for example, `en_US-ryan-high` voice
  data is CC BY-NC-SA 4.0 (non-commercial), while `ljspeech` and `cori` are public domain.
- **Lichess puzzle database (full).** This is downloaded when you import it. It is CC0-1.0.
- **Chess engines.** OpenPly can download [Stockfish 18](https://github.com/official-stockfish/Stockfish/releases/tag/sf_18)
  directly from the Stockfish project on request. [Stockfish source and licence](https://github.com/official-stockfish/Stockfish/tree/sf_18)
  are available under GPL-3.0. Engines run as separate UCI processes under their own licences.
