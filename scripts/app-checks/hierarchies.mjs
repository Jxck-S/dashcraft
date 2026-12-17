// M10.5 hierarchies and folders check of the desktop app (Windows, WebView2): a column's
// "Create hierarchy" makes "<column> Hierarchy", "Add to hierarchy" adds a level, a level's menu
// moves and renames it, the Properties pane renames the hierarchy and adds and removes levels,
// `A\B` display folders show as nested folders, a Ctrl+click multi-selection edits the display
// folder and Hidden of several fields as one undo step, "Delete from model" asks first, every edit
// is one undo step, and Ctrl+S writes the hierarchy and folders to TMDL.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/hierarchies.mjs [path/to/dashcraft-app.exe]
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const tableRow = (name) => `[...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === ${js(name)})`
const tableItem = (name) => `${tableRow(name)}?.parentElement`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const menuTexts = `[...document.querySelectorAll('.menu [role="menuitem"], .menu .header, .menu [role="presentation"]')].map((b) => b.textContent.trim()).filter(Boolean)`
/** A field or level row (`.leaf` button or hierarchy row) of `table` named `name`. */
const fieldRow = (table, name) => `[...${tableItem(table)}.querySelectorAll('.row')].find((r) => r.querySelector(':scope > .name, :scope > .label > .name, :scope > .label .name')?.textContent === ${js(name)})`
const levelNames = (table, hierarchy) =>
  `(() => { const t = [...${tableItem(table)}.querySelectorAll('li[role="treeitem"]')].find((li) => li.querySelector(':scope > .row .label .name')?.textContent === ${js(hierarchy)}); return t ? [...t.querySelectorAll('.level .name, .level input')].map((n) => n.textContent || n.value) : null })()`
const folderNames = (table) => `[...${tableItem(table)}.querySelectorAll('.folder-row .name')].map((n) => n.textContent)`
const prop = (id) => `document.querySelector(${js(`#${id}`)})`

let session
try {
  session = await launch(9345)
  const { evaluate, waitFor, key, type, copy } = session
  const tmdl = (table) => readFileSync(join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'tables', `${table}.tmdl`), 'utf8')

  const expand = async (table) => {
    await waitFor(`!!${tableRow(table)}`)
    await evaluate(`(() => { const t = ${tableRow(table)}.querySelector('.twisty'); if (!t.classList.contains('open')) t.click(); return true })()`)
  }
  const contextMenu = async (row, label) => {
    await key('Escape', 'Escape', 27)
    await evaluate(`(() => { const r = ${row}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
    return waitFor(`!!${menuItem(label)}`, 5000)
  }
  const clickMenu = (label) => evaluate(`${menuItem(label)}.click(), true`)
  const undo = () => evaluate(`document.querySelector('.qat button[aria-label="Undo"]').click(), true`)
  /** Types `value` into a Properties pane text field and commits it with Enter. */
  const setText = async (id, value) => {
    await evaluate(`(() => { const f = ${prop(id)}; f.focus(); f.select(); return true })()`)
    if (value === '') await key('Delete', 'Delete', 46)
    else await type(value)
    await key('Enter', 'Enter', 13)
  }
  const openPropertiesPane = async (ready) => {
    if (!(await evaluate(`!!document.querySelector('section.properties')`))) {
      await evaluate(`[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === 'View')?.click(), true`)
      await waitFor(`!!document.querySelector('button[title^="DashCraft: show the Properties pane"]')`, 5000)
      await evaluate(`document.querySelector('button[title^="DashCraft: show the Properties pane"]')?.click(), true`)
    }
    return waitFor(`!!(${ready})`, 15000)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  await expand('Products')
  await waitFor(`!!${fieldRow('Products', 'Price Band')}`)

  // Column → Create hierarchy.
  check('a column menu has Create hierarchy', await contextMenu(fieldRow('Products', 'Price Band'), 'Create hierarchy'))
  await clickMenu('Create hierarchy')
  check('Create hierarchy makes "Price Band Hierarchy"', await waitFor(`!!${fieldRow('Products', 'Price Band Hierarchy')}`, 10000))
  check('the title is marked changed', await waitFor(`${title}.includes('*')`, 5000))
  check('QAT Undo names the creation', (await evaluate(qatUndo)).includes("Create hierarchy 'Price Band Hierarchy'"), await evaluate(qatUndo))
  check('the new hierarchy is selected', await waitFor(`(document.querySelector('.row.selected .name')?.textContent ?? '') === 'Price Band Hierarchy'`, 5000))
  check('a second Create hierarchy offers a unique name', await contextMenu(fieldRow('Products', 'Price Band'), 'Create hierarchy'))
  await clickMenu('Create hierarchy')
  check('… "Price Band Hierarchy 2"', await waitFor(`!!${fieldRow('Products', 'Price Band Hierarchy 2')}`, 10000))
  await undo()
  check('Undo removes it in one step', await waitFor(`!${fieldRow('Products', 'Price Band Hierarchy 2')} && !!${fieldRow('Products', 'Price Band Hierarchy')}`, 10000))

  // Column → Add to hierarchy.
  check('a column menu lists the hierarchies to add to', await contextMenu(fieldRow('Products', 'List Price'), 'Price Band Hierarchy'))
  const listed = await evaluate(menuTexts)
  check('… under "Add to hierarchy", with Product Hierarchy', listed.includes('Add to hierarchy') && listed.includes('Product Hierarchy'), listed.join(' | '))
  await clickMenu('Price Band Hierarchy')
  check('QAT Undo names the new level', await waitFor(`${qatUndo}.includes("Add 'List Price' to hierarchy 'Price Band Hierarchy'")`, 10000), await evaluate(qatUndo))
  await evaluate(`(() => { const t = document.querySelector('button[aria-label="Expand hierarchy Price Band Hierarchy"]'); t?.click(); return true })()`)
  const levels = await waitFor(`(${levelNames('Products', 'Price Band Hierarchy')} ?? []).length === 2 && ${levelNames('Products', 'Price Band Hierarchy')}`, 5000)
  check('the hierarchy shows its two levels', levels && levels.join() === 'Price Band,List Price', JSON.stringify(levels))
  const levelRow = (name) => `[...${tableItem('Products')}.querySelectorAll('.level')].find((r) => r.querySelector('.name')?.textContent === ${js(name)})`
  check('a column already a level is disabled', await contextMenu(fieldRow('Products', 'List Price'), 'Price Band Hierarchy') && (await evaluate(`${menuItem('Price Band Hierarchy')}.disabled`)))
  await key('Escape', 'Escape', 27)

  // Level menu: move up, rename.
  check('a level menu has Move up', await contextMenu(levelRow('List Price'), 'Move up'))
  check('… and Move down is disabled on the last level', await evaluate(`${menuItem('Move down')}.disabled`))
  await clickMenu('Move up')
  const moved = await waitFor(`${levelNames('Products', 'Price Band Hierarchy')}?.join() === 'List Price,Price Band'`, 10000)
  check('Move up reorders the levels', moved, JSON.stringify(await evaluate(levelNames('Products', 'Price Band Hierarchy'))))
  check('QAT Undo names the move', (await evaluate(qatUndo)).includes("Move level 'List Price' up"), await evaluate(qatUndo))
  check('a level menu has Rename', await contextMenu(levelRow('List Price'), 'Rename'))
  await clickMenu('Rename')
  check('Rename opens an inline field with the focus', await waitFor(`document.activeElement?.getAttribute('aria-label') === 'Rename List Price'`, 5000))
  await type('Price')
  await key('Enter', 'Enter', 13)
  const renamed = await waitFor(`${levelNames('Products', 'Price Band Hierarchy')}?.join() === 'Price,Price Band'`, 10000)
  check('Enter renames the level', renamed, JSON.stringify(await evaluate(levelNames('Products', 'Price Band Hierarchy'))))
  check('QAT Undo names the rename', (await evaluate(qatUndo)).includes("Rename level 'List Price' to 'Price'"), await evaluate(qatUndo))

  // Properties pane of the hierarchy.
  await evaluate(`${fieldRow('Products', 'Price Band Hierarchy')}.querySelector('.label').click(), true`)
  check('the Properties pane shows the hierarchy', await openPropertiesPane(`${prop('prop-name')}?.value === 'Price Band Hierarchy'`))
  check('… with its two levels', await waitFor(`!!document.querySelector('.levels') && document.querySelectorAll('.levels ol > li').length === 2`, 5000))
  await evaluate(`(() => { const s = ${prop('prop-add-level')}; s.value = 'Category'; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
  check('Add level adds a column', await waitFor(`document.querySelectorAll('.levels ol > li').length === 3`, 10000))
  check('… as the bottom level', await waitFor(`${levelNames('Products', 'Price Band Hierarchy')}?.join() === 'Price,Price Band,Category'`, 5000), JSON.stringify(await evaluate(levelNames('Products', 'Price Band Hierarchy'))))
  await evaluate(`document.querySelector('.levels button[aria-label="Remove Category from the hierarchy"]').click(), true`)
  check('Remove takes it out again', await waitFor(`document.querySelectorAll('.levels ol > li').length === 2`, 10000))
  await evaluate(`document.querySelector('.levels button[aria-label="Move Price Band up"]').click(), true`)
  check('the pane moves a level', await waitFor(`${levelNames('Products', 'Price Band Hierarchy')}?.join() === 'Price Band,Price'`, 10000))
  await setText('prop-name', 'Price Levels')
  check('the Name field renames the hierarchy', await waitFor(`!!${fieldRow('Products', 'Price Levels')}`, 10000))
  check('QAT Undo names the hierarchy rename', (await evaluate(qatUndo)).includes("'Price Band Hierarchy'"), await evaluate(qatUndo))
  await setText('prop-display-folder', 'Pricing')
  check('a hierarchy display folder shows as a folder', await waitFor(`${folderNames('Products')}.includes('Pricing')`, 10000))

  // Nested display folders.
  await expand('Orders')
  await waitFor(`${folderNames('Orders')}.includes('Orders')`, 5000)
  const openFolder = (table, name) => evaluate(`(() => { const t = ${tableItem(table)}.querySelector(${js(`button[aria-label="Expand folder ${name}"]`)}); t?.click(); return true })()`)
  await openFolder('Orders', 'Orders')
  await waitFor(`!!${fieldRow('Orders', 'Order Count')}`, 5000)
  await evaluate(`${fieldRow('Orders', 'Order Count')}.click(), true`)
  check('a measure shows its display folder', await openPropertiesPane(`${prop('prop-display-folder')}?.value === 'Orders'`))
  await setText('prop-display-folder', 'Orders\\Counts')
  check('an A\\B display folder nests a folder', await waitFor(`${folderNames('Orders')}.includes('Counts')`, 10000), JSON.stringify(await evaluate(folderNames('Orders'))))
  check('… whose folder row sits inside the parent folder', await evaluate(`(() => { const parent = [...${tableItem('Orders')}.querySelectorAll('li[role="treeitem"]')].find((li) => li.querySelector(':scope > .folder-row .name')?.textContent === 'Orders'); return !!parent?.querySelector(':scope > ul .folder-row button[aria-label$="folder Counts"]') })()`))
  await openFolder('Orders', 'Counts')
  check('… and holds the measure', await waitFor(`!!${fieldRow('Orders', 'Order Count')}`, 5000))

  // Multi-select: Ctrl+click two measures, one display folder edit.
  await evaluate(`${fieldRow('Orders', 'Units Sold')}.click(), true`)
  await evaluate(`${fieldRow('Orders', 'Active Customers')}.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, ctrlKey: true })), true`)
  check('Ctrl+click selects two fields', await waitFor(`document.querySelectorAll('.data-pane .row.selected').length === 2`, 5000))
  check('the Properties pane edits both', await waitFor(`${prop('prop-multi-display-folder')}?.value === 'Orders'`, 5000), await evaluate(`document.querySelector('.properties h3')?.textContent`))
  check('… with the format string shared by measures', await evaluate(`!!${prop('prop-multi-format-string')}`))
  await setText('prop-multi-display-folder', 'Orders\\Counts')
  const both = `(() => { const c = [...${tableItem('Orders')}.querySelectorAll('li[role="treeitem"]')].find((li) => li.querySelector(':scope > .folder-row .name')?.textContent === 'Counts'); return ['Units Sold', 'Active Customers', 'Order Count'].every((n) => [...(c?.querySelectorAll('.leaf .name') ?? [])].some((e) => e.textContent === n)) })()`
  check('one edit moves both into the nested folder', await waitFor(both, 10000))
  check('QAT Undo names the multi edit', (await evaluate(qatUndo)).includes('Change the display folder of 2 fields'), await evaluate(qatUndo))
  await undo()
  check('one Undo moves both back', await waitFor(`!${both} && ${fieldRow('Orders', 'Units Sold')} && ${fieldRow('Orders', 'Active Customers')} && true`, 10000))
  await sleep(200)
  await evaluate(`[...document.querySelectorAll('.qat button')].find((b) => b.getAttribute('aria-label') === 'Redo')?.click(), true`)
  check('Redo moves both again', await waitFor(both, 10000))

  // Multi-select across tables: Hidden.
  await evaluate(`${fieldRow('Orders', 'Units Sold')}.click(), true`)
  await evaluate(`${fieldRow('Products', 'Unit Cost')}.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, ctrlKey: true })), true`)
  check('Ctrl+click selects fields of two tables', await waitFor(`!!${prop('prop-multi-hidden')} && document.querySelector('.properties h3')?.textContent === '1 column, 1 measure'`, 5000), await evaluate(`document.querySelector('.properties h3')?.textContent`))
  await evaluate(`${prop('prop-multi-hidden')}.click(), true`)
  check('one Hidden edit hides both', await waitFor(`${qatUndo}.includes('Hide 2 fields')`, 10000), await evaluate(qatUndo))
  await undo()
  check('one Undo shows both again', await waitFor(`!${qatUndo}.includes('Hide 2 fields') && !!${fieldRow('Products', 'Unit Cost')}`, 10000))

  // Hierarchy → Delete from model asks first; Undo restores it.
  await openFolder('Products', 'Pricing')
  await waitFor(`!!${fieldRow('Products', 'Price Levels')}`, 5000)
  check('a hierarchy menu has Delete from model', await contextMenu(fieldRow('Products', 'Price Levels'), 'Delete from model'))
  await clickMenu('Delete from model')
  const dialog = `document.querySelector('[role="dialog"][aria-label="Delete hierarchy"]')`
  check('Delete asks first', await waitFor(`!!${dialog}`, 5000))
  await evaluate(`[...${dialog}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Delete').click(), true`)
  check('… and deletes it', await waitFor(`!${fieldRow('Products', 'Price Levels')}`, 10000))
  await undo()
  check('Undo restores it', await waitFor(`!!${fieldRow('Products', 'Price Levels')}`, 10000))

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const products = tmdl('Products')
  const block = products.slice(products.indexOf("\thierarchy 'Price Levels'"))
  check('Products.tmdl has the hierarchy', products.includes("\thierarchy 'Price Levels'"))
  check('… in its display folder', /^\thierarchy 'Price Levels'\r?\n(\t\t.*\r?\n)*?\t\tdisplayFolder: Pricing\r?\n/m.test(block))
  check('… with its levels in order', /\t\tlevel 'Price Band'\r?\n(\t\t\t.*\r?\n|\r?\n)*?\t\tlevel Price\r?\n(\t\t\t.*\r?\n)*?\t\t\tcolumn: 'List Price'/.test(block), block.split(/\r?\n/).slice(0, 12).join(' | '))
  const orders = tmdl('Orders')
  check('Orders.tmdl has the nested folders', ['Order Count', 'Units Sold', 'Active Customers'].every((m) => new RegExp(`\\tmeasure '${m}'[^\\n]*\\r?\\n(\\t\\t[^\\n]*\\r?\\n)*?\\t\\tdisplayFolder: Orders\\\\Counts\\r?\\n`).test(orders)))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
