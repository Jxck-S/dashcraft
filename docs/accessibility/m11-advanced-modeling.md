# Accessibility results: M11 advanced modeling editors

The accessibility checklist A1–A6 of [DESKTOP-PLAN.md W5](../DESKTOP-PLAN.md#w5-accessibility)
([ADR-0015](../adr/0015-accessibility-target.md), WCAG 2.2 AA), run on the editors that M11 adds
to the app (acceptance criterion 5 of M11):

- **Manage roles** (Modeling → Manage roles): roles, the rule builder and DAX filter, members, and
  object security (table and column `None`/`Read`);
- **Perspectives** (Modeling → Perspectives): perspectives and their table and member check boxes;
- **Translations** (Modeling → Translations): cultures and the translation grid;
- the **calculation group** section of the Properties pane: precedence, selection expressions and
  the calculation items (move, delete, new, and each item's fields);
- the Properties pane's **Synonyms** fields, one per culture.

## Run

| | |
|---|---|
| Date | 2026-12-19 |
| Build | debug build of the `feat/m11-acceptance` branch (`npx tauri build --debug --no-bundle`) |
| Platform | Windows 11 Pro (build 26300), x64 |
| Webview | WebView2 159.0.4402.72 |
| Shell themes | one (light); every contrast number below is for it |
| Document | a copy of the synthetic Acme Outfitters example, under `target/tmp/app-checks/` |

## Method

[`scripts/app-checks/advanced-modeling-a11y.mjs`](../../scripts/app-checks/advanced-modeling-a11y.mjs)
drives the real app over the WebView2 DevTools protocol, as the M10 checks do
([m10-modeling.md](m10-modeling.md#method)): keys sent as a keyboard does (Tab, Shift+Tab, Enter,
Space, Esc, the arrow keys, Ctrl+Z, type-ahead), the IBM Equal Access checker
(`accessibility-checker-engine`, `WCAG_2_2` policy, under `target/tmp/a11y`), computed styles for
focus rings and contrast, and `uia.ps1` for the Windows UI Automation tree. Reduced motion is
emulated for the whole run.

```sh
(cd app && npx tauri build --debug --no-bundle)
npm install --prefix target/tmp/a11y --no-save accessibility-checker-engine
node scripts/app-checks/advanced-modeling-a11y.mjs     # 94 passed, 0 failed
```

The script creates, renames and deletes a role, sets Customers[Email] to `None` by type-ahead and
undoes it after closing the dialog; creates a perspective and includes Orders with Space; edits,
reverts (Esc) and commits (Enter) a de-DE caption and adds the pt-PT culture; creates a calculation
group from the ribbon, sets its precedence, adds an item, moves it up and undoes the move; and sets,
reverts and undoes the en-US synonyms of Total Sales.

## Results

| Item | Result | Evidence |
|---|---|---|
| A1 Keyboard | ✅ Pass | Every editor opens with Enter on its ribbon button. The role, table and culture lists are radio groups moved with the arrow keys. New, Delete and the confirmation buttons take Enter; a new role or perspective puts focus in its name, and Enter renames it. Object security lists take type-ahead and apply at once. Space toggles a perspective's table check box, Enter expands a table to its members. In the translation grid Esc reverts a draft without closing the dialog and Enter commits it; an invalid language tag is refused. In the Properties pane Enter sets Precedence, adds an item and moves it. Every edit is one undo step: Ctrl+Z brings back the role's object security after the dialog is closed, undoes the item move and removes the synonyms. Esc closes each dialog. |
| A2 Focus order | ✅ Pass | Each dialog takes focus when it opens, and Tab and Shift+Tab stay inside (40 of 40 presses in each). Focus stays on the control just edited (the object security list, the perspective check box, the translation cell, the Synonyms field). After a role is deleted, focus goes to New. After a calculation item is moved to the top, its now disabled Move up hands focus to its Move down. Tab in the calculation group goes Precedence → the selection expressions → each item (name, move, delete, its fields when open) → New calculation item, and between the cultures' Synonyms fields. Closing a dialog returns focus to its ribbon button. Every focus ring is a solid 2 px line of at least 3:1 (29 stops in Manage roles, 30 in Perspectives and in Translations). |
| A3 Names and roles | ✅ Pass | Every control has a name: 47 in Manage roles with the rule builder open, 64 in Perspectives, 374 in Translations (each cell is named, for example *Caption of measure 'Orders'[Total Sales] in de-DE*), 14 in the calculation group section, and the Synonyms fields per culture (*Synonyms (en-US)*). Edits are announced in a `role="status"` region; an invalid culture is `aria-invalid` and described by its message. The translation grid is a named table with column and row headers. The checker finds no violation in any editor. UI Automation shows each dialog as a Window, Precedence and the Synonyms fields as Edit, and the item actions as Button. |
| A4 Contrast | ✅ Pass | Lowest text ratios: 5.2:1 in the three dialogs (53, 62 and 294 elements), 6.19:1 in the calculation group section and the Synonyms fields. Field borders are at least 6.19:1 (`--color-border-accessible`). |
| A5 Reduced motion | ✅ Pass | No animation or transition in any of the five editors. |
| A6 Screen readers | Not run | The NVDA, VoiceOver and Orca journeys in `screen-reader.mjs` do not cover these editors yet. The UI Automation tree (A3) is the evidence for now. |

The checks found these faults, all fixed before this record:

- **Focus lost while applying.** Manage roles, Perspectives and Translations disabled every control
  while an edit was applied, and the calculation item buttons were disabled while a move ran. The
  control just used lost focus to the page. They now stay enabled (the editor is marked
  `aria-busy`, and a repeat while busy is ignored; a refused list or check box goes back to the
  stored value). A role, table, perspective or culture picked while an edit applies is put back,
  with the focus, so the edit's result never lands on another selection (`keepRadio` in
  `app/src/lib/focus.ts`; `scripts/app-checks/roles.mjs` clicks Region West during an Apply
  members). A move that disables the pressed button moves focus to the item's other move
  button.
- **Invisible focus ring on primary buttons.** *Apply filter* and the dialogs' primary *Close*
  drew a brand-coloured ring on a brand-coloured fill (1:1). The ring is now drawn 2 px outside
  the button (`Modal.svelte` footer and Manage roles), against the dialog background.
- **Target size.** The perspective tree's expand buttons were 20 px; they are now 24 px, and the
  check box and radio rows are at least 24 px high (WCAG 2.5.8).
- **ARIA.** `aria-controls` on the perspective tree's and the calculation items' expand buttons
  pointed at elements that exist only when expanded; it is now set only then. A calculation item's
  fields were an `li role="group"` in an `ol`; the group is now a `div` inside the list item. The
  Properties pane was a second region named *Properties* inside its pane; it no longer has a name
  of its own.

### Left for review by hand

- `target_spacing_sufficient`: the checker also measures the Rules/DAX editor radio buttons in
  Manage roles against report visuals under the modal backdrop (a card title, a slicer), which
  cannot be reached while the dialog is open. The script reports these as *under the modal
  backdrop* and lists the other target; inside the dialogs, the 13 px radio buttons and check
  boxes sit in rows at least 24 px high.
- `style_focus_visible`: covered by the focus-ring measurements in A2.
- `input_label_visible`: the role members box has a visible `<label>` (*Members*) above it, which
  the checker misses next to its placeholder; a rule's value is named by `aria-label` (*Value of
  rule 1*) and sits in the row of its column and condition lists; the radio buttons are named by
  their row.
- `aria_keyboard_handler_exists`: the radio groups use native radio buttons, which the browser
  moves with the arrow keys (A1).
- `input_checkboxes_grouped`: the perspective member check boxes are grouped per kind in a
  `fieldset` with a legend inside a named group per table.
- `element_tabbable_unobscured`, `element_tabbable_visible`: controls inside scrolled lists
  (object security, the translation grid) scroll into view when focused.
