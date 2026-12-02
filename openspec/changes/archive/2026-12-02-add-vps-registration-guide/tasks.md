# Tasks

## 1. Sanitize, compress, and embed guide screenshots

- [x] 1.1 Prepare the 5 Stage-1 screenshots from the source Google Doc (`image10.png` → `step-1-order.webp`, `image4.png` → `step-2-datacenter.webp`, `image8.png` → `step-3-tariff.webp`, `image1.png` → `step-4-os-network.webp`, `image11.png` → `step-5-email.webp`): redact top-right email/balance, mask existing server rows (IDs, domains, IPs) in `image10.png`, redact login-IP notification toasts in `image4.png`/`image8.png`/`image1.png`, crop `image11.png` above the `VMmanager` section and redact recipient name and server domain, resize to max width 1280px, export WebP (`q=82`) to `crates/desktop/web-app/public/guide/`, and visually inspect all 5 WebP files to verify zero personal data/credentials and total size under 400 KB.
- [x] 1.2 Add `guide_image(name: &str) -> Option<&'static [u8]>` in `crates/desktop/src/web/assets.rs` and authenticated `GET /guide/<filename>` routing (`Content-Type: image/webp` + `CSP_HEADER`, 404 on unknown names) in `crates/desktop/src/web/mod.rs`, add tests in `crates/desktop/tests/web.rs` verifying 200 + `image/webp` + CSP when authenticated, 403 when unauthenticated or bad `Host`, and 404 on unknown/traversal filenames, and verify `cargo test --locked -p vpn-desktop --test web` passes.

## 2. Bilingual guide copy, interactive modal UI, and docs

- [x] 2.1 Add complete Russian and English guide translations (all mandatory two-VPS parameters, sizing/billing recommendations, 6 walkthrough steps, screenshot alt texts and captions including English notes for Russian panel labels, modal controls, and zoom labels) to `crates/desktop/web-app/src/lib/i18n.ts` and verify `npm run typecheck` passes in `crates/desktop/web-app`.
- [x] 2.2 Implement `crates/desktop/web-app/src/components/VpsGuideModal.tsx` on top of `Dialog` with a 6-step navigation bar (Back/Next + clickable step pills), structured mandatory-vs-recommended parameters view, `/guide/step-*.webp` images with click-to-zoom lightbox (closing zoom without closing the modal on Escape/click), and external `https://firstbyte.ru/` link (`target="_blank" rel="noopener noreferrer"`), and verify `npm run typecheck` passes.
- [x] 2.3 Wire `VpsGuideModal` into `crates/desktop/web-app/src/pages/SetupPage.tsx` (accessible from the Step 1 form without resetting `draft` fields) and `crates/desktop/web-app/src/pages/WelcomePage.tsx`, rebuild `crates/desktop/web/` via `npm run build` in `crates/desktop/web-app`, and verify `crates/desktop/web/guide/step-*.webp` exist and `cargo test --locked -p vpn-desktop --test web` passes including `embedded_frontend_assets_are_offline_bilingual_and_csp_clean`.
- [x] 2.4 Update `README.md` and `README.en.md` first-run instructions to mention the built-in step-by-step VPS registration guide available during setup, and verify markdown links and wording match across both languages.

## 3. Full workspace verification

- [x] 3.1 Run `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, and `python3 -B -m unittest discover -s tests -p "test_*.py"` and confirm all checks pass cleanly.
- [x] 3.2 Launch the local Web UI (`./vpn web --no-open`) and verify opening the guide from `/welcome` and `/setup`, switching RU/EN, stepping through all 6 steps, loading all 5 `/guide/step-*.webp` images with zero external requests, zooming and closing a screenshot, and preserving partially entered server fields on `/setup` after closing the modal.
