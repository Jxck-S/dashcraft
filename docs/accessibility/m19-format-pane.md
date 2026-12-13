# Accessibility results: M19 Format pane (slice 1)

The accessibility checklist A1–A6 of [DESKTOP-PLAN.md W5](../DESKTOP-PLAN.md#w5-accessibility)
([ADR-0015](../adr/0015-accessibility-target.md), WCAG 2.2 AA) for the editable Format pane that
the first M19 slice adds to the app: the Visualizations pane's **Format visual** tab with its
**Visual** and **General** tabs, the search box, one collapsible section per formatting object,
the typed editors (switch, number, text, list, font list, color editor with theme swatches and a
hex field) and the per-property **Reset** buttons
(`app/src/components/panes/FormatPane.svelte`).

## Status

**Not run yet.** The slice was built on Linux without a desktop session or WebView2, so the
scripted checks (`scripts/app-checks/`, as in [m10-modeling.md](m10-modeling.md#method)) have not
been run against it. Acceptance criterion 6 of the slice stays open until they are; the table
below records what the markup was built to provide, so the run has something to check against.

## Design review (not a test result)

| Item | Result | What the markup provides |
|---|---|---|
| A1 Keyboard | Not run | Every editor is a native control: `<input type="checkbox" role="switch">` (Space), `<input type="number">` and `<input type="text">` (apply on Enter or blur: `change`), `<select>` (arrow keys, type-ahead), swatch and Reset `<button>`s, `<input type="color">`. Sections are `<details>`/`<summary>` (Enter or Space). No custom key handling, so no trap. Each change is one undo step (Ctrl+Z through the existing history). |
| A2 Focus order | Not run | DOM order: search → Visual / General tabs → sections → each property's Reset, then its editor. Focus rings are a 2 px `outline` on `:focus-visible` (`--color-focus`, falling back to the brand color); the ratio must still be measured. |
| A3 Names and roles | Not run | Each editor is named by its `<label for>`; color editors are a `role="group"` named by the property label, each swatch is named "*Label*: *Theme color n* (#hex)" with `aria-pressed`, the custom color and hex fields have their own names; Reset buttons are named "Reset *Section* *Property*"; a font outside the bundled fonts has a warning tied with `aria-describedby`; load errors are `role="alert"`. |
| A4 Contrast | Not run | Text and borders reuse the pane's tokens (`--color-text-muted`, `--color-border-strong`, `--color-border-accessible` for field bottoms) that passed in M6 and M10. The "Not drawn yet" badge and notes use `--color-text-muted`. |
| A5 Reduced motion | Not run | The pane adds no animation or transition. |
| A6 Screen readers | Not run | Not covered by `screen-reader.mjs` yet. |

## To run

```sh
(cd app && npx tauri build --debug --no-bundle)
npm install --prefix target/tmp/a11y --no-save accessibility-checker-engine
# then a format-pane script modelled on scripts/app-checks/modeling-a11y.mjs (not written yet)
```
