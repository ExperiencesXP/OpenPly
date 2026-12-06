# OpenPly

OpenPly is a local-first chess review desktop app. Import finished games, run Stockfish analysis, and review move grades and coaching notes. The Rust workspace contains the analysis engine, archive, importers, and Tauri shell. The TypeScript UI lives in `apps/openply/ui`.

## Build and test

Install Rust through rustup so Cargo picks up `rust-toolchain.toml`. Use Node.js 24 and the desktop prerequisites for your platform. From the repository root, build the frontend before compiling the shell, which embeds the generated assets.

```sh
npm --prefix apps/openply/ui ci
npm --prefix apps/openply/ui test
npm --prefix apps/openply/ui run build
cargo test --workspace --locked
cargo build --locked -p openply-app
cargo run --locked -p openply-app
```

The Python research suites use Python 3.12 in CI. In a virtual environment, run the following commands from the repository root.

```sh
python -m pip install python-chess==1.999 chess==1.11.2 numpy==2.4.3 scikit-learn==1.9.0
python -m unittest discover -s tools/openply-accuracy/tests
python -m unittest discover -s tools/data/tests
python -m unittest discover -s tools/openply-ml/tests
python -m unittest discover -s tools/openply-parity/tools
python -m unittest discover -s crates/openply-analysis/tools
```

See the [desktop setup and engine discovery guide](apps/openply/src-tauri/README.md), [UI guide](apps/openply/ui/README.md), and [accuracy corpus guide](tools/openply-accuracy/README.md).

## License

OpenPly is licensed under the [GNU Affero General Public License v3.0 or later](LICENSE). Bundled third-party code, artwork and data keep their own licences; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
