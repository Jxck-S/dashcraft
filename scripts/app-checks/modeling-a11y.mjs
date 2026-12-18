// Accessibility checks A1 to A5 (docs/DESKTOP-PLAN.md, W5; ADR-0015) of the M10 modeling editors
// on Windows and WebView2: the Properties pane's column fields (Sort by column, Summarize by, Data
// category, Key column) and the Manage relationships dialog with its Create, Edit and Delete
// relationship dialog. Keyboard-only use, focus order, focus return and focus rings, names and
// roles in the DOM and in UI Automation, the IBM Equal Access checker (WCAG 2.2 A and AA), contrast
// and reduced motion. Results: docs/accessibility/m10-modeling.md.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   npm install --prefix target/tmp/a11y --no-save accessibility-checker-engine
//   node scripts/app-checks/modeling-a11y.mjs [path/to/dashcraft-app.exe]
import { installChecker, requireChecker } from './a11y.mjs'
import { CTRL, js, launch, openProperties, reporter, sleep, title } from './cdp.mjs'

requireChecker()
const columnFields = '.field:has(> #prop-format-preset), .field:has(> #prop-data-type), .field:has(#prop-hidden), .field:has(> #prop-sort-by), .field:has(> #prop-summarize-by), .field:has(> #prop-data-category), .field:has(#prop-is-key)'
const manage = `[role="dialog"][aria-label="Manage relationships"]`
const editor = `[role="dialog"][aria-label$=" relationship"]`

const { check, finish } = reporter()
let session
try {
  session = await launch(9336)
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
  /** Type-ahead in a closed list: each letter as a key press. */
  const typeKeys = async (text) => {
    for (const c of text) await press(c, `Key${c.toUpperCase()}`, c.toUpperCase().charCodeAt(0), c)
  }
  const focus = (selector) => evaluate(`(document.querySelector(${js(selector)})?.focus(), document.activeElement === document.querySelector(${js(selector)}))`)
  const focused = () => evaluate('__a11y.focused()')
  const dirty = () => evaluate(`${title}.includes('*')`)
  const checker = async (surface, scope) => {
    const issues = await evaluate(`__a11y.check(${js(scope)})`)
    const violations = issues.filter((i) => i.level === 'VIOLATION/FAIL')
    check(`A3 checker (WCAG 2.2 A and AA), ${surface}: no violation`, violations.length === 0, violations.map((i) => `${i.rule} on ${i.where}: ${i.msg}`).join('; '))
    const review = new Set(issues.filter((i) => i.level === 'VIOLATION/POTENTIAL').map((i) => i.rule))
    if (review.size) console.log(`  to review by hand: ${[...review].join(', ')}`)
  }
  const tree = (names) => {
    const lines = uia(names).trimEnd().split(/\r?\n/)
    for (const line of lines) console.log(`  uia ${line.replace(/\t/g, ' | ')}`)
    return lines
  }
  const contrast = async (surface, scope) => {
    const text = await evaluate(`[...document.querySelectorAll(${js(scope)})].filter((e) => e.getClientRects().length && !e.disabled).map((e) => __a11y.ratio(getComputedStyle(e).color, __a11y.bg(e)))`)
    check(`A4 ${surface}: text at least 4.5:1`, text.length > 0 && text.every((r) => r >= 4.5), `lowest ${Math.min(...text)}:1 of ${text.length}`)
  }
  const borders = async (surface, scope) => {
    const parts = await evaluate(`[...document.querySelectorAll(${js(scope)})].filter((e) => e.getClientRects().length).map((e) => __a11y.ratio(getComputedStyle(e).borderBottomColor, __a11y.bg(e.parentElement)))`)
    check(`A4 ${surface}: input borders at least 3:1`, parts.length > 0 && parts.every((r) => r >= 3), `lowest ${Math.min(...parts)}:1 of ${parts.length}`)
  }
  const still = async (surface, scope) => {
    const moving = await evaluate(`[...document.querySelectorAll(${js(scope)})].flatMap((r) => [r, ...r.querySelectorAll('*')]).filter((e) => { const s = getComputedStyle(e); return s.animationName !== 'none' || s.transitionDuration.split(',').some((d) => parseFloat(d) > 0) }).map((e) => e.className || e.tagName)`)
    check(`A5 ${surface}: no animation or transition`, moving.length === 0, moving.join(', '))
  }

  await waitFor(`${title}.includes('AcmeOutfitters')`, 60000)
  await installChecker(session)

  // ---- Properties pane: the column fields of Customers[City] ----
  await waitFor(`[...document.querySelectorAll('.table-row .label .name')].some((n) => n.textContent === 'Customers')`)
  await evaluate(`(() => { const row = [...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === 'Customers'); if (row.parentElement.getAttribute('aria-expanded') !== 'true') row.querySelector('.twisty').click(); return true })()`)
  await waitFor(`[...document.querySelectorAll('.leaf .name')].some((n) => n.textContent === 'City')`)
  await evaluate(`[...document.querySelectorAll('.leaf')].find((b) => b.querySelector('.name')?.textContent === 'City').click(), true`)
  await openProperties(session)
  check('the column fields show for a column', await waitFor(`!!document.querySelector('#prop-sort-by') && !!document.querySelector('#prop-is-key')`, 5000))

  // A2: Tab order and focus rings.
  await focus('#prop-format-string')
  const order = []
  for (let i = 0; i < 6; i++) {
    await tab()
    order.push(await focused())
  }
  const names = order.map((f) => f?.name).join(', ')
  check('A2 Tab reaches Data type, Hidden and the other column fields', names === 'Data type, Hidden, Sort by column, Summarize by, Data category, Key column', names)
  const keyRing = { name: 'Key column', ...(await evaluate(`__a11y.ring(document.querySelector('#prop-is-key'))`)) }
  const rings = [...order.slice(0, 5), keyRing]
  for (const r of rings) console.log(`  focus ring ${r?.name}: ${r?.outline}, ${r?.ratio}:1`)
  check('A2 focus rings at least 2 px and 3:1', rings.every((r) => r?.ok && r.ratio >= 3))

  // A1: a list commits from the keyboard alone (type-ahead in the closed list), one undo step.
  await focus('#prop-summarize-by')
  await typeKeys('c')
  check('A1 Summarize by changes with the keyboard and the edit is applied', (await waitFor(`${title}.includes('*')`, 5000)) && (await evaluate(`document.querySelector('#prop-summarize-by').value`)) === 'count')
  check('A1 focus stays on the list after the edit', await waitFor(`document.activeElement?.id === 'prop-summarize-by'`, 3000))
  await press('z', 'KeyZ', 90, '', CTRL)
  check('A1 Ctrl+Z undoes it', await waitFor(`!${title}.includes('*') && document.querySelector('#prop-summarize-by').value !== 'count'`, 5000))

  await focus('#prop-hidden')
  await space()
  check('A1 Hidden toggles and remains focused', await waitFor(`${title}.includes('*') && document.querySelector('#prop-hidden').checked && document.activeElement?.id === 'prop-hidden'`, 5000))
  await press('z', 'KeyZ', 90, '', CTRL)
  check('A1 Ctrl+Z restores visibility', await waitFor(`!${title}.includes('*') && !document.querySelector('#prop-hidden').checked`, 5000))

  // A data column's type converts its loaded values (M10.3), so the list is enabled; the explanation stays for read-only types.
  check('A3 the data column type is an enabled, named list', await evaluate(`(() => { const e = document.querySelector('#prop-data-type'); return e.tagName === 'SELECT' && !e.disabled && __a11y.name(e) === 'Data type' })()`))

  // A1: Space toggles Key column; Customers has a key already, so the refusal shows in place.
  await focus('#prop-is-key')
  await space()
  const refused = await waitFor(`document.querySelector('.field:has(#prop-is-key) [role="alert"]')?.textContent`, 5000)
  check('A1 Space on Key column is refused with a message in place', !!refused && !(await dirty()), refused ?? '')
  check('A1 the check box goes back and keeps focus', await evaluate(`!document.querySelector('#prop-is-key').checked && document.activeElement?.id === 'prop-is-key'`))
  check('A3 the refusal is tied to the check box', await evaluate(`(() => { const e = document.querySelector('#prop-is-key'); const ids = (e.getAttribute('aria-describedby') ?? '').split(' '); return ids.some((id) => id && document.getElementById(id)?.getAttribute('role') === 'alert') })()`))

  // A3: names, the checker and UI Automation.
  const fieldNames = await evaluate(`[...document.querySelectorAll('#prop-format-preset, #prop-data-type, #prop-hidden, #prop-sort-by, #prop-summarize-by, #prop-data-category, #prop-is-key')].map((e) => e.tagName.toLowerCase() + ':' + (__a11y.name(e) || '?'))`)
  check('A3 every column field has an accessible name', fieldNames.length === 7 && fieldNames.every((n) => !n.endsWith(':?')), fieldNames.join(', '))
  await checker('column fields', columnFields)
  uia(['Sort by column'])
  await sleep(1500)
  const uiaFields = tree(['Sort by column', 'Summarize by', 'Data category', 'Key column'])
  check(
    'A3 UI Automation exposes the lists as combo boxes and Key column as a check box',
    !uiaFields.some((l) => l.startsWith('MISSING')) && uiaFields.filter((l) => l.includes('ControlType.ComboBox')).length >= 3 && uiaFields.some((l) => l.includes('Key column\tControlType.CheckBox')),
  )

  // A4 and A5.
  await contrast('column fields', `.field:has(> #prop-sort-by) label, .field:has(> #prop-summarize-by) label, .field:has(> #prop-data-category) label, .field:has(#prop-is-key) label, #prop-sort-by, #prop-summarize-by, #prop-data-category`)
  await borders('column fields', '#prop-sort-by, #prop-summarize-by, #prop-data-category')
  await still('column fields', columnFields)

  // ---- Manage relationships, opened from the ribbon with Enter ----
  await evaluate(`[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === 'Modeling')?.click(), true`)
  const ribbonButton = `button[title^="Manage relationships"]`
  await waitFor(`!!document.querySelector(${js(ribbonButton)})`, 5000)
  await focus(ribbonButton)
  await enter()
  check('A1 Enter on the ribbon button opens Manage relationships', await waitFor(`!!document.querySelector(${js(manage)})`, 5000))
  check('A2 the dialog takes focus', await evaluate(`document.querySelector(${js(manage)}).contains(document.activeElement)`))
  const count = () => evaluate(`document.querySelectorAll(${js(`${manage} tbody tr`)}).length`)
  const before = await count()

  // A1: arrows move between relationships (a radio group).
  await focus(`${manage} input[type="radio"]`)
  const first = await evaluate(`document.activeElement.getAttribute('aria-label')`)
  await down()
  const second = await evaluate(`document.activeElement.type === 'radio' && document.activeElement.checked ? document.activeElement.getAttribute('aria-label') : null`)
  check('A1 arrow keys select the next relationship', !!second && second !== first, `${first} → ${second}`)

  // A2: Tab stays in the dialog.
  const stays = []
  for (let i = 0; i < 30; i++) {
    await tab(i >= 20)
    stays.push(await evaluate(`document.querySelector(${js(manage)}).contains(document.activeElement)`))
  }
  check('A2 Tab and Shift+Tab stay in Manage relationships', stays.every(Boolean), `${stays.filter((s) => !s).length} of 30 presses left it`)
  await checker('Manage relationships', manage)

  // Edit: activating the inactive Ship Date relationship is refused with the reason.
  const shipDate = `${manage} input[aria-label^="Orders[Ship Date]"]`
  await focus(shipDate)
  await space()
  const editButton = `[...document.querySelectorAll(${js(`${manage} footer button`)})].find((b) => b.textContent.trim() === 'Edit')`
  await evaluate(`(${editButton}.focus(), true)`)
  await enter()
  check('A1 Enter on Edit opens Edit relationship', await waitFor(`document.querySelector(${js(editor)})?.getAttribute('aria-label') === 'Edit relationship'`, 5000))
  check('A2 the editor takes focus', await evaluate(`document.querySelector(${js(editor)}).contains(document.activeElement)`))
  await checker('Edit relationship', editor)
  const editStops = []
  for (let i = 0; i < 6; i++) {
    await tab()
    const f = await focused()
    editStops.push(f?.name)
    if (f?.name === 'Make this relationship active') break
  }
  check('A2 Tab reaches Cardinality, Cross-filter direction and the active check box (fixed columns skipped)', editStops.includes('Cardinality') && editStops.includes('Cross-filter direction') && editStops.at(-1) === 'Make this relationship active', editStops.join(', '))
  await space()
  await enter()
  const error = await waitFor(`document.querySelector(${js(`${editor} [role="alert"]`)})?.textContent`, 5000)
  check('A1 OK with Enter checks the change; the ambiguity error shows and nothing is applied', !!error && !(await dirty()), error?.replace(/\s+/g, ' ').slice(0, 160) ?? '')
  check('A2 focus stays in the editor after the error', await evaluate(`document.querySelector(${js(editor)})?.contains(document.activeElement)`))
  const errorText = await evaluate(`[...document.querySelectorAll(${js(`${editor} [role="alert"] li, ${editor} [role="alert"] p`)})].map((e) => __a11y.ratio(getComputedStyle(e).color, __a11y.bg(e)))`)
  check('A4 the error text at least 4.5:1', errorText.length > 0 && errorText.every((r) => r >= 4.5), `lowest ${Math.min(...errorText)}:1`)
  await escape()
  await sleep(300)
  check('A1 Esc closes the editor only', !(await evaluate(`!!document.querySelector(${js(editor)})`)) && (await evaluate(`!!document.querySelector(${js(manage)})`)))
  check('A2 focus goes back to Edit', await evaluate(`document.activeElement === ${editButton}`))

  // Delete with the keyboard, then Ctrl+Z in the open dialog.
  const deleteButton = `[...document.querySelectorAll(${js(`${manage} footer button`)})].find((b) => b.textContent.trim() === 'Delete')`
  await evaluate(`(${deleteButton}.focus(), true)`)
  await enter()
  await waitFor(`document.querySelector(${js(editor)})?.getAttribute('aria-label') === 'Delete relationship'`, 5000)
  const confirm = `document.querySelector(${js(`${editor} footer button[type="submit"]`)})`
  await evaluate(`(${confirm}.focus(), true)`)
  await enter()
  check('A1 Delete relationship applies with Enter', (await waitFor(`!document.querySelector(${js(editor)})`, 5000)) && (await waitFor(`document.querySelectorAll(${js(`${manage} tbody tr`)}).length === ${before - 1}`, 5000)) && (await dirty()))
  await sleep(300)
  check('A2 focus goes to New relationship (Delete is disabled now)', await evaluate(`document.activeElement?.textContent?.trim() === 'New relationship'`), (await focused())?.name)
  await press('z', 'KeyZ', 90, '', CTRL)
  check('A1 Ctrl+Z in the dialog brings the relationship back', await waitFor(`document.querySelectorAll(${js(`${manage} tbody tr`)}).length === ${before}`, 5000))

  // Create with the keyboard only: type-ahead in the lists, Space on the check box, Enter.
  await focus(`${manage} footer button`)
  await enter()
  check('A1 Enter on New relationship opens Create relationship', await waitFor(`document.querySelector(${js(editor)})?.getAttribute('aria-label') === 'Create relationship'`, 5000))
  await focus('#rel-from-table')
  await typeKeys('cu')
  await tab()
  await typeKeys('j')
  await tab()
  await typeKeys('d')
  await tab()
  await typeKeys('d')
  const picked = await evaluate(`['#rel-from-table', '#rel-from-column', '#rel-to-table', '#rel-to-column'].map((s) => document.querySelector(s).value).join(' / ')`)
  check('A1 tables and columns are picked by typing', picked === 'Customers / Join Date / Date / Date', picked)
  await focus(`${editor} input[type="checkbox"]`)
  await space()
  await checker('Create relationship', editor)
  const editorNames = await evaluate(`[...document.querySelectorAll(${js(`${editor} select, ${editor} input, ${editor} button`)})].map((e) => e.tagName.toLowerCase() + ':' + (__a11y.name(e) || '?'))`)
  check('A3 every control of the editor has an accessible name', editorNames.every((n) => !n.endsWith(':?')), editorNames.join(', '))
  const uiaEditor = tree(['Create relationship', 'From table', 'To column', 'Cardinality', 'Make this relationship active'])
  check(
    'A3 UI Automation exposes the editor as a window with combo boxes and a check box',
    !uiaEditor.some((l) => l.startsWith('MISSING')) && uiaEditor.some((l) => l.includes('Create relationship\tControlType.Window')) && uiaEditor.some((l) => l.includes('From table\tControlType.ComboBox')) && uiaEditor.some((l) => l.includes('ControlType.CheckBox')),
  )
  await contrast('editor', `${editor} label, ${editor} legend, ${editor} select, ${editor} footer button, ${editor} h2`)
  await borders('editor', `${editor} select`)
  const editorRings = []
  for (const s of ['#rel-from-table', '#rel-cardinality', `${editor} input[type="checkbox"]`]) {
    await focus(s)
    editorRings.push({ name: s, ...(await evaluate(`__a11y.ring(document.querySelector(${js(s)}))`)) })
  }
  for (const r of editorRings) console.log(`  focus ring ${r.name}: ${r.outline}, ${r.ratio}:1`)
  check('A2 editor focus rings at least 2 px and 3:1', editorRings.every((r) => r.ok && r.ratio >= 3))
  await still('editor', editor)
  await evaluate(`(${confirm}.focus(), true)`)
  await enter()
  const created = await waitFor(`document.querySelectorAll(${js(`${manage} tbody tr`)}).length === ${before + 1}`, 5000)
  const warned = !created && (await evaluate(`!!document.querySelector(${js(`${editor} [role="status"]`)})`))
  if (warned) await enter()
  check('A1 Create relationship applies with Enter', created || (await waitFor(`document.querySelectorAll(${js(`${manage} tbody tr`)}).length === ${before + 1}`, 5000)))
  check('A3 the new relationship is listed by name', await evaluate(`!!document.querySelector(${js(`${manage} input[aria-label="Customers[Join Date] → Date[Date]"]`)})`))

  // A3 (dialog), A4 and A5 on Manage relationships; then Esc closes it and focus goes back.
  const uiaManage = tree(['Manage relationships', 'New relationship', 'Edit', 'Delete'])
  check('A3 UI Automation exposes Manage relationships as a window with its buttons', uiaManage.some((l) => l.includes('Manage relationships\tControlType.Window')) && uiaManage.some((l) => l.includes('New relationship\tControlType.Button')))
  await contrast('Manage relationships', `${manage} th, ${manage} td code, ${manage} td, ${manage} footer button, ${manage} h2`)
  await still('Manage relationships', manage)
  await escape()
  await sleep(300)
  check('A1 Esc closes Manage relationships', !(await evaluate(`!!document.querySelector(${js(manage)})`)))
  check('A2 focus goes back to the ribbon button', await evaluate(`document.activeElement === document.querySelector(${js(ribbonButton)})`))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
