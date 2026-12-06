# Tasks: Multi-Tier Inbox Rules and Domain Workflows

## Phase A: OpenSpec
- [x] A1. Create `.openspec.yaml`, `proposal.md`, `design.md`, `tasks.md`, and four capability specs
- [x] A2. Run `openspec validate multi-tier-inbox-rules-and-domain-workflows` and commit specification

## Phase B: Core Classification & Rule Engine
- [x] B1. Create `crates/core/src/classify/` (`types.rs`, `otp.rs`, `engine.rs`, `tests.rs`, `mod.rs`) and export via `crates/core/src/lib.rs`
- [x] B2. Implement CN/EN OTP extraction and L0 classification with hard priority (`OTP` / `Security` / `VIP` / `same-thread reply` > `List-Unsubscribe`)
- [x] B3. Extend `crates/core/src/rules/` actions (`SetCategory`, `SkipNotification`) with full backward serde compatibility

## Phase C: Storage Layer Extensions & File Split
- [x] C1. Split `crates/storage/src/store/ai_summaries.rs` into `ai_summaries/mod.rs` + submodule(s) (each <= 400 lines) and add classification merge preserving `category_override`
- [x] C2. Scope `list_jev_grade_candidates` and `count_jev_grades` in `crates/storage/src/store/ai_candidates.rs` (active account, non-trash/junk/sent/drafts, non-`ews-item:`, 90-day window)
- [x] C3. Add Snooze, category override, and L0 persistence methods in `crates/storage/src/store/messages_write.rs`
- [x] C4. Add category-filtered / snooze-aware listing & batch envelope enrichment in `crates/storage/src/store/messages_read.rs`
- [x] C5. Extend `crates/storage/src/store/scheduled_sends.rs` (Undo Send grace window) and `crates/storage/src/store/autocomplete.rs` (merge Sent / `scheduled_sends` recipients)

## Phase D: App Workflows, Rules Pre-Notify, Notifications, List & Ops
- [x] D1. Wire L0 classification & pre-notify `mail_rules` execution into `crates/app/src/rules/*` and `crates/app/src/runtime/jobs_run.rs` before `NOTIFICATION_WAKE`
- [x] D2. Fix `NotificationMode::CountOnly` in `crates/app/src/notifications/native.rs` to emit `mail://new` count/status and count as accepted
- [x] D3. Integrate L1 (`crates/app/src/ai/jev/*`) and L2 (`crates/app/src/ai/triage/*`) classification merging respecting `category_override`
- [x] D4. Add `message_set_category` & `message_snooze` in `crates/app/src/message/ops.rs`, Undo Send `grace_secs` support in `crates/app/src/message/compose/scheduled.rs`, and category filtering / batch enrichment / auto-unsnooze in `crates/app/src/message/list.rs`

## Phase E: Verification & Delivery
- [x] E1. Verify all modified/created files are <= 400 lines
- [x] E2. Run `cargo fmt --all --check`, `cargo clippy -p mailbox-core -p mailbox-storage -p mailbox-app --all-targets -- -D warnings`, and `cargo test -p mailbox-core -p mailbox-storage -p mailbox-app`
- [x] E3. Commit implementation with `git notes` and report on board to `@verifier-backend`
