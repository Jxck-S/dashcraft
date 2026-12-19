// M11.6 perspectives check of the desktop app (Windows, WebView2): Modeling → Perspectives opens
// the Perspectives dialog (a DashCraft addition: Desktop has none); New creates 'Perspective'
// (one undo step), the Name field renames it, a table's checkbox includes all its objects and,
// expanded, member checkboxes (also with the keyboard) pick single ones; a duplicate name is
// refused in place. View as the perspective lists only its objects in the Data pane while the
// data stays whole (not security); Stop viewing shows every table again. Delete removes it and
// Ctrl+Z brings it back; Ctrl+S writes perspectives/Store view.tmdl.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/perspectives.mjs [path/to/dashcraft-app.exe]
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const dialog = (name) => `document.querySelector(${js(`[role="dialog"][aria-label="${name}"]`)})`
const PERSPECTIVES = dialog('Perspectives')
const names = `[...(${PERSPECTIVES}?.querySelectorAll('input[name="perspective"]') ?? [])].map((r) => r.value)`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const status = `(${PERSPECTIVES}?.querySelector('.status')?.textContent ?? '')`
const alert = `(${PERSPECTIVES}?.querySelector('[role="alert"]')?.textContent ?? '')`
const nameField = `document.querySelector('#perspective-name')`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const button = (label) => `[...${PERSPECTIVES}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${js(label)})`
const tableRow = (table) => `[...${PERSPECTIVES}.querySelectorAll('.tree .table-row')].find((r) => r.querySelector('.name')?.textContent === ${js(table)})`
const tableBox = (table) => `${tableRow(table)}?.querySelector('input[type="checkbox"]')`
const memberBox = (table, member) =>
  `[...(${PERSPECTIVES}.querySelector(${js(`[role="group"][aria-label="Objects of ${table}"]`)})?.querySelectorAll('label.check') ?? [])].find((l) => l.textContent.trim() === ${js(member)})?.querySelector('input')`
const dataTables = `[...document.querySelectorAll('[role="tree"] > li .table-row .name')].map((n) => n.textContent)`
const dataTable = (table) => `[...document.querySelectorAll('[role="tree"] > li')].find((li) => li.querySelector('.table-row .name')?.textContent === ${js(table)})`
const fields = (table) => `[...(${dataTable(table)}?.querySelectorAll('ul .name') ?? [])].map((n) => n.textContent)`
const stopViewing = `[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Stop viewing')`

let session
try {
  session = await launch(9356)
  const { evaluate, waitFor, key, type, copy } = session
  const perspectivesDir = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'perspectives')

  const ribbonCommand = async (group, label) => {
    await waitFor(`!!document.querySelector('.ribbon [data-group=${js(group)}]')`, 5000)
    if (await evaluate(`!!${ribbonButton(label)}`)) {
      await waitFor(`!${ribbonButton(label)}.disabled`, 15000)
      return evaluate(`(() => { const b = ${ribbonButton(label)}; if (b.disabled) return false; b.click(); return true })()`)
    }
    await evaluate(`document.querySelector('.ribbon [data-group=${js(group)}][data-compact="true"] button')?.click(), true`)
    if (!(await waitFor(`!!${menuItem(label)}`, 5000))) return false
    return evaluate(`(() => { const b = ${menuItem(label)}; if (b.disabled) return false; b.click(); return true })()`)
  }
  const click = (selector) => evaluate(`(() => { const b = ${selector}; if (!b || b.disabled) return false; b.click(); return true })()`)
  const fill = async (selector, text, enter = true) => {
    await evaluate(`(() => { const f = ${selector}; f.focus(); f.select(); return true })()`)
    await type(text)
    if (enter) await key('Enter', 'Enter', 13)
  }
  const openPerspectives = async () => {
    await evaluate(`${tab('Modeling')}?.click(), true`)
    return (await ribbonCommand('security', 'Perspectives')) && (await waitFor(`!!${PERSPECTIVES}`, 5000))
  }
  const closePerspectives = async () => {
    await click(button('Close'))
    return waitFor(`!${PERSPECTIVES}`, 5000)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  check('Modeling → Perspectives opens the dialog', await openPerspectives())
  check('Acme has no perspectives', await waitFor(`${names}.length === 0 && ${PERSPECTIVES}.textContent.includes('no perspectives')`, 5000))

  // New, rename.
  check('New is clicked', await click(button('New')))
  check('New creates Perspective', await waitFor(`${names}.join('|') === 'Perspective' && ${nameField}?.value === 'Perspective'`, 10000), JSON.stringify(await evaluate(names)))
  check('QAT Undo names it', await waitFor(`${qatUndo}.includes("New perspective 'Perspective'")`, 5000), await evaluate(qatUndo))
  check('the title is marked', await waitFor(`${title}.includes('*')`, 5000))
  await fill(nameField, 'Store view')
  check('the Name field renames it', await waitFor(`${names}.join('|') === 'Store view'`, 10000), JSON.stringify(await evaluate(names)))
  check('QAT Undo names the rename', await waitFor(`${qatUndo}.includes("Rename perspective 'Perspective' to 'Store view'")`, 5000), await evaluate(qatUndo))

  // A table with all its objects; single members of another.
  check('Stores is checked', await click(tableBox('Stores')))
  check('Stores is in with all its objects', await waitFor(`${tableBox('Stores')}.checked && ${status}.includes("shows all of 'Stores'")`, 10000), `${await evaluate(status)} ${await evaluate(alert)}`)
  check('QAT Undo names the edit', await waitFor(`${qatUndo}.includes("Edit perspective 'Store view'")`, 5000), await evaluate(qatUndo))
  check('Orders expands', await click(`${tableRow('Orders')}?.querySelector('button[aria-label="Expand Orders"]')`))
  check('Orders lists its members', await waitFor(`!!${memberBox('Orders', 'Total Sales')} && !!${memberBox('Orders', 'Order Date')}`, 5000))
  check('Total Sales is checked', await click(memberBox('Orders', 'Total Sales')))
  check('Orders is in with some objects', await waitFor(`${tableBox('Orders')}.indeterminate && ${memberBox('Orders', 'Total Sales')}.checked`, 10000), `${await evaluate(status)} ${await evaluate(alert)}`)
  // Keyboard: Space toggles a focused member checkbox.
  await evaluate(`${memberBox('Orders', 'Order Date')}.focus(), true`)
  await key(' ', 'Space', 32)
  check('Space checks Order Date', await waitFor(`${memberBox('Orders', 'Order Date')}.checked && ${status}.includes("'Orders'[Order Date]")`, 10000), `${await evaluate(status)} ${await evaluate(alert)}`)
  check('the list counts its objects', await evaluate(`${PERSPECTIVES}.querySelector('.list .item')?.textContent.includes('object')`))

  // A duplicate name is refused in place (one perspective: create a second to clash with).
  await click(button('New'))
  check('a second perspective is created', await waitFor(`${names}.length === 2 && ${nameField}?.value === 'Perspective'`, 10000), JSON.stringify(await evaluate(names)))
  await fill(nameField, 'STORE VIEW', false)
  check('a duplicate name is refused in place', await waitFor(`(document.querySelector('#perspective-name-error')?.textContent ?? '').includes('already exists')`, 5000))
  await fill(nameField, 'Perspective', false)
  await click(button('Delete'))
  await click(button('Delete perspective'))
  check('Delete removes it', await waitFor(`${names}.join('|') === 'Store view'`, 10000), JSON.stringify(await evaluate(names)))
  check('the dialog closes', await closePerspectives())

  // View as the perspective: the Data pane lists only its objects.
  check('Data pane lists Customers first', await waitFor(`${dataTables}.includes('Customers')`, 10000), JSON.stringify(await evaluate(dataTables)))
  await evaluate(`${tab('Modeling')}?.click(), true`)
  check('Modeling → View as opens', (await ribbonCommand('security', 'View as')) && (await waitFor(`!!${dialog('View as roles')}`, 5000)))
  check(
    'View as offers the perspective',
    await evaluate(`(() => { const s = document.querySelector('#view-as-perspective'); if (!s) return false; s.value = 'Store view'; s.dispatchEvent(new Event('change', { bubbles: true })); return s.value === 'Store view' })()`),
  )
  await click(`[...${dialog('View as roles')}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'OK')`)
  check('View as the perspective applies', await waitFor(`!${dialog('View as roles')} && !!${stopViewing}`, 15000))
  check('the bar names the perspective', await evaluate(`document.querySelector('.bar.view-as')?.textContent.includes("perspective 'Store view'")`))
  check('the Data pane lists only its tables', await waitFor(`${dataTables}.join('|') === 'Orders|Stores' || ${dataTables}.join('|') === 'Stores|Orders'`, 10000), JSON.stringify(await evaluate(dataTables)))
  await evaluate(`(() => { const li = ${dataTable('Orders')}; if (li && li.getAttribute('aria-expanded') !== 'true') li.querySelector('.twisty').click(); return true })()`)
  await sleep(300)
  await evaluate(`(() => { for (const li of ${dataTable('Orders')}?.querySelectorAll('ul li[aria-expanded="false"]') ?? []) li.querySelector('.twisty')?.click(); return true })()`)
  check(
    'and only its Orders objects',
    await waitFor(`${fields('Orders')}.includes('Total Sales') && ${fields('Orders')}.includes('Order Date') && !${fields('Orders')}.includes('Order ID')`, 10000),
    JSON.stringify(await evaluate(fields('Orders'))),
  )
  await click(stopViewing)
  check('Stop viewing lists every table again', await waitFor(`!${stopViewing} && ${dataTables}.includes('Customers')`, 15000), JSON.stringify(await evaluate(dataTables)))

  // Delete, then undo.
  check('Perspectives opens again', await openPerspectives())
  await click(button('Delete'))
  check('Delete asks first', await waitFor(`!!${button('Delete perspective')}`, 5000))
  await click(button('Delete perspective'))
  check('Delete removes the perspective', await waitFor(`${names}.length === 0`, 10000), JSON.stringify(await evaluate(names)))
  check('QAT Undo names the delete', await waitFor(`${qatUndo}.includes('Undo Delete perspective')`, 5000), await evaluate(qatUndo))
  await closePerspectives()
  await evaluate(`document.activeElement?.blur(), true`)
  await key('z', 'KeyZ', 90, CTRL)
  await sleep(500)
  check('Ctrl+Z brings it back: Perspectives lists it again', (await openPerspectives()) && (await waitFor(`${names}.includes('Store view')`, 10000)), JSON.stringify(await evaluate(names)))
  await closePerspectives()

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const file = join(perspectivesDir, 'Store view.tmdl')
  const saved = existsSync(file) ? readFileSync(file, 'utf8') : ''
  check('the perspective is saved as a perspective file', /^perspective 'Store view'\r?\n/.test(saved), saved.slice(0, 200))
  check('with Stores in full', /\tperspectiveTable Stores\r?\n\t\tincludeAll\r?\n/.test(saved), saved)
  check('and the picked Orders objects', saved.includes('\tperspectiveTable Orders') && saved.includes("perspectiveMeasure 'Total Sales'") && saved.includes("perspectiveColumn 'Order Date'"), saved)
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
