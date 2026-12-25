# ADR-0032: Owner's risk acceptance for PBIX data paths and the name

- Status: Accepted
- Date: 2026-12-24
- Deciders: DashCraft owner
- Supersedes: the legal-review gate of [ADR-0003](0003-vertipaq-xpress9-cleanroom.md) decision 5
  (met by the "written risk acceptance by the maintainers" it allows) and its extension to the
  encoders in [ADR-0031](0031-bicraft-port-and-platform-expansion.md) decision 6; the M27.8
  distribution gate and the legal half of M31.10 in [DESKTOP-PLAN.md](../DESKTOP-PLAN.md); the
  pre-release trademark search of [ADR-0009](0009-naming-dashcraft.md)
- Related: [ADR-0011](0011-desktop-ground-truth.md), [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md),
  `crates/pbi-vertipaq/REFERENCES.md`

## Context

ADR-0003 lists four legal questions it could not settle (its UNVERIFIED rows):

- copying text from Microsoft Learn;
- patents on the XPress9 and VertiPaq encodings;
- whether the Open Specifications Promise for [MS-XLDM] covers the same container in Power BI files;
- the reverse-engineering clauses of Microsoft's product terms.

Its decision 5 lets development go on but requires, before a release ships PBIX data decoding, "a
legal answer on the UNVERIFIED items below, or written risk acceptance by the maintainers".
ADR-0031 brought the encoders into scope: the XPress9 encoder, the VertiPaq, ABF and
`metadata.sqlitedb` writers and `pbi-pbix`. It kept that caveat and extended it to them. DESKTOP-PLAN
went further for encoders (M27.8: "affirmative written legal clearance … a risk memo is not
enough").

The name DashCraft is also used by other products. ADR-0009 made the name reversible and left a
trademark search before the first public release.

The project has no legal counsel. The owner was asked to decide and answered (2026-12-24): "i dont
care about legal, if it becomes an issue its an issue".

## Decision

1. **The owner accepts the residual risk of the ADR-0003 UNVERIFIED rows**, in writing (this ADR),
   for every release. This covers PBIX data decoding (XPress9, ABF, VertiPaq, `metadata.sqlitedb`)
   and PBIX data encoding (the XPress9 encoder, the VertiPaq, ABF and `metadata.sqlitedb` writers,
   `DataModel` building and editing, and the `pbi-pbix` writer). This is the "written risk
   acceptance by the maintainers" of ADR-0003 decision 5. It replaces DESKTOP-PLAN M27.8's demand for
   affirmative clearance. PBIX reading and writing stay in the default build and in 1.0 acceptance.
2. **No clearance is claimed.** The rows stay UNVERIFIED in ADR-0003. Docs say "risk accepted
   (ADR-0032)", never "cleared" or "approved".
3. **The pre-release trademark search for the name is waived** on the same terms. The name stays
   reversible as ADR-0009 describes.
4. **If an issue arises, it is handled then.** An issue here means a takedown request, a patent or
   trademark claim, or a change in Microsoft's terms. The affected paths are isolated so a release
   can drop them without touching the rest:
   - decoding and encoding live in `pbi-vertipaq` and `pbi-pbix`;
   - their only entry points are `pbi-core`'s readers and writers and the `convert.pbix` command;
   - the name's footprint is listed in ADR-0009.
5. **How we develop does not change.** The clean-room rules of ADR-0003 and golden rule 1 still apply:
   - no disassembly, decompilation or debugging of Microsoft binaries;
   - no copyleft or unlicensed sources;
   - attribution for permissive sources;
   - format facts only from Microsoft Learn, no copied prose.

   Ground truth from Power BI Desktop stays black-box (ADR-0011).

## Alternatives considered

| Option | Why not chosen |
|---|---|
| Wait for a legal review | No counsel is available; it would block every release indefinitely, and PBIX writing was already shipped to `dev` under ADR-0031. |
| Ship releases without PBIX data paths (metadata only) | Loses the PBIX explorer use case (ADR-0003 rejected this for the same reason) and PBIX writing. |
| Keep PBIX writing behind a default-off build feature (DESKTOP-PLAN M27.8) | Same risk once enabled, more build variants to test, and most users would never find the feature. |

## Consequences

- Releases may ship PBIX data decoding and encoding. ROADMAP and GAPS no longer list the legal
  review or the trademark search as open items. M31.10 needs no further work.
- The ADR index annotates ADR-0003 (gate met by this ADR) and ADR-0009 (search waived). The earlier
  ADRs are not rewritten.
- The risk is real but bounded: a claim against a path means removing or disabling that path in a
  release, or renaming the project. Decision 4 keeps both cheap.
- Attribution, provenance headers and `REFERENCES.md` stay required. They are what the owner relies
  on if a claim arrives.
