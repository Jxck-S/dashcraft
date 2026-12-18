// M10.3 New column check of the desktop app (Windows, WebView2): the Data pane's "New column"
// opens the formula bar on `Column = ` with the focus, an empty expression, a taken name and a
// formula without a data type (`BLANK()`) are refused, Enter creates the column before any data is
// loaded with its type from the formula (selected, one undo step, computed by a refresh, saved to
// TMDL), the ribbon offers the next free name and Esc drops it, and a calculation group refuses it.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/new-column.mjs [path/to/dashcraft-app.exe]
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const bar = `document.querySelector('.formula-bar textarea')`
const barError = `(document.querySelector('.formula-bar .error')?.textContent ?? '')`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const tableRow = (name) => `[...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === ${js(name)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const selectedLeaf = `(document.querySelector('.leaf.selected .name')?.textContent ?? '')`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`

let session
try {
  session = await launch(9342)
  const { evaluate, waitFor, key, type, copy } = session
  const tmdl = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'tables', 'Orders.tmdl')

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  await waitFor(`!!${tableRow('Orders')}`)
  await evaluate(`(() => { const t = ${tableRow('Orders')}.querySelector('.twisty'); if (!t.classList.contains('open')) t.click(); return true })()`)
  const contextMenu = async (table) => {
    await evaluate(`(() => { const r = ${tableRow(table)}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
    return waitFor(`!!${menuItem('New column')}`, 5000)
  }

  check('the Orders context menu has New column', await contextMenu('Orders'))
  await evaluate(`${menuItem('New column')}.click(), true`)
  const opened = await waitFor(`${bar}?.value`)
  check('the formula bar opens on "Column = "', opened === 'Column = ', js(opened))
  check('the formula bar has the focus, caret at the end', await waitFor(`document.activeElement === ${bar} && ${bar}.selectionStart === ${bar}.value.length`, 5000))
  check('commit and cancel are enabled before typing', await evaluate(`[...document.querySelectorAll('.formula-bar .icon-btn')].slice(0, 2).every((b) => !b.disabled)`))

  await key('Enter', 'Enter', 13)
  const empty = await waitFor(`${barError} || null`, 5000)
  check('an empty expression is refused in the bar', empty?.includes('expression'), empty)
  check('nothing was created', !(await evaluate(title)).includes('*'))

  await evaluate(`(() => { const t = ${bar}; t.focus(); t.select(); return true })()`)
  await type('Quantity = 1')
  await key('Enter', 'Enter', 13)
  const taken = await waitFor(`${barError}.includes('Quantity') && ${barError}`, 10000)
  check('a taken name is refused', taken, taken ?? (await evaluate(barError)))
  check('still nothing created', !(await evaluate(title)).includes('*'))

  await evaluate(`(() => { const t = ${bar}; t.focus(); t.select(); return true })()`)
  await type('Column = BLANK()')
  await key('Enter', 'Enter', 13)
  const untyped = await waitFor(`${barError}.includes('cannot be inferred') && ${barError}`, 10000)
  check('a formula without a data type is refused with a hint', untyped && !untyped.includes('dataType'), untyped ?? (await evaluate(barError)))
  check('still nothing created after BLANK()', !(await evaluate(title)).includes('*'))

  // A PBIP without a data cache opens empty (as in Desktop): the type comes from the formula.
  await evaluate(`(() => { const t = ${bar}; t.focus(); t.select(); return true })()`)
  await type('Column = Orders[Quantity] * 2')
  await key('Enter', 'Enter', 13)
  check('Enter creates the column without data and marks the title', await waitFor(`${title}.includes('*')`, 30000), await evaluate(barError))
  const created = await waitFor(`${bar}?.value === 'Column = Orders[Quantity] * 2' && ${selectedLeaf} === 'Column'`, 15000)
  check('the new column is selected with its formula', created, `${await evaluate(`${bar}?.value`)} / ${await evaluate(selectedLeaf)}`)
  check('QAT Undo names the creation', (await evaluate(qatUndo)).includes("Create column 'Column'"), await evaluate(qatUndo))

  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await evaluate(`[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === 'Home')?.click(), true`)
  await waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Home → Refresh loads the data with the new column', refreshed, (await evaluate(message)) || 'no message')
  check('QAT Undo still names the creation', (await evaluate(qatUndo)).includes("Create column 'Column'"), await evaluate(qatUndo))

  // Ribbon: the next free name, Esc drops it.
  await evaluate(`[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === 'Modeling')?.click(), true`)
  await waitFor(`!!${ribbonButton('New column')}`, 5000)
  check('Modeling → New column is enabled', await evaluate(`${ribbonButton('New column')}?.disabled === false`))
  await evaluate(`${ribbonButton('New column')}.click(), true`)
  const second = await waitFor(`${bar}?.value === 'Column 2 = ' && ${bar}.value`, 5000)
  check('the next new column is "Column 2"', second, js(await evaluate(`${bar}?.value`)))
  await waitFor(`document.activeElement === ${bar}`, 5000)
  await key('Escape', 'Escape', 27)
  check('Esc drops the new column', await waitFor(`${bar}?.value !== 'Column 2 = '`, 5000))

  check('the calculation group context menu opens', await contextMenu('Time Calc'))
  const group = await evaluate(`(() => { const b = ${menuItem('New column')}; return { disabled: b.disabled, title: b.title } })()`)
  check('a calculation group refuses New column', group?.disabled && group.title.includes('calculation group'), group?.title)
  await key('Escape', 'Escape', 27)

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const saved = readFileSync(tmdl, 'utf8')
  check('Orders.tmdl has the calculated column', /\n\tcolumn Column = Orders\[Quantity\] \* 2\r?\n/.test(saved))
  const lines = saved.split(/\r?\n/)
  const start = lines.findIndex((l) => l.startsWith('\tcolumn Column = '))
  const body = []
  for (let i = start + 1; start >= 0 && i < lines.length && lines[i].startsWith('\t\t'); i++) body.push(lines[i])
  check('its data type was inferred from the formula', body.includes('\t\tdataType: int64'), body.join(' | '))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
