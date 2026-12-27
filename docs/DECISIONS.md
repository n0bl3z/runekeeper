# Решения

## A01 (2026-12-28)

- **Версии.** Rust 1.100.1, Node 26.15.0, npm 12.2.3, Tauri 2.13.1 (tauri-build 2.8.1, CLI 2.13.1), Svelte 5.63.0, Vite 8.4.6. Прямые npm-зависимости и tauri-крейты закреплены точно, остальное — lockfiles. MSRV `1.92` — минимум, объявленный tauri 2.13.1; отдельно на 1.92 не проверялся.
- **TypeScript 6.0.3, а не 7:** `typescript-eslint` 8.77.0 поддерживает только `<6.1.0`.
- **npm:** pnpm на машине разработки не установлен, лишний инструмент не нужен.
- **Workspace** содержит только `apps/desktop/src-tauri`. Crates `er-*` появятся вместе с реальной ответственностью.
- **Capabilities:** `permissions: []`, CSP `default-src 'self'; connect-src ipc: http://ipc.localhost`. Разрешение добавляется вместе с командой, которой оно нужно; тест `tests/config.rs` при этом меняется осознанно.
- **Без Tailwind, `@tauri-apps/api` и Playwright:** в пустой оболочке им нечего делать. Playwright из раздела 4 добавить вместе с первыми экранами.
- **`bundle.active: false`:** установщики (раздел 12) — позже, после smoke test.
- **Иконка** — временная, своя (руна, `src-tauri/icons/`).
- **`<script lang="ts">` в каждом компоненте:** без него `svelte-check` не выводит типы при импорте.
