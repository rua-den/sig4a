# Claude–Codex Bridge 0.2.1 · Windows x64

Standalone Rust demo. No change to SIG4A or its workspace. The Windows receiver uses only the Rust standard library and Windows system APIs. No local Python runtime or admin rights required.

## Run

Put Git for Windows, a signed-in Windows Codex CLI and cloudflared on PATH. The first test only requires Git. Double-click the executable and choose an option.

1. Run local HTTP and Git tests with simulated review.
2. Exercise the real Codex CLI on the fixed demo. This uses your quota.
3. Type YES to open a temporary public Cloudflare Quick Tunnel. Only do this with authorization. Copy the generated PROMPT.txt into an approved Claude Cloud session. Its Python snippet runs in the cloud. Close the editor and exit the menu with 0. Keep Windows awake and signed in.
4. Reopen the app and check the latest status. HTTP 202 only means applied. PASS also requires Codex approval and a verified push to the local bare sink.git.
5. Stop the latest waiting receiver. This does not cancel a review already running.
6. Open %LOCALAPPDATA%\ClaudeCodexRustDemo for per-run status, logs and the disposable repositories. Do not share raw logs. Remove old run folders when idle.

CLI equivalents are test, review, start, status, stop and folder. The receiver is a background process for one delivery, not a persistent Windows service.

## Scope

Only POST /demo with the exact built-in hello.txt patch is accepted. The random bearer is disposable and expires with the listener after one accepted request or about 15 minutes. It is visible in the generated prompt and may remain in chat history. Close the tunnel before review. Never send private code, reusable credentials or company data. Stop if policy blocks the endpoint.

The demo has no GitHub push, generalized patch execution or remote control. It uses a separate new repository per run and a local bare Git destination. Review runs with codex exec in read-only mode. A response other than exact PASS blocks the push. Quick Tunnel URLs change per run. Keep one receiver active at a time.

## Build from this directory

Use a stable Rust toolchain and Git. On Windows run cargo test followed by cargo build --release --locked. For cross-compilation install MinGW-w64 and the x86_64-pc-windows-gnu Rust target, then run cargo build --locked --release --target x86_64-pc-windows-gnu.

The release was cross-compiled on Linux. The HTTP and Git tests use real loopback and Git. Cloudflare and Codex were simulated in the integration smoke test. Native Windows and a live Claude delivery remain unverified.
