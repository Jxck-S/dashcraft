// Accessibility checks A1 to A5 (docs/DESKTOP-PLAN.md, W5; ADR-0015) of the M11 editors on Windows
// and WebView2: Manage roles (roles, rule builder, DAX filter, members, object security),
// Perspectives, Translations, the calculation group section of the Properties pane and the
// Properties pane's Synonyms fields. Keyboard-only use, focus in and out of the dialogs, focus order
// and rings, names and roles in the DOM and in UI Automation, the IBM Equal Access checker (WCAG 2.2
// A and AA), contrast and reduced motion (emulated). Results: docs/accessibility/m11-advanced-modeling.md.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   npm install --prefix target/tmp/a11y --no-save accessibility-checker-engine
//   node scripts/app-checks/advanced-modeling-a11y.mjs [path/to/dashcraft-app.exe]
import { installChecker, requireChecker } from './a11y.mjs'
import { CTRL, js, launch, openProperties, reporter, selectTotalSales, sleep, title } from './cdp.mjs'

requireChecker()
const { check, finish } = reporter()
const dialogSel = (name) => `[role="dialog"][aria-label="${name}"]`
const dialog = (name) => `document.querySelector(${js(dialogSel(name))})`
const tabEl = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
// Text-bearing elements only (a label that only wraps a control has no colour of its own to check).
const texty = (scope) => `[...document.querySelectorAll(${js(scope)})].filter((e) => e.getClientRects().length && !e.disabled && !e.closest('[disabled]') && [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()))`

let session
try {
  session = await launch(9362)
  const { evaluate, waitFor, send, uia } = session
  /** A key as a keyboard sends it: keyDown with its text (Enter and letters act), then keyUp. */
  const press = async (key, code, keyCode, text = '', modifiers = 0) => {
    await send('Input.dispatchKeyEvent', { type: 'keyDown', key, code, windowsVirtualKeyCode: keyCode, text, unmodifiedText: text, modifiers })
    await send('Input.dispatchKeyEvent', { type: 'keyUp', key, code, windowsVirtualKeyCode: keyCode, modifiers })
    await sleep(80)
  }
  const enter = () => press('Enter', 'Enter', 13, '\r')
  const space = () => press(' ', 'Space', 32, ' ')
  const tab = (shift = false) => press('Tab', 'Tab', 9, '', shift ? 8 : 0)
  const escape = () => press('Escape', 'Escape', 27)
  const down = () => press('ArrowDown', 'ArrowDown', 40)
  const undo = () => press('z', 'KeyZ', 90, '', CTRL)
  const typeText = (text) => send('Input.insertText', { text })
  const focus = (selector) => evaluate(`(document.querySelector(${js(selector)})?.focus(), document.activeElement === document.querySelector(${js(selector)}))`)
  const focusExpr = (expr) => evaluate(`(() => { const e = ${expr}; e?.focus(); return !!e && document.activeElement === e })()`)
  const selectAll = (selector) => evaluate(`(() => { const e = document.querySelector(${js(selector)}); e?.focus(); e?.select(); return document.activeElement === e })()`)
  const focused = () => evaluate('__a11y.focused()')
  const dirty = () => evaluate(`${title}.includes('*')`)
  const checker = async (surface, scope) => {
    const issues = await evaluate(`__a11y.check(${js(scope)})`)
    // A 2.5.8 failure whose only near targets lie outside the dialog is measured against the page under the modal backdrop.
    const underModal = (i) => i.rule === 'target_spacing_sufficient' && scope.startsWith('[role="dialog"]') && i.peers?.length > 0 && i.peers.every((p) => !p.inScope)
    for (const i of issues.filter((x) => x.level === 'VIOLATION/FAIL' && underModal(x))) console.log(`  under the modal backdrop, not a fault: ${i.rule} on ${i.where} next to ${i.peers.map((p) => p.name).join(', ')}`)
    const violations = issues.filter((i) => i.level === 'VIOLATION/FAIL' && !underModal(i))
    check(`A3 checker (WCAG 2.2 A and AA), ${surface}: no violation`, violations.length === 0, violations.map((i) => `${i.rule} on ${i.where}: ${i.msg}`).join('; '))
    const review = new Set(issues.filter((i) => i.level === 'VIOLATION/POTENTIAL').map((i) => i.rule))
    if (review.size) console.log(`  to review by hand: ${[...review].join(', ')}`)
  }
  const tree = (names) => {
    const lines = uia(names).trimEnd().split(/\r?\n/)
    for (const line of lines) console.log(`  uia ${line.replace(/\t/g, ' | ')}`)
    return lines
  }
  const named = async (surface, scope) => {
    const names = await evaluate(`[...document.querySelectorAll(${js(`${scope} button, ${scope} input, ${scope} select, ${scope} textarea`)})].filter((e) => e.getClientRects().length).map((e) => e.tagName.toLowerCase() + (e.type ? '[' + e.type + ']' : '') + ':' + (__a11y.name(e) || '?'))`)
    const missing = names.filter((n) => n.endsWith(':?'))
    check(`A3 ${surface}: every control has an accessible name`, names.length > 0 && missing.length === 0, missing.length ? missing.join(', ') : `${names.length} controls`)
  }
  const contrast = async (surface, scope) => {
    const text = await evaluate(`${texty(scope)}.map((e) => [__a11y.ratio(getComputedStyle(e).color, __a11y.bg(e)), (e.className || e.tagName) + ' ' + e.textContent.trim().slice(0, 24)])`)
    const low = text.filter(([r]) => r < 4.5)
    check(`A4 ${surface}: text at least 4.5:1`, text.length > 0 && low.length === 0, low.length ? low.map(([r, w]) => `${w}: ${r}:1`).join('; ') : `lowest ${Math.min(...text.map(([r]) => r))}:1 of ${text.length}`)
  }
  const borders = async (surface, scope) => {
    const parts = await evaluate(`[...document.querySelectorAll(${js(scope)})].filter((e) => e.getClientRects().length && !e.disabled).map((e) => __a11y.ratio(getComputedStyle(e).borderBottomColor, __a11y.bg(e.parentElement)))`)
    check(`A4 ${surface}: field borders at least 3:1`, parts.length > 0 && parts.every((r) => r >= 3), `lowest ${Math.min(...parts)}:1 of ${parts.length}`)
  }
  const still = async (surface, scope) => {
    const moving = await evaluate(`[...document.querySelectorAll(${js(scope)})].flatMap((r) => [r, ...r.querySelectorAll('*')]).filter((e) => { const s = getComputedStyle(e); return s.animationName !== 'none' || s.transitionDuration.split(',').some((d) => parseFloat(d) > 0) }).map((e) => e.className || e.tagName)`)
    check(`A5 ${surface}: no animation or transition`, moving.length === 0, moving.join(', '))
  }
  /** Tabs through a dialog: every stop stays inside, is named and has a visible ring. */
  const tabCycle = async (surface, scope, presses = 40) => {
    const stops = []
    for (let i = 0; i < presses; i++) {
      await tab(i >= presses - 10)
      const inside = await evaluate(`document.querySelector(${js(scope)})?.contains(document.activeElement) ?? false`)
      stops.push({ inside, ...(await focused()) })
    }
    check(`A2 ${surface}: Tab and Shift+Tab stay in the dialog`, stops.every((s) => s.inside), `${stops.filter((s) => !s.inside).length} of ${presses} presses left it`)
    const seen = new Map(stops.filter((s) => s.name).map((s) => [s.name, s]))
    const weak = [...seen.values()].filter((s) => !s.ok || s.ratio < 3)
    check(`A2 ${surface}: focus rings at least 2 px and 3:1 on ${seen.size} stops`, seen.size > 0 && weak.length === 0, weak.map((s) => `${s.name}: ${s.outline}, ${s.ratio}:1`).join('; '))
  }
  /** Opens a Modeling command with Enter on its ribbon button (or its group's menu when compact). */
  const openFromRibbon = async (group, label, opened) => {
    await evaluate(`${tabEl('Modeling')}?.click(), true`)
    await waitFor(`!!document.querySelector('.ribbon [data-group=${js(group)}]')`, 5000)
    if (await waitFor(`!!${ribbonButton(label)} && !${ribbonButton(label)}.disabled`, 15000)) {
      await focusExpr(ribbonButton(label))
      await enter()
    } else {
      await evaluate(`document.querySelector('.ribbon [data-group=${js(group)}][data-compact="true"] button')?.focus(), true`)
      await enter()
      await waitFor(`!!${menuItem(label)}`, 5000)
      await focusExpr(menuItem(label))
      await enter()
    }
    return waitFor(opened, 10000)
  }
  /** Focus moves into a dialog when it opens. */
  const takesFocus = async (name) => check(`A2 ${name} takes focus`, await waitFor(`${dialog(name)}?.contains(document.activeElement)`, 3000), (await focused())?.name)
  const opener = () => evaluate(`document.activeElement?.closest('.ribbon, .menu') ? true : false`)
  /** The checks every dialog gets: focus in, Tab cycle, names, checker, UIA, contrast, motion, Esc and focus back. */
  const auditDialog = async (name, ribbon) => {
    const scope = dialogSel(name)
    await tabCycle(name, scope)
    await named(name, scope)
    await checker(name, scope)
    const lines = tree([name, 'Close'])
    check(`A3 UI Automation exposes ${name} as a window`, lines.some((l) => l.includes(`${name}\tControlType.Window`)))
    await contrast(name, `${scope} h2, ${scope} h3, ${scope} label, ${scope} span, ${scope} p, ${scope} button, ${scope} th, ${scope} legend, ${scope} code`)
    await borders(name, `${scope} input[type="text"], ${scope} input[type="search"], ${scope} input:not([type]), ${scope} textarea, ${scope} select`)
    await still(name, scope)
    await evaluate(`document.activeElement?.blur?.(), ${dialog(name)}?.focus(), true`)
    await escape()
    check(`A1 Esc closes ${name}`, await waitFor(`!${dialog(name)}`, 5000))
    await sleep(200)
    check(`A2 focus goes back to ${ribbon}`, await opener(), (await focused())?.name)
  }

  await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] })
  await waitFor(`${title}.includes('AcmeOutfitters')`, 60000)
  await installChecker(session)
  // The first UI Automation walk of a fresh window can miss it; warm it up.
  uia(['DashCraft'])
  await sleep(1500)
  check('reduced motion is emulated', await evaluate(`matchMedia('(prefers-reduced-motion: reduce)').matches`))

  // ---- Manage roles ----
  const ROLES = dialog('Manage roles')
  const roleNames = `[...(${ROLES}?.querySelectorAll('input[name="role"]') ?? [])].map((r) => r.value)`
  check('A1 Enter on Modeling → Manage roles opens the dialog', await openFromRibbon('security', 'Manage roles', `!!${ROLES}`))
  await waitFor(`${roleNames}.length === 3`, 5000)
  await takesFocus('Manage roles')
  await focus(`${dialogSel('Manage roles')} input[name="role"]`)
  await down()
  check('A1 arrow keys select the next role', await waitFor(`document.querySelector('#role-name')?.value === 'Store Manager'`, 5000), await evaluate(`document.querySelector('#role-name')?.value`))
  await focusExpr(`[...${ROLES}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'New')`)
  await enter()
  check('A1 Enter on New creates a role and focus goes to its name', await waitFor(`${roleNames}.includes('Untitled') && document.activeElement?.id === 'role-name'`, 10000), (await focused())?.name)
  await selectAll('#role-name')
  await typeText('Region North')
  await enter()
  check('A1 typing a name and Enter renames it', await waitFor(`${roleNames}.includes('Region North')`, 10000), JSON.stringify(await evaluate(roleNames)))
  // The rule builder from the keyboard: a table chosen with the arrow keys, the column list by type-ahead.
  await focus(`${dialogSel('Manage roles')} input[name="role-table"]`)
  const firstTable = await evaluate(`document.activeElement.value`)
  await down()
  const nextTable = await evaluate(`document.activeElement.checked ? document.activeElement.value : null`)
  check('A1 arrow keys select the next table', !!nextTable && nextTable !== firstTable, `${firstTable} → ${nextTable}`)
  await checker('Manage roles, rule builder', dialogSel('Manage roles'))
  await named('Manage roles, rule builder', dialogSel('Manage roles'))
  // Object security of Customers: the table radio, then the column's list by type-ahead.
  await focusExpr(`${ROLES}.querySelector('input[name="role-table"][value="Customers"]')`)
  await space()
  const olsSelect = `(() => { const l = [...${ROLES}.querySelectorAll('.access label')].find((x) => x.textContent.trim() === 'Email'); return l ? document.getElementById(l.htmlFor) : null })()`
  check('A1 the object security lists show for Customers', await waitFor(`!!${olsSelect}`, 5000))
  await focusExpr(olsSelect)
  await press('n', 'KeyN', 78, 'n')
  check('A1 type-ahead sets Email to None (object security)', await waitFor(`${olsSelect}.value === 'none' && ${ROLES}.querySelector('.status')?.textContent.includes('no longer sees')`, 10000), await evaluate(`${ROLES}.querySelector('.status')?.textContent`))
  check('A2 focus stays on the list after the edit', await waitFor(`document.activeElement === ${olsSelect}`, 3000), (await focused())?.name)
  check('A3 the edit is announced in a status region', await evaluate(`${ROLES}.querySelector('.status')?.getAttribute('role') === 'status'`))
  // Delete with the keyboard: focus goes to the confirmation, then back to New.
  await focusExpr(`[...${ROLES}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Delete')`)
  await enter()
  const confirmRole = `[...${ROLES}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Delete role')`
  check('A1 Enter on Delete asks for confirmation', await waitFor(`!!${confirmRole}`, 5000))
  await focusExpr(confirmRole)
  await enter()
  check('A1 Enter on Delete role removes it', await waitFor(`!${roleNames}.includes('Region North')`, 10000))
  check('A2 focus goes to New after the delete', await waitFor(`document.activeElement?.textContent?.trim() === 'New'`, 3000), (await focused())?.name)
  await auditDialog('Manage roles', 'the ribbon')
  await undo()
  check('A1 Ctrl+Z after closing brings the role back', await waitFor(`document.querySelector('.qat button[aria-label="Undo"]')?.title?.includes('object security') ?? false`, 10000), await evaluate(`document.querySelector('.qat button[aria-label="Undo"]')?.title`))

  // ---- Perspectives ----
  const PERSP = dialog('Perspectives')
  check('A1 Enter on Modeling → Perspectives opens the dialog', await openFromRibbon('security', 'Perspectives', `!!${PERSP}`))
  await takesFocus('Perspectives')
  await focusExpr(`[...${PERSP}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'New')`)
  await enter()
  check('A1 Enter on New creates a perspective and focus goes to its name', await waitFor(`document.activeElement?.id === 'perspective-name'`, 10000), (await focused())?.name)
  const tableBox = `${PERSP}.querySelector('.tree .table-row input[type="checkbox"]')`
  await focusExpr(tableBox)
  await space()
  check('A1 Space on a table check box includes the table', await waitFor(`${tableBox}.checked && ${PERSP}.querySelector('.status')?.textContent.length > 0`, 10000), await evaluate(`${PERSP}.querySelector('.status')?.textContent`))
  check('A2 focus stays on the check box', await waitFor(`document.activeElement === ${tableBox}`, 3000), (await focused())?.name)
  const expand = `${PERSP}.querySelector('.tree .table-row button[aria-expanded]')`
  if (await evaluate(`!!${expand}`)) {
    await focusExpr(expand)
    await enter()
    check('A1 Enter expands a table to its members', await waitFor(`${expand}.getAttribute('aria-expanded') === 'true' && !!${PERSP}.querySelector('[role="group"][aria-label^="Objects of "] input[type="checkbox"]')`, 5000))
  }
  await auditDialog('Perspectives', 'the ribbon')

  // ---- Translations ----
  const TRANS = dialog('Translations')
  const GERMAN = `${TRANS}?.querySelector(${js(`input[aria-label="Caption of measure 'Orders'[Total Sales] in de-DE"]`)})`
  check('A1 Enter on Modeling → Translations opens the dialog', await openFromRibbon('security', 'Translations', `!!${TRANS}`))
  await takesFocus('Translations')
  check('the de-DE grid shows', await waitFor(`!!${GERMAN}`, 10000))
  await focusExpr(GERMAN)
  await typeText(' (Entwurf)')
  await escape()
  check('A1 Esc in a cell reverts the draft and keeps the dialog open', await waitFor(`${GERMAN}.value === 'Gesamtumsatz' && !!${TRANS}`, 3000), await evaluate(`${GERMAN}?.value`))
  await evaluate(`(() => { const e = ${GERMAN}; e.focus(); e.select(); return true })()`)
  await typeText('Umsatz gesamt')
  await enter()
  check('A1 Enter in a cell commits the caption', await waitFor(`${title}.includes('*') && ${TRANS}.querySelector('.status')?.textContent.includes('de-DE')`, 10000), await evaluate(`${TRANS}.querySelector('.status')?.textContent`))
  check('A2 focus stays in the cell', await waitFor(`document.activeElement === ${GERMAN}`, 3000), (await focused())?.name)
  await selectAll('#culture-new')
  await typeText('xx-invalid-')
  check('A3 an invalid language tag is described on the field', await waitFor(`document.querySelector('#culture-new').getAttribute('aria-invalid') === 'true' && !!document.getElementById(document.querySelector('#culture-new').getAttribute('aria-describedby') ?? '')`, 3000))
  await selectAll('#culture-new')
  await typeText('pt-PT')
  await enter()
  check('A1 Enter in New culture adds it', await waitFor(`[...${TRANS}.querySelectorAll('input[name="culture"]')].some((r) => r.value === 'pt-PT')`, 10000))
  check('A3 the grid is a named table with column headers', await evaluate(`(() => { const t = ${TRANS}.querySelector('table'); return !!t?.getAttribute('aria-label') && t.querySelectorAll('th[scope="col"]').length >= 4 && t.querySelectorAll('th[scope="row"]').length > 0 })()`))
  await auditDialog('Translations', 'the ribbon')

  // ---- Calculation group (Properties pane) ----
  check('A1 Enter on Modeling → Calculation group creates one', await openFromRibbon('calculations', 'Calculation group', `document.querySelector('.formula-bar textarea')?.value === 'Calculation item = SELECTEDMEASURE()'`))
  check('the Properties pane opens', await openProperties(session))
  check('it shows the calculation group fields', await waitFor(`!!document.querySelector('#prop-precedence') && !!document.querySelector('.properties .new-item')`, 10000))
  const levels = '.properties fieldset.levels'
  await selectAll('#prop-precedence')
  await typeText('25')
  await enter()
  check('A1 Enter in Precedence sets it', await waitFor(`document.querySelector('.qat button[aria-label="Undo"]')?.title?.includes('Edit calculation group') ?? false`, 10000), await evaluate(`document.querySelector('.qat button[aria-label="Undo"]')?.title`))
  await focus('.properties .new-item')
  await enter()
  check('A1 Enter on New calculation item adds one', await waitFor(`document.querySelectorAll(${js(`${levels} .item-row`)}).length === 2`, 10000))
  await focus(`${levels} button[aria-label="Move Calculation item 2 up"]`)
  await enter()
  check('A1 Enter on Move up reorders the items', await waitFor(`document.querySelector(${js(`${levels} .item-row .item-name span`)})?.textContent === 'Calculation item 2'`, 10000))
  check('A2 focus goes to the item\'s Move down when Move up is disabled by the move', await waitFor(`document.activeElement?.getAttribute('aria-label') === 'Move Calculation item 2 down'`, 3000), (await focused())?.name)
  // Tab order from Precedence through the item list.
  await focus('#prop-precedence')
  const order = []
  for (let i = 0; i < 14; i++) {
    await tab()
    const f = await focused()
    order.push(f)
    if (f?.name?.includes('New calculation item')) break
  }
  const orderNames = order.map((f) => f?.name).join(', ')
  check('A2 Tab goes from Precedence through the selection expressions and the items to New calculation item', order.at(-1)?.name?.includes('New calculation item') && order.some((f) => f?.name?.startsWith('Move ')), orderNames)
  const weak = order.filter((f) => f && (!f.ok || f.ratio < 3))
  check('A2 focus rings at least 2 px and 3:1', order.length > 0 && weak.length === 0, weak.map((f) => `${f.name}: ${f.outline}, ${f.ratio}:1`).join('; '))
  await named('calculation group', `.properties .field:has(#prop-precedence), ${levels}`)
  await checker('calculation group', '.properties')
  const uiaGroup = tree(['Precedence', 'New calculation item', 'Move Calculation item down'])
  check('A3 UI Automation exposes Precedence as an edit and the item actions as buttons', !uiaGroup.some((l) => l.startsWith('MISSING')) && uiaGroup.some((l) => l.includes('Precedence\tControlType.Edit')) && uiaGroup.some((l) => l.includes('New calculation item\tControlType.Button')))
  await contrast('calculation group', `.properties .field:has(#prop-precedence) label, ${levels} legend, ${levels} span, ${levels} button`)
  await borders('calculation group', '#prop-precedence')
  await still('calculation group', '.properties')
  await evaluate(`document.activeElement?.blur(), true`)
  await undo()
  check('A1 Ctrl+Z undoes the move', await waitFor(`document.querySelector(${js(`${levels} .item-row .item-name span`)})?.textContent === 'Calculation item'`, 10000), await evaluate(`document.querySelector(${js(`${levels} .item-row .item-name span`)})?.textContent`))

  // ---- Synonyms (Properties pane) ----
  // The calculation group switched to the Model view; the Data pane's table rows are in the Report view.
  await evaluate(`document.querySelector('.rail button[aria-label="Report view"]')?.click(), true`)
  check('Total Sales is selected', await selectTotalSales(session))
  check('the Properties pane shows it', await openProperties(session))
  check('the Synonyms fields show', await waitFor(`!!document.querySelector('#prop-synonyms-en-us') && !!document.querySelector('#prop-synonyms-de-de')`, 10000))
  await focus('#prop-synonyms-en-us')
  await typeText('revenue, turnover')
  await escape()
  check('A1 Esc reverts a draft', await waitFor(`document.querySelector('#prop-synonyms-en-us').value === ''`, 3000))
  await focus('#prop-synonyms-en-us')
  await typeText('revenue, turnover')
  await enter()
  check('A1 Enter sets the synonyms', await waitFor(`document.querySelector('#prop-synonyms-en-us').value === 'revenue, turnover' && (document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '').includes('Edit synonyms')`, 10000))
  check('A2 focus stays on the field', await waitFor(`document.activeElement?.id === 'prop-synonyms-en-us'`, 3000), (await focused())?.name)
  await focus('#prop-synonyms-en-us')
  const synOrder = []
  for (let i = 0; i < 2; i++) {
    synOrder.push(await focused())
    await tab()
  }
  synOrder.push(await focused())
  check('A2 Tab moves between the cultures\' Synonyms fields', synOrder.some((f) => f?.name === 'Synonyms (de-DE)'), synOrder.map((f) => f?.name).join(', '))
  const synWeak = synOrder.filter((f) => f?.name?.startsWith('Synonyms') && (!f.ok || f.ratio < 3))
  check('A2 the Synonyms fields have focus rings at least 2 px and 3:1', synWeak.length === 0, synWeak.map((f) => `${f.name}: ${f.outline}, ${f.ratio}:1`).join('; '))
  check('A3 the fields are labelled per culture', await evaluate(`__a11y.name(document.querySelector('#prop-synonyms-en-us')) === 'Synonyms (en-US)' && __a11y.name(document.querySelector('#prop-synonyms-de-de')) === 'Synonyms (de-DE)'`))
  await checker('Synonyms', '.field:has(#prop-synonyms-en-us), .field:has(#prop-synonyms-de-de)')
  const uiaSyn = tree(['Synonyms (en-US)', 'Synonyms (de-DE)'])
  check('A3 UI Automation exposes them as edits', uiaSyn.filter((l) => l.includes('ControlType.Edit')).length === 2, uiaSyn.join(' / '))
  await contrast('Synonyms', '.field:has(#prop-synonyms-en-us) label, .field:has(#prop-synonyms-de-de) label, #prop-synonyms-en-us')
  await borders('Synonyms', '#prop-synonyms-en-us, #prop-synonyms-de-de')
  await still('Synonyms', '.field:has(#prop-synonyms-en-us), .field:has(#prop-synonyms-de-de)')
  await evaluate(`document.activeElement?.blur(), true`)
  await undo()
  check('A1 Ctrl+Z removes them', await waitFor(`document.querySelector('#prop-synonyms-en-us')?.value === ''`, 10000))
  check('the document is still marked changed by the earlier edits', await dirty())
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
