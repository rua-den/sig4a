# Sig4a Windows status · 2026-12-10

## Current release · 2.3.2

- `main` is at 2.3.2 (commits `4b22be2` recycle from the size tree, `b133a33` version bump). The ZIP was built locally with `build.ps1` as `dist\sig4a-2.3.2-windows.zip` (44.9 MB) with the Live Translate helper. Both EXEs report version 2.3.2. The ZIP is a local artifact and is not in git.
- No real deletion has been run from this release. The recycle-from-tree feature is included but has only been exercised with `RecordingDeleter` (debug/e2e builds).
- Live Translate is unchanged since the 2026-11-29 status below.

## Verified on Windows

- Live Translate defaults to English → Vietnamese. Sherpa-ONNX recognizes English and the helper requests `gemma4:e2b:local` from Ollama 0.40.13 or newer on `127.0.0.1:11434`. The helper verifies the executable signature and signer name, pins the process identity, and bounds local requests. If Vietnamese translation is unavailable, English captions continue.
- A playback test with [the TED-Ed YouTube video](https://www.youtube.com/watch?v=N2uQWfV6Jr4) matched eight visible Vietnamese captions with their Sherpa segments. The two median estimates were 3.36 s from the recognizer endpoint and 4.13 s from the last token timestamp. The test used the default Windows playback device. The estimates bracket the likely speech-end delay, with no manual audio annotation or cold-start benchmark. The final build displayed the correct year 2016 and stripped the model's outer caption tags. Several English recognition errors still caused incorrect translations.
- Harper is the primary Grammar action. The Windows tray shortcut checked a test field with and without a selection and skipped a password field. If a control does not expose readable text through Windows UI Automation, Grammar opens with a blank draft for manual paste. The default shortcut is `Ctrl+Alt+G`. The test machine's configured shortcut was `Ctrl+Alt+D`.
- Removed the Tencent HY-MT install and runtime path and the managed LiquidAI LFM preset and launcher. Migrate former built-in selections to Gemma while preserving unrelated manually selected configurations. Existing Ollama downloads are managed separately from Sig4a.
- Release build, dashboard WebView2 tests, tray unit tests, helper setup/protocol/packaging checks, synthetic Sherpa inference, and the local Gemma regression passed. The local dashboard unit run excluded the test that binds a wildcard listener to avoid a Firewall prompt. No Public Firewall exception was added. The Windows binaries and measurement tools were local artifacts.

## Disk size analysis · 2026-12-08

- Added a read-only "Phân tích dung lượng" tab under Dọn ổ: `rust/crates/cleaner/src/tree.rs` (parallel scan), `cleaner_tree_*` in `rust/dashboard/src/api.rs` and `main.rs`, UI in `ui.html`. It uses its own root input, not `cleaner_roots`, and applies no forbidden list because nothing can be deleted from it.
- Verified: `cu-cleaner` tests (76) and dashboard unit tests (90) pass; `ui.html` scripts pass `node --check`. A release-build scan of `D:\src` took 57 s for 135.7 GB, 1.3 M files and 196 K directories.
- Not verified: scans of a whole drive and timing on `C:\`. The tab itself was verified in a real WebView2 window on 2026-12-10 (`dashboard_cleaner`).
- The scanner covers only five artefact kinds (`bin`, `obj`, `.vs`, `node_modules`, `TestResults`), so it never reports caches, temp, models or databases. The new tab is for finding those.
- Plan files moved from the repo root to `docs/plans/` (committed in `d8ca598`).

## Recycle from the size tree · 2026-12-10

- Folders picked in the "Phân tích dung lượng" tree can be moved to the Recycle Bin. There is no permanent mode. Core logic is in `rust/crates/cleaner/src/tree_delete.rs`; `Tree::detach` in `tree.rs` updates sizes afterwards; the API is `cleaner_tree_review` / `cleaner_tree_cancel_review` / `cleaner_tree_delete` in `rust/dashboard/src/api.rs`. Journal: `cleaner_tree_result.json` in the data folder.
- Safety: the UI sends only node ids, and the paths are rebuilt from the scanned tree. A one-time ticket binds the exact ids, count, total bytes and tree version. Each folder is re-validated just before recycling: it must still be a folder, have no reparse point in its path, sit strictly inside a scanned root, and be on a fixed drive. Two hard lists apply. `forbidden` subtrees (system folders on every scanned drive, Sig4a data/exe folders, `AppData\Local\Microsoft`, credential folders) block the folder and anything above it. `keep` folders (profile, `C:\Users`, `AppData\Local`, `Desktop`, `Downloads`…) cannot be deleted themselves but their subfolders can. At most 20 folders per run.
- Verified: `cu-cleaner` and dashboard unit tests pass (new: 8 `tree_delete`, 1 `detach`, 2 API). `dashboard_cleaner` in a real WebView2 window passes 54/54, including 9 new tree checks, with `RecordingDeleter`, so no real deletion. `dashboard_ui` and `dashboard_responsive` pass. `dashboard_ui` fails only when its two GUI tests run in parallel, and passes with `--test-threads=1`.
- Not verified: a real Recycle Bin run from a release build (`ShellDeleter`); very large folders that exceed the Recycle Bin size (Windows prompts and the user must cancel); paths longer than 260 characters, which are refused, not deleted.

## Next work

Disk cleanup:

1. Run one real Recycle Bin pass from a release build on a disposable folder: confirm it lands in the Recycle Bin, the tree sizes update and `cleaner_tree_result.json` ends in phase `done`.
2. Time a whole-drive scan of `C:\` and check memory use with the 5 M directory budget.

Live Translate (deferred):

1. Measure English recognition errors against a held-out, annotated set of clips. Separate ASR mistakes from translation mistakes, and test physical microphone and playback devices separately.
2. Measure cold and warm end-to-end latency against manually annotated speech-end timestamps. Record skipped captions and accuracy alongside the latency. Keep the broader acceptance gates in `docs/plans/plan-live-translate.json` open until tested.
3. Review the verified WinTrust signer lookup against the Rust trust helper and add a regression for Ollama disconnects while Live is running.
