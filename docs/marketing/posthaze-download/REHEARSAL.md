# Rehearsal Notes — Posthaze Download Demo

- **Component:** `index.tsx` (`PosthazeDownloadDemo`), `style.css`
- **Design sizes:** `760 × 440` (wide) and `358 × 340` (`compact` below `560px`)
- **UI References:**
  - `docs/screenshots/posthaze-browser-extension.png` (`UI online` badge, `#E58A35` accent, `#22C55E` online status)
  - `docs/screenshots/posthaze-ui-micaDark-main-window.png` (`POSTHAZE` `v0.3.1` dark Mica styling, `SEGMENTS (8)`, throughput curve)
  - `docs/screenshots/posthaze-ui-micaDark-progress-window.png` (`DOWNLOAD PROGRESS` layout, 3-column metrics strip, 8-segment `Disk Checkpoint` ruler, live throughput chart)
- **Verification (`scripts/film.mjs --gate`):**
  - Wide (`?capture=posthaze-download`, 13 frames @ 800ms): `rehearsal passed` (0 never-intentional lines, 0 loop seam warnings).
  - Compact (`--width 390`, 9 frames @ 1200ms): `rehearsal passed` (0 never-intentional lines, 0 loop seam warnings).
- **Host integration:** Update the `../../kit/index` import in `index.tsx` to point to your Stageshow `kit/` path when embedding into a React site or landing page.
