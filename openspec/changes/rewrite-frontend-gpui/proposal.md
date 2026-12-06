# Rewrite Frontend to Pure Native Rust + GPUI

## Context

Mailbox currently uses Tauri 2 + WebView2 + React/TypeScript (`src/`) atop a 9-crate Rust workspace (`crates/*`). To comply with the pure-native Rust + GPUI desktop architecture, eliminate WebView2 runtime overhead and iframe height-oscillation issues, improve keyboard-first UX, and reclaim disk space, we replace the Tauri/WebView/Node frontend with a pure native GPUI desktop frontend.

## Decisions (User-Confirmed)

1. **GPUI Stack**: `gpui-kit = "=0.11.0"` (`gpui-component 0.11.0` + `gpui-pre 0.3.14` + `gpui-pre-windows 0.3.14`), omitting any WebView feature.
2. **Cutover Strategy**: Decouple `crates/service` into a Tauri-free Rust service library; build `crates/gpui-app` (`[[bin]] name = "mailbox-app"`) producing the standard Windows ARM64 `target/release/mailbox-app.exe`. Once GPUI passes build, test, and runtime verification, remove Tauri, `src/`, `node_modules/`, Vite/Playwright configs, and update release scripts/docs.
3. **HTML Mail & Composer**:
   - Pure native Rust HTML5 safe parser & structured GPUI layout engine (paragraphs, headings, lists, collapsible quotes, bounded scrollable tables, CID & controlled remote images with default-zero network requests, typed external links with domain warning, dark-mode contrast adaptation + original light toggle, selectable text, in-body search).
   - Explicit "Open safe sanitized preview in system browser" fallback for complex marketing/multi-column templates (randomized temporary file, strict CSP, no scripts/forms/remote resources).
   - Composer preserves plain-text outbound payload with Markdown quick-formatting toolbar, native file picker (`windows-events::pick_files`), auto-save, switch guards, scheduled/delayed send, and AI draft reply.
4. **Disk Cleanup**:
   - Round 1 (completed): freed **6.70 GiB** (`target/debug`, `target/release/{deps,build,.fingerprint}`, `tools/deid-model/*openmed*`, `tools/deid-model/.venv`, old `tmp/` copies, previous backup exes, stale test/tool caches).
   - Round 2 (post-cutover): remove legacy WebView frontend assets/dependencies (`node_modules/`, `dist/`, `dist-audit/`, `src/` web tree) and clean intermediate Cargo build artifacts while preserving `target/release/mailbox-app.exe`, `target/release/deid`, `tools/deid-model/models/bert-cluener`, `tools/sandbox`, `artifacts/reliability/release-manifest.json`, and `~/.config/mailbox/`.

## Architecture

- **`crates/service` (lib `mailbox-service`, renamed from `mailbox-app` on 2026-12-03)**: Pure Rust in-process application service layer. Replaces `tauri::AppHandle` / `Emitter` / `tauri::async_runtime` / `tauri::ipc` with `platform::{AppHost, AppEvent, HostCallbacks, BinaryPayload, PickProgressSender}`. Zero `tauri` dependencies. Retains all 261 domain operations, Tokio supervisor/runtime, WinRT notifications, `winreg` autostart, CLI diagnostics, and ~429 unit tests.
- **`crates/gpui-app` (bin `mailbox-app`)**: Pure native GPUI desktop client (`unsafe_code = "forbid"`).
  - `theme.rs`: `DESIGN.md` SSOT (`sand_graphite` & `anthropic` × `light`/`dark`/`system`, 6-tier importance colors, exact typography/spacing/radius tokens).
  - `i18n.rs`: Complete zh-CN / en-US localization with zero hardcoded Chinese leaks in EN mode.
  - `actions.rs`: Unified GPUI Action & KeyContext routing (`Ctrl+K`, `j/k`, `r/a/f`, `e/v/l/z`, `s`, `u`, `c`, `/`, `?`, `x`, `Esc`, IME-safe).
  - `html_view/`: Safe HTML5 AST + GPUI structured renderer + safe browser preview export.
  - `tray_host.rs`: Native Windows `tray-icon` + `muda`, `QuitMode::Explicit`, close-to-tray, single-instance wakeup, notification activation jump, clean shutdown of managed deid server.
  - `views/`: 3-pane responsive shell, sidebar account/folder tree, virtualized message list + batch bar + advanced search, continuous native reader + attachments + AI summary + ICS RSVP, focused composer, 10-tab searchable Settings workspace (including Account Wizard/OAuth/Reauth/Sync/Notifications/Signatures/Security/Appearance/AI+Deid/TempMail/Stats/Unsubscribe), TempMail + read-only Global Inbox, Rules & Sieve, AI Digest & Cleanup Center, Contacts, Tasks, App Lock, Command Palette, Shortcut Help.

## Verification Gates & Evidence (Completed 2026-12-03)

1. `cargo fmt --all --check` — PASSED (exit 0)
2. `cargo clippy --workspace --all-targets -- -D warnings` — PASSED (exit 0, 0 warnings across all 10 crates)
3. `cargo test --workspace --no-fail-fast` — PASSED (**1,336 passed, 0 failed, 45 ignored**, final gate after UI iteration, a11y fixes and coverage work)
4. Windows ARM64 release build (`python scripts/verify_reliability.py release`) — PASSED:
   - Binary: `target/release/mailbox-app.exe` (55,931,904 bytes / 53.34 MiB)
   - PE Machine: `0xAA64` (Windows ARM64)
   - PE Subsystem: `2` (`IMAGE_SUBSYSTEM_WINDOWS_GUI`, no console window)
   - `--self-test`: exit 0
   - SHA-256: `39e16179d0451ab5b9ed501d67d690caa777ddfd256c0ee49d0357759e39317d`
   - The `ui-harness` feature (synthetic fixtures, in-memory credentials, network denial) is compiled out of this binary.
4a. Line coverage (cargo-llvm-cov, ARM64): `mailbox-service` 80.19%; `mailbox-gpui` 60.21% (user accepted the GUI gap; covered additionally by the screenshot loop and native window contracts).
4b. UI iteration loop: independent critic scores 77 → 82 → 89 → 92 (P0/P1 cleared). Native acceptance on a private desktop: DWM title bar theming, window states/snap sizes, UIA names and theme selection pass; real title-bar drag and full keyboard order remain manual checks. Evidence: [evidence/](evidence/README.md).
5. Isolated runtime smoke check (`--tray-only --observe-runtime` in clean temp profile): alive, initialized isolated `.config/mailbox`, zero crash.
6. Legacy WebView/Tauri/Node retirement completed (`src/`, `node_modules/`, `dist/`, `dist-audit/`, `package.json`, Vite/Playwright/Tauri configs removed) and final intermediate Cargo caches cleaned.

