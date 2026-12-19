## Summary

<!-- Describe what this PR changes and why. Keep PRs focused on a single concern. -->

## Related issue

<!-- e.g. Fixes #123, or N/A -->

## Checklist

- [ ] PR title uses [Conventional Commits](https://www.conventionalcommits.org/) (`feat(scope): ...`, `fix(scope): ...`, `docs: ...`).
- [ ] Existing public crate contracts (`openply-core`, `openply-analysis`, `openply-coach`, `openply-link::framing`, `spec/link/`) are preserved (or changes are explicitly noted below).
- [ ] Rust dependencies remain declared once in root `Cargo.toml` (`dep = { workspace = true }`), with `license.workspace = true` and `repository.workspace = true` on any new crate.
- [ ] New or changed UI strings are added via `t()` / `tn()` across `en.ts`, `es.ts`, and `de.ts` (if applicable).
- [ ] `THIRD_PARTY_NOTICES.md` is updated if bundled runtime dependencies or assets changed.
- [ ] No secrets, personal paths, raw API caches, or local screenshot captures (`*.capture.png`) are committed.
- [ ] Contributions are licensed under `AGPL-3.0-or-later`.

## Verification

<!-- Check what you ran locally and paste any relevant notes. -->

- [ ] `bash tools/ci/verify-local.sh` (or `.\tools\ci\verify-local.ps1`)
- [ ] `npm --prefix apps/openply/ui test` and `build`
- [ ] `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`
- [ ] `npm --prefix apps/openply/ui run a11y` (if UI/styles changed)
- [ ] `bash tools/ci/test-python.sh python3` and `python3 tools/openply-parity/tools/benchmark.py --check` (if grading/ML/data tools changed)
- [ ] `bash tools/release/test-release-assets.sh` (if release packaging changed)
- [ ] Docs-only change (relative links and formatting checked)

## Notes for reviewers

<!-- Call out trade-offs, screenshots, or anything reviewers should look closely at. -->
