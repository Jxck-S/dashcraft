// M10.7 check of the desktop app (Windows, WebView2): Model view editing. Dragging a table card
// moves it (one undo step: undo and redo follow) and Save writes diagramLayout.json the way
// Desktop does; + creates a layout, a table and its related tables are added to it, the tab is
// renamed (a duplicate name is refused) and deleted (undo brings it back); a column dragged onto a
// column of another table opens Create relationship prefilled; the Data pane's Model tab lists the
// model's objects. Only diagramLayout.json is written.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/model-view.mjs [path/to/dashcraft-app.exe]
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, root, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const card = (table) => `document.querySelector(${js(`.model-view .card[data-table="${table}"]`)})`
const header = (table) => `${card(table)}?.querySelector('.card-header')`
const column = (table, name) => `document.querySelector(${js(`.model-view .card button[data-table="${table}"][data-column="${name}"]`)})`
const cardNames = `[...document.querySelectorAll('.model-view .card')].map((c) => c.dataset.table)`
const layoutTab = (name) => `document.querySelector(${js(`.layout-tabs [role="tab"][data-layout="${name}"]`)})`
const layoutNames = `[...document.querySelectorAll('.layout-tabs [role="tab"]')].map((t) => t.dataset.layout)`
const activeLayout = `(document.querySelector('.layout-tabs [role="tab"][aria-selected="true"]')?.dataset.layout ?? '')`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const qat = (label) => `document.querySelector('.qat button[aria-label="${label}"]')`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const position = (table) => `(() => { const c = ${card(table)}; return c ? [parseFloat(c.style.left), parseFloat(c.style.top)] : null })()`
const editor = '[role="dialog"][aria-label$=" relationship"]'
const value = (id) => `(document.querySelector(${js(id)})?.value ?? '')`

let session
try {
  session = await launch(9349)
  const { evaluate, waitFor, key, send, copy } = session
  const dirty = () => evaluate(`${title}.includes('*')`)
  const center = (expr) => evaluate(`(() => { const e = ${expr}; if (!e) return null; const b = e.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 } })()`)
  const mouse = (type, { x, y }, buttons) => send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons, clickCount: type === 'mouseMoved' ? 0 : 1 })
  const drag = async (from, to) => {
    await mouse('mouseMoved', from, 0)
    await mouse('mousePressed', from, 1)
    for (let i = 1; i <= 10; i++) {
      await mouse('mouseMoved', { x: from.x + ((to.x - from.x) * i) / 10, y: from.y + ((to.y - from.y) * i) / 10 }, 1)
      await sleep(16)
    }
    await mouse('mouseReleased', to, 0)
  }
  const contextMenu = async (target, label) => {
    await key('Escape', 'Escape', 27)
    await evaluate(`(() => { const r = ${target}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
    return waitFor(`!!${menuItem(label)}`, 5000)
  }
  const save = async () => {
    await evaluate(`document.activeElement?.blur(), true`)
    await key('s', 'KeyS', 83, CTRL)
    const saved = await waitFor(`!${title}.includes('*')`, 15000)
    await sleep(300)
    return saved
  }
  const layoutFile = join(copy, 'AcmeOutfitters.SemanticModel', 'diagramLayout.json')
  const readLayout = () => JSON.parse(readFileSync(layoutFile, 'utf8'))
  const fixture = (path) => readFileSync(join(root, 'reference', 'examples', 'acme-outfitters', path))
  const unchanged = (path) => readFileSync(join(copy, path)).equals(fixture(path))

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  await evaluate(`document.querySelector('.rail button[aria-label="Model view"]').click(), true`)
  check('the Model view shows a card per table', await waitFor(`${cardNames}.includes('Orders') && ${cardNames}.includes('Customers')`, 15000), JSON.stringify(await evaluate(cardNames)))
  check('without diagramLayout.json there is one layout, All tables', JSON.stringify(await evaluate(layoutNames)) === '["All tables"]' && !existsSync(layoutFile), JSON.stringify(await evaluate(layoutNames)))
  const tableCount = (await evaluate(cardNames)).length

  // Move Orders: one undo step; the card stays where it was dropped.
  const before = await evaluate(position('Orders'))
  const grip = await center(header('Orders'))
  await drag(grip, { x: grip.x + 90, y: grip.y + 60 })
  check('dragging the Orders header moves it (QAT Undo names it)', await waitFor(`${qatUndo}.includes("Move table 'Orders'")`, 10000), await evaluate(qatUndo))
  await waitFor(`!${card('Orders')}.classList.contains('moving')`, 5000)
  const after = await evaluate(position('Orders'))
  check('the card stays where it was dropped', after && (after[0] > before[0] + 10 || after[1] > before[1] + 10), `${before} → ${after}`)
  check('the document is dirty', await dirty())
  check('a drag does not select the table (no Properties change)', !(await evaluate(`${card('Orders')}.classList.contains('selected')`)))
  await evaluate(`${qat('Undo')}.click(), true`)
  check('Undo puts it back', await waitFor(`JSON.stringify(${position('Orders')}) === ${js(JSON.stringify(before))}`, 10000), JSON.stringify(await evaluate(position('Orders'))))
  await evaluate(`${qat('Redo')}.click(), true`)
  check('Redo moves it again', await waitFor(`JSON.stringify(${position('Orders')}) === ${js(JSON.stringify(after))}`, 10000), JSON.stringify(await evaluate(position('Orders'))))
  check('Ctrl+S saves', await save())
  const saved = existsSync(layoutFile) ? readLayout() : null
  const all = saved?.diagrams?.find((d) => d.name === 'All tables')
  const orders = all?.nodes?.find((n) => n.nodeIndex === 'Orders')
  check('diagramLayout.json is written with version 1.1.0 and All tables as the default', saved?.version === '1.1.0' && saved?.defaultDiagram === 'All tables', JSON.stringify(saved)?.slice(0, 160))
  check(`All tables places every table (${tableCount})`, all?.nodes?.length === tableCount, String(all?.nodes?.length))
  check('Orders is saved where it was dropped, with its lineage tag', orders && orders.location.x === after[0] && orders.location.y === after[1] && !!orders.nodeLineageTag, JSON.stringify(orders))
  const text = existsSync(layoutFile) ? readFileSync(layoutFile, 'utf8') : ''
  check('the file is Desktop-shaped (CRLF, 2-space indent, no BOM, no final newline)', text.includes('\r\n  "diagrams": [') && text.charCodeAt(0) === 0x7b && !text.endsWith('\n'))
  check('the model files are untouched', unchanged('AcmeOutfitters.SemanticModel/definition/model.tmdl') && unchanged('AcmeOutfitters.SemanticModel/definition/relationships.tmdl'))

  // + : a new, empty layout; add Orders, then its related tables.
  await evaluate(`document.querySelector('.layout-tabs button.add').click(), true`)
  check('+ creates and selects Layout 1', await waitFor(`${activeLayout} === 'Layout 1'`, 10000), await evaluate(activeLayout))
  check('the new layout is empty', (await evaluate(cardNames)).length === 0 && (await evaluate(`!!document.querySelector('.layout-hint')`)))
  const add = `document.querySelector('.layout-tools select')`
  await waitFor(`[...${add}.options].some((o) => o.value === 'Orders')`, 5000)
  await evaluate(`(() => { const s = ${add}; s.value = 'Orders'; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
  check('"Add a table" adds Orders', await waitFor(`JSON.stringify(${cardNames}) === '["Orders"]'`, 10000), JSON.stringify(await evaluate(cardNames)))
  check('Orders has "Add related tables"', await contextMenu(header('Orders'), 'Add related tables'))
  await evaluate(`${menuItem('Add related tables')}.click(), true`)
  check('its related tables join it', await waitFor(`${cardNames}.length > 2 && ${cardNames}.includes('Customers') && ${cardNames}.includes('Stores')`, 10000), JSON.stringify(await evaluate(cardNames)))
  const related = (await evaluate(cardNames)).length
  check('Remove from layout drops a card', await contextMenu(header('Stores'), 'Remove from layout'))
  await evaluate(`${menuItem('Remove from layout')}.click(), true`)
  check('Stores is no longer in the layout', await waitFor(`${cardNames}.length === ${related - 1} && !${cardNames}.includes('Stores')`, 10000))

  // Rename: double-click the tab; a duplicate name is refused, Enter renames.
  await evaluate(`${layoutTab('Layout 1')}.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), true`)
  const input = `document.querySelector('.layout-tabs .rename input')`
  check('double-clicking the tab edits its name', await waitFor(`document.activeElement === ${input}`, 5000))
  const typeName = (name) => evaluate(`(() => { const i = ${input}; i.value = ${js(name)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true })()`)
  await typeName('all TABLES')
  await key('Enter', 'Enter', 13)
  check('a duplicate name is refused', await waitFor(`(document.querySelector('.layout-tabs .rename-error')?.textContent ?? '').length > 0`, 5000))
  await typeName('Sales')
  await key('Enter', 'Enter', 13)
  check('Enter renames the layout', await waitFor(`${activeLayout} === 'Sales' && !${layoutTab('Layout 1')}`, 10000), JSON.stringify(await evaluate(layoutNames)))
  check('QAT Undo names the rename', (await evaluate(qatUndo)).includes("Rename layout 'Layout 1'"), await evaluate(qatUndo))

  // Delete from the tab's menu; undo brings it back.
  check('the default layout cannot be deleted', (await contextMenu(layoutTab('All tables'), 'Delete')) && (await evaluate(`${menuItem('Delete')}.disabled`)))
  check('a custom layout can', await contextMenu(layoutTab('Sales'), 'Delete'))
  await evaluate(`${menuItem('Delete')}.click(), true`)
  check('Delete removes the tab and shows All tables', await waitFor(`!${layoutTab('Sales')} && ${activeLayout} === 'All tables'`, 10000), JSON.stringify(await evaluate(layoutNames)))
  await evaluate(`${qat('Undo')}.click(), true`)
  check('Undo brings the layout back', await waitFor(`!!${layoutTab('Sales')}`, 10000), JSON.stringify(await evaluate(layoutNames)))

  // Column → column: Create relationship, prefilled; Cancel closes it.
  await evaluate(`${layoutTab('All tables')}.click(), true`)
  await waitFor(`${cardNames}.length === ${tableCount}`, 5000)
  await evaluate(`${column('Customers', 'City')}?.scrollIntoView({ block: 'nearest' }), ${column('Stores', 'City')}?.scrollIntoView({ block: 'nearest' }), true`)
  const undoBefore = await evaluate(qatUndo)
  const from = await center(column('Customers', 'City'))
  const to = await center(column('Stores', 'City'))
  check('Customers[City] and Stores[City] are on their cards', !!from && !!to)
  if (from && to) await drag(from, to)
  check('dropping a column on a column opens Create relationship', await waitFor(`document.querySelector(${js(editor)})?.getAttribute('aria-label') === 'Create relationship'`, 10000))
  const ends = await evaluate(`[${value('#rel-from-table')}, ${value('#rel-from-column')}, ${value('#rel-to-table')}, ${value('#rel-to-column')}].join(' ')`)
  check('it is prefilled with the two columns', ends === 'Customers City Stores City' || ends === 'Stores City Customers City', ends)
  check('Manage relationships is not shown behind it', !(await evaluate(`!!document.querySelector('[role="dialog"][aria-label="Manage relationships"]')`)))
  await evaluate(`[...document.querySelectorAll(${js(`${editor} footer button`)})].find((b) => b.textContent.trim() === 'Cancel').click(), true`)
  check('Cancel closes it; nothing changed', (await waitFor(`!document.querySelector('[role="dialog"]')`, 5000)) && (await evaluate(qatUndo)) === undoBefore, await evaluate(qatUndo))

  // The Data pane's Model tab: the Model explorer.
  await evaluate(`[...document.querySelectorAll('.pane-tabs button')].find((b) => b.textContent.trim() === 'Model').click(), true`)
  check('the Data pane has a Model tab with the Model explorer', await waitFor(`!!document.querySelector('[aria-label="Model explorer"] .section')`, 10000))
  const sections = await evaluate(`[...document.querySelectorAll('[aria-label="Model explorer"] .section')].map((s) => s.querySelector('.name').textContent + ' ' + s.querySelector('.count').textContent)`)
  const countOf = (name) => Number((sections.find((s) => s.startsWith(name + ' ')) ?? '').slice(name.length + 1))
  check('its sections follow Desktop (calculation group tables under Calculation groups)', sections.length === 9 && sections.includes('Relationships 8') && countOf('Tables') + countOf('Calculation groups') === tableCount, JSON.stringify(sections))
  await evaluate(`[...document.querySelectorAll('[aria-label="Model explorer"] .section')].find((s) => s.textContent.includes('Relationships')).click(), true`)
  const relItem = `[...document.querySelectorAll('[aria-label="Model explorer"] .item')].find((b) => b.textContent.includes('Orders') && b.textContent.includes('Customers'))`
  check('a relationship can be selected', await waitFor(`!!${relItem}`, 5000) && (await evaluate(`${relItem}.click(), true`)) && (await waitFor(`!!document.querySelector('[aria-label="Model explorer"] .row.selected')`, 5000)))
  await evaluate(`[...document.querySelectorAll('.pane-tabs button')].find((b) => b.textContent.trim() === 'Tables').click(), true`)

  // Save again: both layouts, only diagramLayout.json written.
  check('Ctrl+S saves the layouts', await save())
  const final = readLayout()
  const sales = final.diagrams.find((d) => d.name === 'Sales')
  check('diagramLayout.json has All tables and Sales', final.diagrams.map((d) => d.name).join('|') === 'All tables|Sales', final.diagrams.map((d) => d.name).join('|'))
  check('Sales keeps its tables without Stores', sales && sales.nodes.some((n) => n.nodeIndex === 'Orders') && !sales.nodes.some((n) => n.nodeIndex === 'Stores'), JSON.stringify(sales?.nodes?.map((n) => n.nodeIndex)))
  check('the model files are still untouched', unchanged('AcmeOutfitters.SemanticModel/definition/model.tmdl') && unchanged('AcmeOutfitters.SemanticModel/definition/relationships.tmdl'))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
