# Tasks: Polish Application Shell, Settings Center, Form Controls, and Design Tokens

## Phase A: OpenSpec
- [x] A1. Create `.openspec.yaml`, `proposal.md`, `design.md`, `tasks.md`, and 4 capability specs under `openspec/changes/polish-shell-settings-and-controls/`
- [x] A2. Run `openspec validate polish-shell-settings-and-controls` and commit specification with `git notes`

## Phase B: Tokens, Primitives, Form Controls & Nav State
- [x] B1. Extend `src/styles/tokens.css` with `--control-h*`, `--transition-*`, `--scrollbar-*`, and dark-mode contrast/border refinements
- [x] B2. Update `src/styles/primitives/setting-btn.css` & `setting-compose.css` (`:focus-visible`, `.btn-danger`, hover vs active separation on `.settings-nav-item`, unified select/time/number/disabled/invalid states)
- [x] B3. Create `src/components/ui/Switch.tsx` and `src/components/ui/Checkbox.tsx`, and update `SettingToggle` in `src/settings/shared.tsx`
- [x] B4. Refactor `src/settings/{notifications,sync,appearance,security,signatures,ai,aiTriage,jev}.tsx` and extract `src/settings/deid.tsx` so all toggles/checkboxes/buttons use unified controls and every file is <= 400 lines
- [x] B5. Implement single-source-of-truth navigation highlight helper + pass `workspaceView` through `App.tsx`, `App.panes.tsx`, `Sidebar.types.ts`, `Sidebar.tsx`, `Sidebar.block.tsx`, and `SidebarSmartFolders.tsx`
- [x] B6. Add `src/styles/app/polish-controls.css` and `src/styles/app/polish-shell.css` and import them at the end of `src/styles/app.css` (settings layout, granularity responsive alignment, sidebar 2-layer account header & `tabular-nums` badges, thin scrollbars, `prefers-reduced-motion`, zero `<11px` font sizes)

## Phase C: Verification, Visual Audit & Delivery
- [x] C1. Add Vitest tests for `Switch`, `Checkbox`, `resolveSidebarActiveState`, and `formatBadgeCount`; run `pnpm exec tsc --noEmit` and `pnpm test`
- [x] C2. Build with `$env:VITE_ENABLE_MOCK="1"`, preview on a free port, capture Playwright screenshots at `1440x900` (light & dark), `900x560`, and `390x844` into scratch folder, inspect every image via `read_file`, and fix any visual issues
- [x] C3. Stop preview server by port PID, run clean `pnpm build` (verify no mock bundle in `dist/assets/`), verify <= 400 line rule and file boundaries, mark tasks `[x]`, commit with `git notes`, and report to `@verifier-polish`
