---
name: openply-desktop-command
description: Add or debug OpenPly Tauri commands, invoke payloads, AppSource methods and features that work in browser preview but fail on desktop or vice versa.
---

# Trace a desktop action

Start in `apps/openply`. Search for both spellings of a nearby operation, e.g. `rg 'edit_library_tag|editLibraryTag' src-tauri/src ui/src`. Record the command string, argument keys, result shape and expected UI state after a reload.

## Follow the call

1. Check `src-tauri/src/lib.rs` for the module in `generate_handler!`. For a study save, follow `ipc::save_analysis_study` through the blocking wrapper to a testable `Backend` method in `commands/library.rs` (the command surface is rooted at `commands.rs` and split by topic under `commands/`). Library tag edits live in `library_organization.rs` and use its archive helper. Follow the owning module and register new wrappers.
2. Compare the command's `rename_all` with the keys passed to `call` in `ui/src/data/tauriSource.ts`. For example, `editLibraryTag` invokes `edit_library_tag` with `{ ids, tag, add }`. Inspect serde attributes separately for nested records and event payloads. A TypeScript generic cannot check the JSON at runtime.
3. In `ui/src/data`, place the method on the appropriate interface (`source.ts` for ReviewSource, `appTypes.ts` for AppSource). Match the Rust wire type in the existing model, including nullability. Check callers and test doubles before making a method required.
4. Implement supported preview behavior in `previewSource.ts`. For desktop-only capabilities, check the optional method at the call site and test the unavailable state. Avoid reporting a successful save when nothing persisted.

## Verify both paths

Exercise a successful action, refresh the affected list and simulate a rejected call. For tag edits, extend `previewSource.test.ts` to check the filtered list after adding and removing a tag. Test the corresponding Rust operation independently.

From the repo root with Node 24 and desktop prerequisites, install dependencies on a fresh checkout and build the embedded UI before compiling the shell.

```sh
npm --prefix apps/openply/ui ci
npm --prefix apps/openply/ui test
npm --prefix apps/openply/ui run build
cargo test --locked -p openply-app
```

For a new command, set `OPENPLY_DATA_DIR` to a temporary directory and exercise the action with `cargo run --locked -p openply-app`. If only preview ran, report desktop dispatch as unverified. For an unknown command check registration and spelling first. For invalid arguments compare the actual payload to the wrapper.
