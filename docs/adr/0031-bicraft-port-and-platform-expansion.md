# ADR-0031: Port BIcraft, move the app to egui, and run anywhere (local, own server, Fabric, Power BI service)

- Status: Accepted
- Date: 2026-12-23
- Deciders: DashCraft owner
- Supersedes: [ADR-0001](0001-ui-tauri-svelte.md) (Tauri 2 + Svelte UI); the "no encoders" part of
  [ADR-0003](0003-vertipaq-xpress9-cleanroom.md); the "Writing PBIX is out of scope" save-format note
  and the offline-only network rule of AGENTS.md (golden rules 5 and 9); takes the place of the
  reserved ADR-0023 (PBIX writing) and ADR-0025/ADR-0026 (online integration) proposals of
  [DESKTOP-PLAN.md](../DESKTOP-PLAN.md), and moves several of its explicit non-goals into scope
- Related: [ADR-0007](0007-command-registry.md), [ADR-0008](0008-ai-layer.md),
  [ADR-0011](0011-desktop-ground-truth.md), [ADR-0015](0015-accessibility-target.md),
  [ADR-0030](0030-screen-readers-in-ci.md); the playbook is [docs/PORTING-BICRAFT.md](../PORTING-BICRAFT.md)

## Context

[BIcraft](https://github.com/digorpeptra/BIcraft) is an independent Rust project that opens, edits
and writes Power BI files. It is licensed MIT OR Apache-2.0, a licence that allows us to copy and
modify its code. It is about 3.5 times our size in Rust and ahead of us in breadth:

- writing full PBIX files (XPress9 compression, VertiPaq and metadata writers);
- about 80 database, file and cloud connectors and DirectQuery folding;
- a server mode with sign-in, access levels, embedding, a Kubernetes controller and Helm charts;
- a browser app; 13 report templates; 14 custom visuals; Git diff and merge of projects; seven UI
  languages;
- an egui desktop app, with no webview and no Node toolchain.

By its own documentation, much of that breadth is not validated:
- most connectors were tested only against fake or test servers;
- DirectQuery results were never compared with Power BI Desktop;
- the server is a preview;
- the macOS window was never checked by hand.

DashCraft is ahead where we have invested:
- computed values checked against recorded Power BI Desktop results (ADR-0011);
- advanced modeling (M11);
- accessibility with screen readers in CI (ADR-0015, ADR-0030);
- fuzzing and the no-panic rule;
- native installers, including Windows and Linux on ARM64;
- the opt-in AI layer.

The owner wants DashCraft to be a superset that is better than BIcraft. It should take what BIcraft does better and keep what we do better. It should run in every setting a Power BI user works in:

1. fully local and offline;
2. against the user's own DashCraft server;
3. against Microsoft Fabric;
4. against the existing Power BI service and other Microsoft services.

## Decision

1. **Port BIcraft where it is ahead, with attribution from the first commit.**
   - BIcraft code is reused under the MIT option of its licence.
   - Every ported file keeps a provenance header, and `THIRD_PARTY_NOTICES.md` carries BIcraft's copyright line and the MIT text from the commit that adds the code. The licence requires this. It cannot wait for a later release, because every push to this public repository distributes the code.
   - Material that BIcraft itself took from third parties (DeckCraft, d3, Lucide, Microsoft's XPress9, CLDR, fonts, schemas) carries that party's notice as well.
   - The rules, the crate mapping and the per-wave process are in [docs/PORTING-BICRAFT.md](../PORTING-BICRAFT.md).
2. **Port into DashCraft's architecture; don't vendor BIcraft as-is.**
   - Ported code lands in `pbi-*` crates, or in new crates under the layer rules.
   - Every capability is a `pbi-ops` registry command first.
   - Names follow ADR-0010; no `bicraft` identifiers, branding or logos.
   - Computed values meet the Desktop ground-truth bar of ADR-0011.
   - Where our implementation is better (DAX evaluator coverage, the M library checked against Desktop, TMDL fidelity, modeling commands, accessibility), ours stays and BIcraft's only fills gaps.
3. **The desktop app moves to egui/eframe** (superseding ADR-0001).
   - A new egui front end is built beside the Tauri app as a thin adapter over the registry.
   - It keeps DashCraft's Power BI Desktop-style layout, not BIcraft's DeckCraft-derived chrome (AGENTS.md §10).
   - The Tauri/Svelte app is retired only when the egui app reaches the parity checklist in the playbook.
   - The parity checklist includes the accessibility target: AccessKit names, roles and focus. The ADR-0030 screen-reader journeys re-pointed at the egui app join the checklist once those runs are re-enabled; they are paused since 2026-12-23.
   - The same egui app compiled to WebAssembly, or served by the DashCraft server, is the browser app.
4. **Four deployment modes, one registry.**
   - **Local** stays the default and needs no network.
   - **Own server**: a `dashcraft-server` front end, with sign-in (OIDC/Entra), access levels, embedding, Docker, Helm and Kubernetes.
   - **Microsoft Fabric** and the **Power BI service**: workspaces, semantic models over the XMLA endpoint, the REST APIs, OneLake, deployment pipelines, publish and download.
   - **Microsoft services**: SharePoint, OneDrive, Azure storage, Dataverse and similar, through connectors.
   - All four reach the same registry commands.
5. **Network access becomes allowed, but only on the user's action, opt-in and with consent.**
   - Network code may live only in the connector, cloud and server crates that `cargo xtask layers` lists, plus `pbi-ai` (ADR-0008).
   - Nothing connects unless the user starts it, or a server operator configures it.
   - Credentials live only in the OS keychain or the server's secret store; there is no telemetry.
   - Tests never use the real network. They use local fake servers, or recordings that contain no tenant data (golden rules 2 to 4).
6. **PBIX writing is in scope**, including XPress9 compression and VertiPaq and metadata writers (superseding the "no encoders" part of ADR-0003). The legal-review caveat of ADR-0003 on UNVERIFIED rows still applies to shipping PBIX data paths.
7. **Embedded scripts stay unexecuted** (golden rule 6 unchanged). BIcraft's R and Python script steps in Power Query, and the R/Python visuals, are not ported until a separate ADR decides sandboxing and consent.
8. **Packaging is cleaned up.**
   - One release workflow keeps native installers (MSI/EXE, DMG, deb/rpm, AppImage, on x64 and ARM64).
   - It adds BIcraft-style portable archives, a portable mode and server images (Docker, Helm).
   - Without a webview, the Linux packages no longer need WebKitGTK.

## Alternatives considered

| Option | Why not chosen |
|---|---|
| Keep building everything ourselves, BIcraft as inspiration only | Too slow to reach its breadth; the licence allows reuse. |
| Fork BIcraft and move DashCraft's work into it | Loses our history, registry contract, ground truth, naming and the rules that make DashCraft trustworthy; BIcraft carries DeckCraft chrome we don't want. |
| Vendor BIcraft's crates unchanged next to ours | Two models, two DAX engines, two registries; no single source of truth, and `bicraft` names everywhere. |
| Port without attribution until a main release | Not allowed: MIT and Apache-2.0 require the notice in every copy, and each push to this public repository is a copy. |
| Keep Tauri + Svelte | The owner chose egui: one language, no webview differences, no Node, smaller builds, and code reuse with BIcraft's egui app. Cost: accessibility, IME and rich-text work have to be redone in egui (see Consequences). |

## Consequences

- DESKTOP-PLAN changes:
  - M27 (PBIX writing) and M30 (online integration) are no longer optional. Their steps become phases 2 to 4 of the playbook.
  - These explicit non-goals move into scope: DirectQuery and live connections, query folding, an XMLA endpoint, service features through the own server or the Power BI service (scheduled refresh, deployment pipelines), and a web app.
  - R/Python execution, custom connectors (`.mez`, `.pqx`), telemetry and Microsoft branding stay non-goals.
- The legal-review item of ADR-0003 (UNVERIFIED rows) stays open for the owner, and now also covers the encoders.
- The work spans many waves. Each wave is one subsystem, ported with tests, notices, docs and a DEVLOG entry, following the playbook.
- BIcraft moves fast, so each wave pins a BIcraft commit, and later waves re-sync by diffing from the last pinned commit.
- `xtask/src/layers.rs`, `docs/ARCHITECTURE.md` and AGENTS.md §2 change as the new crates arrive:
  - connector crates, a cloud crate and `dashcraft-server`;
  - the egui app taking over the UI-toolkit allowance.
- The accessibility work of ADR-0015 and ADR-0030 is re-verified on the egui app before Tauri is retired. Screen-reader quality under egui/AccessKit is a known risk, tracked in `docs/GAPS.md`.
- The Node toolchain, `tauri-specta` bindings and the Svelte app are removed only after the egui parity checklist passes.
- Network-capable code widens the attack surface. Each connector, cloud and server crate gets:
  - a security review;
  - fuzz targets for every wire-format parser;
  - tests against fake servers.
- Each connector's validation status (fake server, test server, real service) is published per connector in `FORMATS.md`. Users should not mistake breadth for verified support.
