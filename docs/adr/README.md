# Architecture decision records

| ADR | Title | Status |
|---|---|---|
| [0001](0001-ui-tauri-svelte.md) | Desktop UI with Tauri 2, Svelte 5 and TypeScript | Superseded by ADR-0031 (Tauri stays until the egui app reaches parity) |
| [0002](0002-arrow-datafusion.md) | Data engine on Apache Arrow and DataFusion | Accepted |
| [0003](0003-vertipaq-xpress9-cleanroom.md) | Clean-room XPress9, ABF and VertiPaq decoding (with license research) | Accepted (UNVERIFIED items not cleared: the owner accepts their risk in ADR-0032; "no encoders" superseded by ADR-0031) |
| [0004](0004-desktop-ready-architecture.md) | Desktop-ready architecture | Accepted |
| [0005](0005-rust-svg-renderer.md) | Report rendering in Rust (DataView → scene graph → SVG) | Accepted (§6 interaction superseded by ADR-0006) |
| [0006](0006-interaction-state.md) | Report interaction state lives outside the document | Accepted |
| [0007](0007-command-registry.md) | Command registry (pbi-ops): one typed command catalog for CLI, RPC, app and agents | Accepted |
| [0008](0008-ai-layer.md) | Opt-in AI layer (pbi-ai) as a registry plugin: capability contract, providers, consent, keychain-only keys | Accepted |
| [0009](0009-naming-dashcraft.md) | Public product name DashCraft (formerly pbiview): `dashcraft` binary with a `pbiview` alias, `DASHCRAFT_*` variables, app identifier `io.github.jxck-s.dashcraft`, `NOTICE` | Accepted (name chosen "for now"; reversible; trademark search waived by ADR-0032); §2, §4, §5 superseded by ADR-0010 |
| [0010](0010-dashcraft-everywhere.md) | DashCraft everywhere: no `pbiview` aliases or internal names (`dashcraft-cli`, `dashcraft-app`, `DASHCRAFT_*`, `dashcraft.*` keys) | Accepted |
| [0011](0011-desktop-ground-truth.md) | Ground-truth recordings from Power BI Desktop: black-box DAX queries over ADOMD.NET, committed corpora and recordings, a value-by-value comparison test and a deviation ledger that only shrinks | Accepted |
| [0012](0012-revisioned-document-state.md) | Revisioned document state and edit transactions | Accepted |
| [0013](0013-save-conflicts-and-recovery.md) | Save, external changes and recovery | Accepted |
| [0014](0014-serialization-contract.md) | Serialization contract and generated identifiers | Accepted |
| [0015](0015-accessibility-target.md) | Accessibility target and verification | Accepted (decision 3, how the screen-reader runs are done, superseded by ADR-0030) |
| [0017](0017-cultures-and-regional-settings.md) | Cultures and regional settings: a std-only layer-0 `pbi-locale` crate shared by M, DAX and the renderer, the model's or the call's culture with `en-US` as default, never the OS locale, hand-written tables checked against Desktop | Accepted |
| [0021](0021-offline-geodata.md) | Offline maps and geodata: public-domain Natural Earth boundaries and places bundled in `pbi-render` within a 512 KiB budget, offline geocoding only, a vector basemap without tiles | Accepted |
| [0029](0029-tmdl-reader-ground-truth.md) | Ground truth from Microsoft's TMDL reader: TOM's `TmdlSerializer` as a black-box oracle for TMDL validity, under ADR-0011's rules (0016 to 0028 are reserved for the proposals in DESKTOP-PLAN) | Accepted |
| [0030](0030-screen-readers-in-ci.md) | Screen-reader smoke tests in CI: Guidepup drives NVDA, VoiceOver and Orca on hosted runners along each milestone's journey; Narrator's evidence is the UI Automation tree; a person listens before the 1.0 audit | Accepted |
| [0031](0031-bicraft-port-and-platform-expansion.md) | Port BIcraft where it is ahead (with attribution from the first commit), move the app to egui, write PBIX, and run local, on an own server, on Fabric and on the Power BI service; network only opt-in and user-initiated; playbook in [PORTING-BICRAFT.md](../PORTING-BICRAFT.md) | Accepted |
| [0032](0032-legal-risk-acceptance.md) | Owner's risk acceptance: releases ship PBIX data decoding and encoding with ADR-0003's UNVERIFIED rows uncleared, and the name without a trademark search; no clearance is claimed, the clean-room rules are unchanged, and a claim is handled when it arrives | Accepted |

New ADRs use the next number and the sections Status, Context, Decision, Alternatives considered, Consequences. To change a decision, write a new ADR and mark the old one "Superseded by ADR-NNNN". Don't rewrite history.
