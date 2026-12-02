# Design

## Context

`VPNAccess` ships as a standalone native binary per OS/architecture (`crates/desktop`) serving an embedded React frontend (`crates/desktop/web/`, compiled from `crates/desktop/web-app/`). See `proposal.md` for motivation and `specs/guided-web-setup/spec.md` for behavioral contracts.

Key existing architectural constraints:
- **Zero Node.js in CI and zero new Cargo dependencies**: The Rust workspace builds directly from committed `crates/desktop/web/` assets (`crates/desktop/src/web/assets.rs`). Adding npm packages or Cargo crates is unnecessary and avoided.
- **Session authentication and strict offline CSP**: `crates/desktop/src/web/mod.rs` enforces loopback `Host`/`Origin` checks, `vpn_session` cookie validation, and `CSP_HEADER` (`default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'`).
- **Existing asset hygiene tests**: `crates/desktop/tests/web.rs` (`embedded_frontend_assets_are_offline_bilingual_and_csp_clean`) asserts that `/` and `/styles.css` contain no `http://`/`https://` and `/app.js` contains no `fetch("http`, `src="http`, `href="http`, or `url(http`.
- **Existing UI primitives**: `crates/desktop/web-app/src/components/ui/Dialog.tsx` already implements a portal-based modal with Escape key dismissal and backdrop click handling, and `crates/desktop/web-app/src/lib/i18n.ts` manages bilingual RU/EN copy.

## Goals / Non-Goals

**Goals:**
- Provide an offline, bilingual, 6-step VPS registration guide modal (`VpsGuideModal`) accessible from both `WelcomePage` and `SetupPage` without losing entered server drafts.
- Surface all mandatory two-VPS technical parameters (verified against `crates/application/src/plan.rs` and `crates/platform/resources/session.sh`) clearly separated from sizing/billing recommendations.
- Embed sanitized, WebP-compressed Stage-1 screenshots inside the desktop binary and serve them strictly behind session authentication and offline CSP with click-to-zoom inspection.

**Non-Goals:**
- Implementing Stages 2–3 of the source Google Doc (single-server AmneziaVPN client setup and sharing).
- Loading screenshots from external URLs or querying hosting provider APIs.
- Adding new Cargo or npm dependencies, or introducing a separate `/setup/guide` page route.

## Decisions

### 1. Sanitization and WebP compression of the 5 Stage-1 screenshots
- **Choice**: Prepare 5 static WebP images (`max-width: 1280px`, WebP `quality=82`) from the Stage-1 Google Doc images during implementation (offline preprocessing with Pillow/`cwebp`, not at build time or runtime):
  - `image10.png` → `step-1-order.webp`: Redact top-right email and account balance, and mask/blur all existing server table rows (server IDs, domains, and IPs).
  - `image4.png` → `step-2-datacenter.webp`: Redact top-right account balance and the bottom-right login-IP notification toast.
  - `image8.png` → `step-3-tariff.webp`: Redact top-right email/balance and the bottom-right login-IP notification toast.
  - `image1.png` → `step-4-os-network.webp`: Redact top-right email/balance and the bottom-right login-IP notification toast.
  - `image11.png` → `step-5-email.webp`: Crop the image immediately below the `Информация о сервере` block so the entire `VMmanager` credentials section is removed, and redact the recipient name and server domain name (`vm*.firstbyte.club`).
- **Rationale**: Raw PNGs total ~2.0 MB and expose personal account data and live credentials (`VMmanager` login/password, email, server IPs, login IPs). Cropping/redacting and converting to 1280px WebP eliminates all PII/credentials while shrinking total payload to ~150–300 KB (~1% of the desktop binary).
- **Alternatives**: Base64 data URIs inside `app.js` (rejected because it inflates `/app.js` and slows initial JS parsing on every page load) or raw PNGs (rejected due to binary bloat).

### 2. Static `include_bytes!` allowlist in `assets.rs` and authenticated `/guide/<filename>` route in `mod.rs`
- **Choice**:
  - Place the 5 WebP files in `crates/desktop/web-app/public/guide/` so Vite copies them verbatim to `crates/desktop/web/guide/` during `npm run build` and serves them in `npm run dev`.
  - Add `pub fn guide_image(name: &str) -> Option<&'static [u8]>` in `crates/desktop/src/web/assets.rs` using an explicit `match` over the 5 exact filenames (`step-1-order.webp` .. `step-5-email.webp`) backed by `include_bytes!("../../web/guide/...")`.
  - In `crates/desktop/src/web/mod.rs` (`WebApp::handle`), after `check_origin_and_host` and `check_session`, handle `("GET", path) if path.starts_with("/guide/")` by looking up `assets::guide_image(path.trim_start_matches("/guide/"))` and returning `200` with `Content-Type: image/webp` and `CSP_HEADER`, or `404` JSON if absent. Note that the existing SPA fallback (`!path.contains('.')`) naturally avoids matching `.webp` filenames.
- **Rationale**: An explicit static allowlist prevents any path-traversal or arbitrary-file exposure, enforces session + `Host` authentication on every image request, and uses the existing `CSP_HEADER` (`img-src 'self' data:`) without modification.
- **Alternatives**: Dynamic directory embedding or filesystem reads (rejected as unnecessary surface area and incompatible with single-binary embedding).

### 3. Reusable `VpsGuideModal` mounted in `WelcomePage` and `SetupPage`
- **Choice**:
  - Implement `crates/desktop/web-app/src/components/VpsGuideModal.tsx` on top of `Dialog` (`className="max-w-3xl max-h-[90vh] flex flex-col overflow-hidden"`), containing a header, clickable 6-step pill bar, scrollable body, and footer with Back/Next/Close controls.
  - Structure the 6 steps as:
    1. **Mandatory Parameters & Recommendations**: All mandatory specs for both servers (2 separate VPS: Russia + abroad, KVM, `x86_64`, Ubuntu or Debian 12/13 for auto-Docker or preinstalled Docker+Compose on other Linux, ≥1 host-bound public IPv4, ≥1 public routed IPv6 + A↔B IPv6 reachability, `/dev/net/tun` enabled, `root`/`sudo` SSH) clearly separated from practical recommendations (≥1 vCPU, ≥1 GB RAM, ≥10 GB SSD, no control panel, sufficient traffic e.g. `KVM-SSD-1-FIN` over `START`, 1–3 month billing).
    2. **Account & Virtual Servers Order**: Creating an account (with external link `https://firstbyte.ru/` using `target="_blank" rel="noopener noreferrer"`) and opening Virtual Servers → Order (`step-1-order.webp`).
    3. **Datacenters (Russia + Abroad)**: Ordering Server A in Russia (e.g. Moscow) and Server B abroad (e.g. Finland, Netherlands, Germany) (`step-2-datacenter.webp`).
    4. **Plan Selection**: Choosing a plan meeting RAM/disk/traffic needs (e.g. `KVM-SSD-1-FIN` vs `START`) (`step-3-tariff.webp`).
    5. **OS, IPv4/IPv6 & Payment**: Selecting `Ubuntu` (e.g. 24.04 amd64) or `Debian 12/13`, verifying `IPv4 = 1` and `IPv6 = 1`, keeping no control panel, and paying for 1–3 months (`step-4-os-network.webp`).
    6. **Activation Email & Paste into Setup**: Locating IP, `root`, and password in the activation email (`step-5-email.webp`) and using "Paste from email" in the setup wizard.
  - Include click-to-zoom lightbox state inside `VpsGuideModal` (clicking a screenshot enlarges it in a high-z-index overlay dismissible via click, close button, or Escape—stopping Escape propagation when zoomed so only the zoom overlay closes rather than the entire modal).
  - Open `VpsGuideModal` via local `useState(false)` in both `WelcomePage.tsx` (button near the checklist / actions) and `SetupPage.tsx` (help button in the Step 1 form header).
- **Rationale**: Keeping `VpsGuideModal` local to `SetupPage` guarantees `draft` (addresses, passwords, login, port, `ssh_config`, `sni`, `enroll_key`) stays in React memory untouched. In React JSX, an anchor `<a href="https://firstbyte.ru/" ...>` compiles to a JS function call property `{ href: "https://firstbyte.ru/" }`, not the literal substring `href="http`, preserving `web.rs` asset checks.
- **Alternatives**: Dedicated `/setup/guide` route (rejected because unmounting `SetupPage` would lose unsaved form state unless `draft` were lifted to global context).

### 4. Bilingual localization with EN captions for Russian example screenshots
- **Choice**: Add all guide copy to `crates/desktop/web-app/src/lib/i18n.ts` (`ru` and `en`). Because the FirstByte example screenshots show a Russian control panel, include brief English translations of key Russian panel terms inside the English step descriptions and screenshot captions (e.g., *Заказать = Order*, *Дата-центр = Datacenter*, *Оплатить = Pay*).
- **Rationale**: Satisfies `local-web-app` bilingual requirements cleanly without duplicating or artificially editing screenshots.

## Risks / Trade-offs

- **Hosting provider UI drift**: FirstByte's panel layout, tariffs, or prices may change over time. → Lead Step 1 with provider-agnostic mandatory parameters and label FirstByte explicitly as an example so any compatible KVM provider can be used.
- **Accidental PII/credential exposure in bundled images**: Source screenshots contained live credentials (`VMmanager`) and personal details. → Enforce explicit redaction/crop coordinates in `tasks.md` and mandate visual inspection of every generated `.webp` file before building.
- **Desktop binary size growth**: Embedding 5 images increases executable size. → Resize to max 1280px width and WebP compress (`q=82`), keeping the total addition under 400 KB.
- **Escape key handling in nested zoom overlay**: Pressing Escape while zoomed could close the parent `Dialog` unexpectedly. → Handle `Escape` in capture phase inside the zoom overlay (`stopPropagation()`) while zoomed, or close the zoom overlay first before `Dialog`'s listener runs.
