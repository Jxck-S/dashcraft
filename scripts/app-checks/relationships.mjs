// M10.6 check of the desktop app (Windows, WebView2): Manage relationships after a refresh. A new
// relationship takes the cardinality its columns' data suggests; a one side with duplicate values
// is refused with Desktop's message before OK; "Apply security filter in both directions" is
// enabled only with cross-filter direction Both and is saved; a deleted relationship is found
// again by Autodetect (one undo step: undo and redo follow); the save writes relationships.tmdl.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/relationships.mjs [path/to/dashcraft-app.exe]
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const manage = '[role="dialog"][aria-label="Manage relationships"]'
const editor = '[role="dialog"][aria-label$=" relationship"]'
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const qat = (label) => `document.querySelector('.qat button[aria-label="${label}"]')`
const rows = `document.querySelectorAll(${js(`${manage} tbody tr`)}).length`
const row = (label) => `document.querySelector(${js(`${manage} input[aria-label="${label}"]`)})`
const footerButton = (dialog, text) => `[...document.querySelectorAll(${js(`${dialog} footer button`)})].find((b) => b.textContent.trim() === ${js(text)})`
const alert = `(document.querySelector(${js(`${editor} [role="alert"]`)})?.textContent ?? '')`
const security = `document.querySelector('#rel-security')`
const value = (id) => `(document.querySelector(${js(id)})?.value ?? '')`

let session
try {
  session = await launch(9348)
  const { evaluate, waitFor, key, copy } = session
  const dirty = () => evaluate(`${title}.includes('*')`)
  const choose = async (id, v) => {
    await waitFor(`[...document.querySelector(${js(id)})?.options ?? []].some((o) => o.value === ${js(v)})`, 5000)
    return evaluate(`(() => { const s = document.querySelector(${js(id)}); s.value = ${js(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
  }
  const click = (expr) => evaluate(`(() => { const b = ${expr}; if (!b || b.disabled) return false; b.click(); return true })()`)

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await evaluate(`${tab('Home')}?.click(), true`)
  await waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Home → Refresh loads the data', refreshed, (await evaluate(message)) || 'no message')

  await evaluate(`${tab('Modeling')}?.click(), true`)
  await waitFor(`!!document.querySelector('button[title^="Manage relationships"]')`, 5000)
  await evaluate(`document.querySelector('button[title^="Manage relationships"]').click(), true`)
  check('Modeling → Manage relationships opens the dialog', await waitFor(`!!document.querySelector(${js(manage)})`, 5000))
  const before = await evaluate(rows)
  check('it lists the 8 relationships of the example', before === 8, String(before))

  // Create: the data suggests many to many for two non-unique columns; one to many is refused.
  await click(footerButton(manage, 'New relationship'))
  check('New relationship opens Create relationship', await waitFor(`document.querySelector(${js(editor)})?.getAttribute('aria-label') === 'Create relationship'`, 5000))
  await choose('#rel-from-table', 'Customers')
  await choose('#rel-from-column', 'City')
  await choose('#rel-to-table', 'Stores')
  await choose('#rel-to-column', 'City')
  const suggested = await waitFor(`${value('#rel-cardinality')} === 'manyToMany' && ${value('#rel-cross-filter')} === 'single'`, 15000)
  check('the cardinality and direction come from the data (many to many, single)', suggested, `${await evaluate(value('#rel-cardinality'))} / ${await evaluate(value('#rel-cross-filter'))}`)
  check('a valid suggestion shows no error', !(await evaluate(alert)))
  await choose('#rel-cardinality', 'oneToMany')
  const refused = await waitFor(`${alert}.includes("isn't valid for this relationship") && ${alert}`, 15000)
  check('one to many with duplicate values on the one side is refused before OK', refused && refused.includes('Customers[City]') && refused.includes('duplicate'), (refused || (await evaluate(alert))).replace(/\s+/g, ' ').slice(0, 220))
  await click(`document.querySelector(${js(`${editor} footer button[type="submit"]`)})`)
  await sleep(1000)
  check('OK keeps the editor open and applies nothing', (await evaluate(`!!document.querySelector(${js(editor)})`)) && (await evaluate(alert)).includes("isn't valid") && !(await dirty()))

  // The security filter check box: only with Both.
  check('"Apply security filter in both directions" is disabled with Single', await evaluate(`${security}?.disabled === true`))
  await choose('#rel-cross-filter', 'both')
  check('it is enabled with Both', await waitFor(`${security}?.disabled === false`, 5000))
  await click(security)
  check('it can be checked', await waitFor(`${security}.checked === true`, 5000))
  await choose('#rel-cross-filter', 'single')
  check('Single clears and disables it again', await waitFor(`${security}.disabled && !${security}.checked`, 5000))
  await click(footerButton(editor, 'Cancel'))
  check('Cancel closes the editor; nothing changed', (await waitFor(`!document.querySelector(${js(editor)})`, 5000)) && (await evaluate(rows)) === before && !(await dirty()))

  // Edit: the security filter of Orders → Customers (already both directions).
  const customers = "Orders[Customer ID] → Customers[Customer ID]"
  await evaluate(`${row(customers)}.click(), true`)
  await click(footerButton(manage, 'Edit'))
  check('Edit opens Edit relationship', await waitFor(`document.querySelector(${js(editor)})?.getAttribute('aria-label') === 'Edit relationship'`, 5000))
  check('the security filter is enabled and off for a both-directions relationship', await waitFor(`${security}?.disabled === false && !${security}.checked`, 5000))
  await click(security)
  await click(`document.querySelector(${js(`${editor} footer button[type="submit"]`)})`)
  check('OK applies it', (await waitFor(`!document.querySelector(${js(editor)})`, 15000)) && (await waitFor(`${title}.includes('*')`, 5000)), await evaluate(alert))
  check('QAT Undo names the edit', (await evaluate(qatUndo)).includes(`Edit relationship ${customers}`), await evaluate(qatUndo))

  // Delete Orders → Stores, then Autodetect finds it again.
  const stores = "Orders[Store ID] → Stores[Store ID]"
  await evaluate(`${row(stores)}.click(), true`)
  await click(footerButton(manage, 'Delete'))
  await waitFor(`document.querySelector(${js(editor)})?.getAttribute('aria-label') === 'Delete relationship'`, 5000)
  await click(`document.querySelector(${js(`${editor} footer button[type="submit"]`)})`)
  check('Delete removes the relationship', await waitFor(`${rows} === ${before - 1} && !${row(stores)}`, 15000))
  check('Autodetect is enabled', await click(footerButton(manage, 'Autodetect')))
  const found = await waitFor(`(document.querySelector(${js(`${manage} .detected`)})?.textContent ?? '').startsWith('Found') && document.querySelector(${js(`${manage} .detected`)}).textContent`, 60000)
  check('Autodetect says "Found 1 new relationship."', found === 'Found 1 new relationship.', found ?? 'no message')
  check('the deleted relationship is back', await waitFor(`${rows} === ${before} && !!${row(stores)}`, 15000))
  check('QAT Undo names Autodetect', await waitFor(`${qatUndo}.includes('Autodetect 1 relationship')`, 5000), await evaluate(qatUndo))
  await evaluate(`${qat('Undo')}.click(), true`)
  check('Undo removes the detected relationship', await waitFor(`${rows} === ${before - 1} && !${row(stores)}`, 15000))
  await evaluate(`${qat('Redo')}.click(), true`)
  check('Redo brings it back', await waitFor(`${rows} === ${before} && !!${row(stores)}`, 15000))
  await click(footerButton(manage, 'Autodetect'))
  const none = await waitFor(`(document.querySelector(${js(`${manage} .detected`)})?.textContent ?? '').startsWith('Found no') && document.querySelector(${js(`${manage} .detected`)}).textContent`, 60000)
  check('a second Autodetect finds nothing new', !!none, none ?? (await evaluate(`document.querySelector(${js(`${manage} .detected`)})?.textContent`)))

  // Save: relationships.tmdl has the detected relationship and the security filter.
  await click(footerButton(manage, 'Close'))
  await waitFor(`!document.querySelector(${js(manage)})`, 5000)
  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const tmdl = readFileSync(join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'relationships.tmdl'), 'utf8').replace(/\r\n/g, '\n')
  const blocks = tmdl.split(/\n(?=relationship )/)
  const block = (from) => blocks.find((b) => b.includes(`fromColumn: ${from}\n`)) ?? ''
  check('relationships.tmdl keeps 8 relationships', blocks.filter((b) => b.startsWith('relationship ')).length === 8, String(blocks.length))
  check('the detected Orders → Stores relationship is saved', /\ttoColumn: Stores\.'Store ID'/.test(block("Orders.'Store ID'")) && !block("Orders.'Store ID'").includes('isActive'), block("Orders.'Store ID'"))
  check(
    'Orders → Customers is saved with the security filter both ways',
    block("Orders.'Customer ID'").includes('crossFilteringBehavior: bothDirections') && block("Orders.'Customer ID'").includes('securityFilteringBehavior: bothDirections'),
    block("Orders.'Customer ID'"),
  )
  check('no relationship joins the cities', !tmdl.includes('Customers.City'))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
