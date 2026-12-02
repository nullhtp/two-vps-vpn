# Proposal

## Why

Non-technical users setting up `VPNAccess` often do not yet have two compatible VPS servers and struggle to pick the right virtualization, CPU architecture, OS, and IPv4/IPv6 options in a hosting panel. Providing an offline, visual, step-by-step VPS registration guide directly inside the setup flow removes this onboarding barrier and prevents common preflight failures (missing IPv6, unsupported OS or ARM architecture, disabled TUN, or low-disk/low-traffic plans).

## What Changes

- Add a bilingual (RU/EN) multi-step VPS registration guide modal (`VpsGuideModal`) accessible from both the first-run welcome screen (`/welcome`) and the two-server setup form (`/setup`) without clearing entered server drafts.
- Present a complete, scannable specification of all mandatory VPS parameters for both Server A (Russia) and Server B (abroad) separately from practical sizing and billing recommendations.
- Include a 6-step visual walkthrough adapted from Stage 1 of the provided Google Doc (using FirstByte as a concrete visual example while noting that any compatible KVM provider works), showing how to order both servers (Russia + abroad), select Ubuntu or Debian 12/13 and verify public IPv4 + IPv6, and copy/paste credentials from the activation email into the setup wizard.
- Redact all PII and credentials (emails, balances, existing server IPs/IDs/domains, login-IP notifications, recipient name, and the entire VMmanager credentials block) from the 5 Stage-1 screenshots, resize/compress them to WebP, embed them in the desktop binary, and serve them locally under session authentication and strict offline Content-Security-Policy with click-to-zoom inspection.
- **Out of scope**: Stages 2–3 of the source Google Doc (single-server AmneziaVPN client setup and sharing), external network image loading, and hosting provider API integrations or automated purchasing.

## Capabilities

### New Capabilities

### Modified Capabilities

- `guided-web-setup`: Add an interactive bilingual step-by-step VPS registration guide modal accessible from Welcome and Setup (preserving form drafts), a complete mandatory two-VPS parameter specification, and offline-embedded sanitized guide screenshots served through the authenticated local web server.

## Impact

- **Desktop Web UI (`crates/desktop/web-app/`)**: New `src/components/VpsGuideModal.tsx`, updates to `src/pages/SetupPage.tsx`, `src/pages/WelcomePage.tsx`, and `src/lib/i18n.ts`, plus static assets in `public/guide/step-*.webp` built into `crates/desktop/web/`.
- **Desktop Web Server (`crates/desktop/src/web/`)**: `assets.rs` (`include_bytes!` for guide WebP assets) and `mod.rs` (authenticated `GET /guide/<filename>` route with `image/webp` and offline CSP).
- **Tests (`crates/desktop/tests/web.rs`)**: Coverage for authenticated `/guide/*.webp` serving, 403 unauthenticated/bad-Host rejection, 404 on unknown filenames, and offline CSP cleanliness.
- **Documentation (`README.md`, `README.en.md`)**: Brief note in first-run instructions referencing the built-in VPS registration guide.
