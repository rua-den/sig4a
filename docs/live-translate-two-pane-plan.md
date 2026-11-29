# Live Translate: two reading panes

Base: `codex/gemma-live-harper` at `274ad81`. Do not merge or call Windows accepted on the basis of a Linux check.

1. Prioritize two equal, labeled reading panes with independent review scroll and responsive stacking. Show explicit Start / Pause / Stop; put audio device, options and setup behind a keyboard-accessible disclosure. Keep the active source visible and leave capture opt-in.
2. Keep up to 120 finalized English segments in native session memory; associate Vietnamese by exact sequence and English source, never by adjacency or poll timing. Mark untranslated rows pending, skipped when a later translation completes, or unavailable on provider failure. Never persist transcripts. Clear on pause/stop, view loss, failure, or new session. Keep the existing helper queue/backpressure; do not claim complete Vietnamese output under load.
3. Run bounded-history, exact pairing, delayed Vietnamese, no-HTML, reconnect/clear, and no-extra-traffic regression checks. Verify wide and compact UI in a browser harness, then use Windows/WebView2 and real audio/Gemma for release acceptance.

Design input: UI/UX Pro Max upstream `968fb31`, design-system and UX focus queries. Applied its Minimalism & Swiss grid, readable type, visible focus and low motion. Kept Sig4a's palette, bundled system fonts and desktop hierarchy instead of adding a marketing-page pattern or remote font.

## Verification status

- PASS: Linux Chromium, exact dashboard markup/scripts with a synthetic bridge, wide 1363 px and compact 390 px. Both English rows remained visible, delayed Vietnamese aligned to its original row, missing Vietnamese showed pending, options were collapsed, Stop cleared both panes, and the compact layout had no caption-grid horizontal overflow.
- PASS: Windows MSVC-target type-check of the exact `live.rs` module and its test code with the locked dependency versions used by the module; this is not Windows execution.
- PASS: existing Quick Check JavaScript shim and `git diff --check`.
- OPEN: Full cross-check stopped in the `ring` dependency because this Linux machine lacks `lib.exe` and the MSVC C toolchain. Windows dashboard build, native test execution, WebView2, and real audio/Gemma latency remain unverified. No new installer or merge.

## Follow-up: keep the meaning across pauses

- [x] Context: display finalized EN immediately; pass at most two preceding EN fragments to the pinned local Gemma separately from the target. Keep original sequence and source in the callback.
- [x] Continuation: when EN ends in an obvious connector, let VI look ahead for at most one second (from EN enqueue time). No delay for other rows; don't merge, repeat, or rewrite previous rows.
- [x] Checks: context bound/order, prompt structure and delimiters, deadline, newer-EN/older-VI pairing and drop-oldest behavior, fresh session, two-pane and settings screenshots.
- [ ] Windows acceptance: compiled dashboard + packaged helper, real audio, exact Gemma, notes on translation coverage, meaning and EN-to-VI latency. Keep open until exercised; do not merge.


### Follow-up verification

- PASS: `dotnet run -c Release --project tools/live_translate_runtime/tests/ProtocolSmoke.csproj`. Tests cover chronological bounded history including a skipped target, uncontaminated target identity, UTF-8 cap, an early continuation, a late continuation, expiry without a next segment, and cancellation.
- PASS: isolated compile of the exact translation worker and context queue; this is not a build or run of the Windows helper. Quick Check's JS fixture and `git diff --check` also pass.
- PASS: Chromium with synthetic captions, exact dashboard HTML. Both EN and VI rows displayed; Stop cleared captions; Live Options and Cài đặt → Local AI readiness show the limits; returning to Live does not restore previous captions. Screenshots are not evidence of Gemma output.
- OPEN: On Windows, rebuild the helper as well as the dashboard. Try “The battery is almost empty” → “Charge it before the next test”, a split “Let's postpone until” → “next Thursday at three”, and “Actually, make that four.” Verify meaning, no copied context, no duplicate rows, and correct numbers. Repeat with a burst and record missing VI rows and EN-to-VI delay; check a quick Stop/Start while a phrase is waiting. Real Windows/audio/Gemma quality and latency are not certified.
