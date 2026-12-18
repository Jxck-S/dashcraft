// M10.1 and M10.11 check of the desktop app (Windows, WebView2): "Delete from model" asks first
// with what refers to the object grouped by kind (Data pane, Properties pane, Model view Delete
// key and card menu, Manage relationships); Cancel keeps it; a data column cannot be deleted;
// deleting a calculated column used by a hierarchy also removes the hierarchy (one undo step);
// the linter runs again after each edit: a deleted measure's broken references show in the
// status bar and the diagnostics panel's Problems tab, and Undo clears them.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/delete-lint.mjs [path/to/dashcraft-app.exe]
import { js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const tableRow = (name) => `[...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === ${js(name)})`
const tableItem = (name) => `${tableRow(name)}?.parentElement`
const fieldRow = (table, name) => `[...(${tableItem(table)}?.querySelectorAll('.row') ?? [])].find((r) => r.querySelector(':scope > .name, :scope > .label > .name, :scope > .label .name')?.textContent === ${js(name)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const dialog = (label) => `document.querySelector(${js(`[role="dialog"][aria-label="${label}"]`)})`
const anyDialog = `document.querySelector('[role="dialog"]')`
const dialogText = `(document.querySelector('[role="dialog"] .body')?.textContent ?? '').replace(/\\s+/g, ' ')`
const section = (prefix) => `[...document.querySelectorAll('[role="dialog"] .dependents section')].find((s) => s.getAttribute('aria-label')?.startsWith(${js(prefix)}))`
const dialogButton = (text) => `[...document.querySelectorAll('[role="dialog"] footer button')].find((b) => b.textContent.trim() === ${js(text)})`
const problemsCell = `document.querySelector('.status-bar .cell.problems')`
const problemsCount = `(() => { const c = document.querySelector('.status-bar .cell.problems'); if (!c) return -1; const m = /Problems \\((\\d+)\\)/.exec(c.textContent); return m ? Number(m[1]) : 0 })()`
const problemErrors = `!!document.querySelector('.status-bar .cell.problems .err')`
const problemRows = `[...document.querySelectorAll('.diagnostics-panel table.problems tbody tr')].map((r) => r.textContent.replace(/\\s+/g, ' ').trim())`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`

let session
try {
  session = await launch(9352)
  const { evaluate, waitFor, key } = session
  const dirty = () => evaluate(`${title}.includes('*')`)
  const click = (expr) => evaluate(`(() => { const b = ${expr}; if (!b || b.disabled) return false; b.click(); return true })()`)
  const undo = () => evaluate(`document.querySelector('.qat button[aria-label="Undo"]').click(), true`)
  const expand = async (table) => {
    await waitFor(`!!${tableRow(table)}`)
    await evaluate(`(() => { const t = ${tableRow(table)}.querySelector('.twisty'); if (!t.classList.contains('open')) t.click(); return true })()`)
  }
  const openFolder = (table, name) => evaluate(`(() => { const t = ${tableItem(table)}.querySelector(${js(`button[aria-label="Expand folder ${name}"]`)}); t?.click(); return true })()`)
  const contextMenu = async (row, label) => {
    await key('Escape', 'Escape', 27)
    await evaluate(`(() => { const r = ${row}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
    return waitFor(`!!${menuItem(label)}`, 5000)
  }
  const cancel = async () => {
    await click(dialogButton('Cancel'))
    return waitFor(`!${anyDialog}`, 5000)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await evaluate(`${tab('Home')}?.click(), true`)
  await waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Home → Refresh loads the data', refreshed, (await evaluate(message)) || 'no message')

  // The linter runs on open and after the refresh (sort-by checks on the loaded data): Acme is clean.
  check('the status bar shows the linter\'s problems', await waitFor(`${problemsCount} >= 0`, 30000), await evaluate(`${problemsCell}?.textContent ?? 'no cell'`))
  await sleep(1500)
  const baseline = await evaluate(problemsCount)
  check('the example has no lint errors (also on the loaded data)', !(await evaluate(problemErrors)), await evaluate(`${problemsCell}?.title`))

  // Data pane: a calculated column with a dependent; Cancel keeps it.
  await expand('Customers')
  await waitFor(`!!${fieldRow('Customers', 'Lifetime Sales')}`, 5000)
  check('a calculated column menu has Delete from model', await contextMenu(fieldRow('Customers', 'Lifetime Sales'), 'Delete from model'))
  check('… enabled', await click(menuItem('Delete from model')))
  check('Delete asks first ("Delete column")', await waitFor(`!!${dialog('Delete column')}`, 10000))
  const question = await evaluate(dialogText)
  check("… with the question", question.includes("Delete the column 'Lifetime Sales' from 'Customers'?"), question.slice(0, 200))
  check('… and the dependents grouped by kind', await waitFor(`${section('Calculated columns')}?.textContent.includes('Value Tier')`, 5000), question.slice(0, 300))
  check('… in red: they will break', question.includes('refers to it and will break') || question.includes('refer to it and will break'))
  check('Cancel keeps the column, nothing changed', (await cancel()) && !!(await evaluate(`!!${fieldRow('Customers', 'Lifetime Sales')}`)) && !(await dirty()))

  // A data column comes from the query: disabled, with the reason.
  await contextMenu(fieldRow('Customers', 'Customer Name'), 'Delete from model')
  const disabled = await evaluate(`(() => { const b = ${menuItem('Delete from model')}; return b ? { disabled: b.disabled || b.getAttribute('aria-disabled') === 'true', title: b.title } : null })()`)
  check('a data column cannot be deleted from the Data pane', disabled?.disabled && /only calculated columns/.test(disabled.title ?? ''), JSON.stringify(disabled))
  await key('Escape', 'Escape', 27)

  // Cascade: a calculated column that is a hierarchy's only level takes the hierarchy with it.
  await contextMenu(fieldRow('Customers', 'Value Tier'), 'Create hierarchy')
  await click(menuItem('Create hierarchy'))
  check('Create hierarchy on Value Tier', await waitFor(`!!${fieldRow('Customers', 'Value Tier Hierarchy')}`, 10000))
  await contextMenu(fieldRow('Customers', 'Value Tier'), 'Delete from model')
  await click(menuItem('Delete from model'))
  await waitFor(`!!${dialog('Delete column')}`, 10000)
  const cascade = await evaluate(dialogText)
  check('the dialog says what goes with the column', cascade.includes('also removes') && cascade.includes("hierarchy 'Customers'[Value Tier Hierarchy]"), cascade.slice(0, 300))
  await click(dialogButton('Delete'))
  check('Delete removes the column and its hierarchy', await waitFor(`!${anyDialog} && !${fieldRow('Customers', 'Value Tier')} && !${fieldRow('Customers', 'Value Tier Hierarchy')}`, 10000))
  check('… as one undo step', (await evaluate(qatUndo)).startsWith('Undo Delete column'), await evaluate(qatUndo))
  await undo()
  check('Undo restores both', await waitFor(`!!${fieldRow('Customers', 'Value Tier')} && !!${fieldRow('Customers', 'Value Tier Hierarchy')}`, 10000))

  // A measure: the dependents, then the delete; the linter finds the broken reference.
  await expand('Orders')
  await waitFor(`!!${tableItem('Orders')}?.querySelector('button[aria-label="Expand folder Sales"]')`, 5000)
  await openFolder('Orders', 'Sales')
  await waitFor(`!!${fieldRow('Orders', 'Total Cost')}`, 5000)
  await contextMenu(fieldRow('Orders', 'Total Cost'), 'Delete from model')
  await click(menuItem('Delete from model'))
  check('a measure asks first ("Delete measure")', await waitFor(`!!${dialog('Delete measure')}`, 10000))
  check('… listing the measures that use it', await waitFor(`${section('Measures')}?.textContent.includes('Gross Margin')`, 5000), await evaluate(dialogText))
  await click(dialogButton('Delete'))
  check('Delete removes the measure', await waitFor(`!${anyDialog} && !${fieldRow('Orders', 'Total Cost')}`, 10000))
  check('the title is marked changed', await waitFor(`${title}.includes('*')`, 5000))
  const errors = await waitFor(`${problemErrors} && ${problemsCount} > ${baseline} && ${problemsCount}`, 15000)
  check('the linter runs after the edit: the status bar shows errors', errors, await evaluate(`${problemsCell}?.title`))
  await click(problemsCell)
  check('clicking it opens the Problems tab', await waitFor(`document.querySelector('.diagnostics-panel [role="tab"][aria-selected="true"]')?.textContent.trim().startsWith('Problems')`, 5000))
  const rows = await waitFor(`${problemRows}.length > 0 && ${problemRows}`, 5000)
  check('… listing the broken reference (LINT007)', rows && rows.some((r) => r.includes('LINT007') && r.includes('Total Cost')), JSON.stringify(rows)?.slice(0, 400))
  await undo()
  check('Undo restores the measure', await waitFor(`!!${fieldRow('Orders', 'Total Cost')}`, 10000))
  check('… and the linter clears the errors', await waitFor(`!${problemErrors} && ${problemsCount} === ${baseline}`, 15000), await evaluate(`${problemsCell}?.title`))
  check('… in the Problems tab too', await waitFor(`!${problemRows}.some((r) => r.includes('LINT007'))`, 5000))
  await click(`document.querySelector('.diagnostics-panel button[aria-label="Close diagnostics"]')`)

  // Properties pane: Delete from model of the selected measure.
  await evaluate(`${fieldRow('Orders', 'Gross Margin')}.click(), true`)
  if (!(await evaluate(`!!document.querySelector('section.properties')`))) {
    await evaluate(`${tab('View')}?.click(), true`)
    await waitFor(`!!document.querySelector('button[title^="DashCraft: show the Properties pane"]')`, 5000)
    await evaluate(`document.querySelector('button[title^="DashCraft: show the Properties pane"]')?.click(), true`)
  }
  const remove = `document.querySelector('section.properties button.remove')`
  check('the Properties pane has Delete from model', await waitFor(`!!${remove} && !${remove}.disabled && ${remove}.title.includes("'Gross Margin'")`, 10000), await evaluate(`${remove}?.title ?? 'no button'`))
  await click(remove)
  check('… which asks first', await waitFor(`!!${dialog('Delete measure')}`, 10000))
  check('… listing Margin % that uses it', await waitFor(`${section('Measures')}?.textContent.includes('Margin %')`, 5000), await evaluate(dialogText))
  check('Cancel keeps it', (await cancel()) && !!(await evaluate(`!!${fieldRow('Orders', 'Gross Margin')}`)))

  // Model view: Delete on a selected table asks first.
  await click(`document.querySelector('.rail button[aria-label="Model view"]')`)
  const header = `[...document.querySelectorAll('.model-view .card-header')].find((b) => b.querySelector('.name')?.textContent === 'Stores')`
  check('the Model view shows the tables', await waitFor(`!!${header}`, 10000))
  await evaluate(`(() => { const b = ${header}; b.click(); b.focus(); return true })()`)
  await sleep(300)
  await key('Delete', 'Delete', 46)
  check('Delete on a selected table asks first ("Delete table")', await waitFor(`!!${dialog('Delete table')}`, 10000))
  const table = await evaluate(dialogText)
  check('… saying what goes with it and what breaks', table.includes("Delete the table 'Stores'?") && table.includes('also removes') && table.includes('Stores'), table.slice(0, 300))
  check('… with the visuals that use it', await waitFor(`!!${section('Visuals')}`, 5000))
  check('Esc keeps it', (await key('Escape', 'Escape', 27), await waitFor(`!${anyDialog}`, 5000)) && !!(await evaluate(`!!${header}`)))
  const lastEdit = await evaluate(qatUndo)
  check('a card\'s menu has Delete from model', await contextMenu(header, 'Delete from model'))
  await click(menuItem('Delete from model'))
  check('… which asks first too', await waitFor(`!!${dialog('Delete table')}`, 10000))
  check('Cancel keeps it', (await cancel()) && !!(await evaluate(`!!${header}`)) && (await evaluate(qatUndo)) === lastEdit, await evaluate(qatUndo))

  // Manage relationships → Delete lists what uses the relationship (USERELATIONSHIP).
  await evaluate(`${tab('Modeling')}?.click(), true`)
  await waitFor(`!!document.querySelector('button[title^="Manage relationships"]')`, 5000)
  await evaluate(`document.querySelector('button[title^="Manage relationships"]').click(), true`)
  const manage = '[role="dialog"][aria-label="Manage relationships"]'
  await waitFor(`!!document.querySelector(${js(manage)})`, 5000)
  const shipRow = `[...document.querySelectorAll(${js(`${manage} input[aria-label]`)})].find((i) => i.getAttribute('aria-label').includes('Ship Date'))`
  check('Manage relationships lists Orders[Ship Date] → Date', await waitFor(`!!${shipRow}`, 5000))
  await evaluate(`${shipRow}.click(), true`)
  await click(`[...document.querySelectorAll(${js(`${manage} footer button`)})].find((b) => b.textContent.trim() === 'Delete')`)
  check('Delete opens Delete relationship', await waitFor(`!!${dialog('Delete relationship')}`, 5000))
  check('… listing Shipped Sales (USERELATIONSHIP)', await waitFor(`${section('Measures')}?.textContent.includes('Shipped Sales')`, 10000), await evaluate(`${dialog('Delete relationship')}?.textContent.replace(/\\s+/g, ' ').slice(0, 300)`))
  await click(`[...document.querySelectorAll('[role="dialog"][aria-label="Delete relationship"] footer button')].find((b) => b.textContent.trim() === 'Cancel')`)
  check('Cancel keeps it; nothing changed since the undo', (await waitFor(`!${dialog('Delete relationship')}`, 5000)) && !!(await evaluate(`!!${shipRow}`)))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
