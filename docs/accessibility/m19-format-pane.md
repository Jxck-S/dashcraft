# Accessibility results: M19 Format pane (slice 1)

The accessibility checklist A1–A6 of [DESKTOP-PLAN.md W5](../DESKTOP-PLAN.md#w5-accessibility)
([ADR-0015](../adr/0015-accessibility-target.md), WCAG 2.2 AA) for the editable Format pane that
the first M19 slice adds to the app (issue #151): the Visualizations pane's **Format visual** tab
with its **Visual** and **General** tabs, the search box, one collapsible section per formatting
object, the typed editors (switch, number, text, list, font list, color editor with theme swatches
and a hex field) and the per-property **Reset** buttons
(`app/src/components/panes/FormatPane.svelte`).

## Run

| | |
|---|---|
| Date | 2026-12-13 |
| Build | debug build of the `feat/m19-format-pane` branch (`npx tauri build --debug --no-bundle`) |
| Platform | Windows 11 Pro (build 26300), x64 |
| Webview | WebView2 158.0.4370.61 |
| Shell themes | one (light); every contrast number below is for it |
| Document | a copy of the synthetic Acme Outfitters example, under `target/tmp/app-checks/` |

## Method

[`scripts/app-checks/format-pane-a11y.mjs`](../../scripts/app-checks/format-pane-a11y.mjs) drives
the real app over the WebView2 DevTools protocol, as the M6 and M10 checks do
([m10-modeling.md](m10-modeling.md#method)): keys as a keyboard sends them (Tab, Enter, Space,
letters for type-ahead, Ctrl+Z), the IBM Equal Access checker (`accessibility-checker-engine`,
Apache-2.0, `WCAG_2_2` policy, under `target/tmp/a11y`), computed styles for focus rings and
contrast, and `uia.ps1` for the UI Automation tree that Narrator reads.

```sh
(cd app && npx tauri build --debug --no-bundle)
npm install --prefix target/tmp/a11y --no-save accessibility-checker-engine
node scripts/app-checks/format-pane-a11y.mjs     # 38 passed, 0 failed
```

The script focuses the *Sales by category* clustered column chart on the canvas, selects it with
Enter, opens **Format visual** with Enter, and works on the General tab's Title section: the
Show switch, the Horizontal alignment list, the Font size field and its Reset, a Text color theme
swatch and the hex field. It runs the checker with every section of the General and the Visual
tab open (124 and 159 controls).

## Results

| Item | Result | Evidence |
|---|---|---|
| A1 Keyboard | ✅ Pass | Enter on a focused visual selects it; Enter on Format visual, General and a section heading (`<summary>`, Enter again collapses it). Space toggles a switch; a closed list changes by type-ahead; a number is typed and applied with Enter; Enter on Reset clears the property; Enter on a theme swatch sets the color (`aria-pressed` follows). Each edit is one undo step and Ctrl+Z undoes it (Reset and the edit before it: two). An invalid hex color is refused with a status message and nothing is applied. Typing in the search box filters and opens the matching sections; no match says *No matching settings.* |
| A2 Focus order | ✅ Pass | Tab moves search → Visual → General → the first section heading, then through each open section in pane order (heading, then each property's Reset and editor). Focus stays on a switch or list while its edit applies and the catalog reloads. When Reset disables itself (the property is cleared), focus moves to the property's editor. Every focus ring is a solid 2 px line at 5.39:1, including the search box (its frame, `:focus-within`). |
| A3 Names and roles | ✅ Pass | Every control has a name (124 on General, 159 on Visual). Switches are `<input type="checkbox" role="switch">` with the label after them; lists, number and text fields are named by their `<label for>`; a color editor is a `role="group"` named *Section Property* (for example *Title Text color*), each swatch *Title Text color: theme color name (#hex)* with `aria-pressed`; Reset buttons are *Reset Section Property*; Visual and General are tabs in a tablist. The checker finds no violation on either tab with every section open. UI Automation shows the search box as Edit, Format visual and General as TabItem, the list as ComboBox with its value, the number field as Spinner with its value, Reset as Button and the color editor as Group. |
| A4 Contrast | ✅ Pass | Lowest text ratio 5.39:1 over 61 elements (section headings, labels, Reset, lists, fields, tabs); field borders at least 6.19:1 (16 fields, `--color-border-accessible` bottom border). Switches are native check boxes, so the platform draws them. Reset buttons and theme swatches are at least 24 × 24 px (WCAG 2.5.8). |
| A5 Reduced motion | ✅ Pass | No animation or transition anywhere in the Format pane. |
| A6 Screen readers | Not run here | `screen-reader.mjs` now has an M19 journey (S45–S51a: Tab to a chart, Enter, Format visual, General, the Title section, the Show switch, Space, Ctrl+Z, and the UI Automation names). Its steps are informational (`required: false`) until the `screen-reader` CI workflow has recorded what NVDA, VoiceOver and Orca say. It was not run on this machine: it needs NVDA installed through `@guidepup/setup` and takes over the desktop's keyboard and speech. The UI Automation tree (A3) is the evidence for now. |

The checks found six faults, all fixed before this record:

- **Focus lost while applying.** Every editor was disabled while its edit applied, which dropped
  keyboard focus to the page. Editors now stay enabled, and an edit made while another is in
  flight (a blur commits a font size, then Space toggles a switch) is queued and applied in order
  instead of being dropped (a first fix ignored it, which left the switch showing a value that was
  never stored; the check now covers this case).
- **Focus lost after Reset.** Reset disables itself once the property is cleared; focus now
  moves to the property's editor.
- **Search box.** It was wrapped in a `<label>` with no text (`label_content_exists`), and the
  input had no focus ring. It is a plain wrapper now (the input keeps its `aria-label`) with a
  2 px `:focus-within` ring.
- **Label before the check box** (`input_label_after`, and `input_label_exists` in closed
  sections). The switch now comes before its label, in the property's header row.
- **Duplicate group names** (`fieldset_label_valid`): Background *Color* and Border *Color*. Color
  groups are named *Section Property*.
- **Target size** (`target_spacing_sufficient`): Reset (text only) and the 18 px theme swatches
  are now at least 24 × 24 px.

### Left for review by hand

- `style_focus_visible`: covered by the focus-ring measurements in A2.
- `input_label_visible`: every editor has a visible label; the hex field and the custom color
  picker are named by their color group (*Title Text color: hex color*), whose label shows.
- `aria_keyboard_handler_exists`, `widget_tabbable_single`: existing canvas and tab markup
  outside the editors (the Visual and General tabs are buttons in Tab order, as the Build/Format
  tabs above them).
- `input_checkboxes_grouped`: the switches belong to their section (`<details>`), each named by
  its own label.

## Not covered

- High-contrast and dark shell themes (one theme is checked, as in M6 and M10).
- Per-series colors (`dataPoint.fill` per measure) use the same color editor, named
  *Property of Series*; the script does not edit one.