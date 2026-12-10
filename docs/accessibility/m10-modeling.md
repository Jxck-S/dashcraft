# Accessibility results: M10 modeling editors (slice 1)

The accessibility checklist A1–A6 of [DESKTOP-PLAN.md W5](../DESKTOP-PLAN.md#w5-accessibility)
([ADR-0015](../adr/0015-accessibility-target.md), WCAG 2.2 AA), run on the two editing surfaces
that the first M10 slice adds to the app (issue #115; M10.3 and M10.6):

- the Properties pane's column fields **Sort by column**, **Summarize by** and **Data category**
  (lists) and **Key column** (a check box);
- **Manage relationships** (Modeling or Home → Relationships), with its list of relationships and
  its **New relationship**, **Edit** and **Delete** buttons;
- the **Create relationship**, **Edit relationship** and **Delete relationship** dialog that
  those buttons open, with its errors and warnings from `model.relationship.validate`.

## Run

| | |
|---|---|
| Date | 2026-12-09 |
| Build | debug build of the `feat/m10-column-relationship-editors` branch (`npx tauri build --debug --no-bundle`) |
| Platform | Windows 11 Pro (build 26300), x64 |
| Webview | WebView2 158.0.4370.61 |
| Shell themes | one (light); every contrast number below is for it |
| Document | a copy of the synthetic Acme Outfitters example, under `target/tmp/app-checks/` |

## Method

[`scripts/app-checks/modeling-a11y.mjs`](../../scripts/app-checks/modeling-a11y.mjs) drives the
real app over the WebView2 DevTools protocol, as the M6 checks do
([m6-editing.md](m6-editing.md#method)). It sends keys as a keyboard does: Tab, Enter, Space, Esc,
the arrow keys, Ctrl+Z, and letters for type-ahead in the closed lists. It uses:

- the IBM Equal Access checker (`accessibility-checker-engine`, Apache-2.0, `WCAG_2_2` policy),
  installed under `target/tmp/a11y` and not a dependency of the repository;
- computed styles for the focus rings and contrast ratios;
- `uia.ps1`, which reads the Windows UI Automation tree. That tree is what Narrator reads, and
  NVDA reads the same names and roles through IAccessible2.

```sh
(cd app && npx tauri build --debug --no-bundle)
npm install --prefix target/tmp/a11y --no-save accessibility-checker-engine
node scripts/app-checks/modeling-a11y.mjs     # 48 passed, 0 failed
```

The script works on Customers[City] in the Properties pane. In Manage relationships it does three
things:

- tries to activate the inactive Orders[Ship Date] relationship, which is refused;
- deletes that relationship and undoes the delete with Ctrl+Z while the dialog is open;
- creates Customers[Join Date] → Date[Date] from the keyboard.

## Results

| Item | Result | Evidence |
|---|---|---|
| A1 Keyboard | ✅ Pass | Everything is done from the keyboard. In the Properties pane, a list changes by typing or with the arrow keys and applies the choice at once, as one undo step; focus stays on the list, and Ctrl+Z undoes it. Space toggles **Key column**. Customers already has a key, so the change is refused: the check box goes back, keeps focus, and the reason shows below it. Enter on the ribbon button opens Manage relationships, and the arrow keys move between relationships (a radio group). Enter on New relationship, Edit or Delete opens the second dialog. Its lists take type-ahead, Space toggles *Make this relationship active*, and Enter submits. Activating Ship Date while Order Date is active shows the ambiguity error and applies nothing. A delete and a create are each one undo step, and Ctrl+Z works with the dialog open. Esc closes the second dialog alone, then Manage relationships. |
| A2 Focus order | ✅ Pass | In the Properties pane, Tab moves Format string → Sort by column → Summarize by → Data category → Key column. Manage relationships and the second dialog take focus when they open, and Tab and Shift+Tab stay inside them (30 of 30 presses). In Edit relationship, Tab skips the fixed table and column lists (a disabled fieldset) and goes to Cardinality → Cross-filter direction → the active check box. After an error, focus stays in the dialog: the OK button is not disabled while the check runs. Closing the second dialog returns focus to the button that opened it. After a delete, that button is disabled, so focus goes to New relationship. Closing Manage relationships returns focus to the ribbon button. Every focus ring is a solid 2 px line at 5.39:1. |
| A3 Names and roles | ✅ Pass | Every new control has a name: Sort by column, Summarize by, Data category, Key column, each relationship's radio (for example *Orders[Ship Date] → Date[Date]*), New relationship, Edit, Delete, From table, From column, To table, To column, Cardinality, Cross-filter direction, Make this relationship active, OK (*Apply anyway* after warnings), Delete and Cancel. Each dialog is named by its title. A refused field value is a `role="alert"` message tied to the field with `aria-describedby`, and the field is marked `aria-invalid`. Validation errors are an alert and warnings a status. The checker finds no violation on the column fields or on any of the dialogs. UI Automation shows the lists as ComboBox with their values, Key column and the active flag as CheckBox, the dialogs as Window, and their buttons as Button with their enabled state. |
| A4 Contrast | ✅ Pass | The lowest ratios are 6.19:1 for the column fields' text and list borders; 5.39:1 for the dialogs' text, buttons and headings (81 elements in Manage relationships, 18 in the second dialog); 6.07:1 for the error text; and 6.19:1 for the second dialog's list borders. The lists use the `--color-border-accessible` bottom border (#616161), as the M6 fields do. |
| A5 Reduced motion | ✅ Pass | No animation or transition on the column fields or in either dialog. |
| A6 Screen readers | Not run | Optional for this slice (issue #115). The NVDA, VoiceOver and Orca journeys in `screen-reader.mjs` do not cover these surfaces yet. The UI Automation tree (A3) is the evidence for now. |

The checks found two faults, both fixed before this record:

- **Focus lost while applying.** A list or check box in the Properties pane was disabled while its
  edit was applied, and the relationship dialog's OK button while the change was checked. Both
  dropped keyboard focus to the page. They now stay enabled, mark themselves `aria-busy`, and
  ignore repeats.
- **Target size.** The link on each relationship's From column was smaller than 24 px next to
  the new radio button (WCAG 2.5.8). It is now at least 24 px high.

### Left for review by hand

The checker reports some rules as *potential* issues. These need a person to judge them:

- `style_focus_visible`: covered by the focus-ring measurements in A2.
- `input_label_visible`: every list and check box has a visible `<label>`. The radio buttons in
  the list are named by their row's relationship, which the row shows.
- `target_spacing_sufficient`: the radio buttons and check boxes are smaller than 24 px but
  spaced more than 24 px apart. The link buttons are at least 24 px high.
- `form_submit_button_exists`: the dialog's OK button is a `type="submit"` button tied to the
  form with `form=`; it sits in the dialog's footer.
- `input_checkboxes_grouped`: there is one check box in the form.
- `element_tabbable_unobscured`: the second dialog sits above Manage relationships and hides no
  focused control.
- `aria_descendant_valid`: existing markup (the dialog's close button icon).

## Known limits

- **No column change in Edit relationship.** As in Desktop, the tables and columns of an existing
  relationship are shown but cannot be changed (`model.relationship.update` has no columns). The
  dialog says to delete the relationship and create a new one.
- **Autodetect** stays disabled (no `model.relationship.detect` yet).
- **Sort by column** lists every other column of the table. A column that does not determine one
  value per row is refused when chosen, with the reason shown below the list; Desktop refuses it
  the same way.
