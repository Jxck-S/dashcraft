// M10.2 Enter data check of the desktop app (Windows, WebView2): Home → Enter data opens the
// Create Table dialog; column headers are renamed by double-click, cells typed with Tab moving on
// (and adding a row past the last one), tab-separated text pasted, the types detected from the
// values; Load creates the table (selected, one undo step) with its rows in the Table view; the
// Data pane's Edit data reopens the dialog with the content, a row is added and Load replaces it;
// undo and redo follow; Ctrl+S writes Power BI Desktop's Enter-data M to the table's TMDL file,
// and the app started again on the saved project evaluates it on Refresh.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/enter-data.mjs [path/to/dashcraft-app.exe]
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const PORT = 9347
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const qat = (label) => `document.querySelector('.qat button[aria-label="${label}"]')`
const tableRow = (name) => `[...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === ${js(name)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const selectedTable = `(document.querySelector('.table-row.selected .name')?.textContent ?? '')`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const dialog = (label) => `document.querySelector(${js(`[role="dialog"][aria-label="${label}"]`)})`
const anyDialog = `document.querySelector('[role="dialog"]')`
const cell = (row, column) => `document.querySelector('input[data-row="${row}"][data-col="${column}"]')`
const header = (column) => `document.querySelectorAll('th.column')[${column}]`
const dialogError = `(document.querySelector('[role="dialog"] .error')?.textContent ?? '')`
const rowCount = `(document.querySelector('.filter-bar .count')?.textContent.trim() ?? '')`
const gridText = `(document.querySelector('.grid-wrap')?.textContent ?? '')`

let session
try {
  session = await launch(PORT)
  const { evaluate, waitFor, key, type, copy } = session
  const goalsFile = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'tables', 'Goals.tmdl')

  const contextMenu = async (target, item) => {
    await evaluate(`(() => { const r = ${target}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
    return waitFor(`!!${menuItem(item)}`, 5000)
  }
  const ribbonCommand = async (group, label) => {
    await waitFor(`!!document.querySelector('.ribbon [data-group=${js(group)}]')`, 5000)
    if (await evaluate(`!!${ribbonButton(label)}`)) return evaluate(`(() => { const b = ${ribbonButton(label)}; if (b.disabled) return false; b.click(); return true })()`)
    await evaluate(`document.querySelector('.ribbon [data-group=${js(group)}][data-compact="true"] button')?.click(), true`)
    if (!(await waitFor(`!!${menuItem(label)}`, 5000))) return false
    return evaluate(`(() => { const b = ${menuItem(label)}; if (b.disabled) return false; b.click(); return true })()`)
  }
  const focusCell = (row, column) => evaluate(`(() => { const i = ${cell(row, column)}; i.focus(); i.select(); return document.activeElement === i })()`)
  const tabKey = () => key('Tab', 'Tab', 9)
  const renameHeader = async (column, name) => {
    await evaluate(`${header(column)}.querySelector('button.header').dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), true`)
    await waitFor(`document.activeElement?.classList.contains('header-name')`, 5000)
    await type(name)
    await key('Enter', 'Enter', 13)
    return waitFor(`${header(column)}.querySelector('button.header')?.textContent === ${js(name)}`, 5000)
  }
  const load = () => evaluate(`[...document.querySelectorAll('[role="dialog"] footer button')].find((b) => b.textContent.trim() === 'Load').click(), true`)
  const viewData = async (table) => {
    await contextMenu(tableRow(table), 'View data')
    await evaluate(`${menuItem('View data')}.click(), true`)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  await waitFor(`!!${tableRow('Orders')}`)

  // Home → Enter data: the Create Table dialog with one empty cell of Column1.
  await evaluate(`${tab('Home')}?.click(), true`)
  check('Home → Enter data is enabled', await ribbonCommand('data', 'Enter data'))
  check('the Create Table dialog opens', await waitFor(`!!${dialog('Create Table')}`, 5000))
  const initial = await evaluate(`({ name: document.querySelector('#enter-data-name')?.value, headers: [...document.querySelectorAll('th.column button.header')].map((b) => b.textContent), cells: document.querySelectorAll('input[data-row]').length })`)
  check('it starts with a free name and one empty Column1 cell', initial.name === 'Table' && initial.headers.join() === 'Column1' && initial.cells === 1, JSON.stringify(initial))

  await evaluate(`document.querySelector('button[aria-label="Add a column"]').click(), true`)
  check('* adds Column2 and focuses its cell', await waitFor(`document.activeElement === ${cell(0, 1)}`, 5000), await evaluate(`document.activeElement?.outerHTML.slice(0, 80) ?? ''`))
  check('double-click renames Column1 to Region', await renameHeader(0, 'Region'))
  check('double-click renames Column2 to Goal', await renameHeader(1, 'Goal'))

  check('a click on a cell edits it', await focusCell(0, 0))
  await type('North')
  await tabKey()
  check('Tab moves to the next cell', await waitFor(`document.activeElement === ${cell(0, 1)}`, 5000))
  await type('1200')
  await tabKey()
  check('Tab past the last cell adds a row', await waitFor(`document.activeElement === ${cell(1, 0)}`, 5000))
  await type('South')
  await tabKey()
  await type('800')
  // Enter moves down, past the last row onto a new one; a paste of tab-separated text (Excel) fills
  // the grid from the cell it lands in.
  await key('Enter', 'Enter', 13)
  check('Enter past the last row adds a row', await waitFor(`document.activeElement === ${cell(2, 1)}`, 5000))
  await evaluate(`(() => { const dt = new DataTransfer(); dt.setData('text/plain', 'West\\t300\\r\\n'); ${cell(2, 0)}.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true })); return true })()`)
  const pasted = await waitFor(`${cell(2, 0)}?.value === 'West' && ${cell(2, 1)}?.value === '300'`, 5000)
  check('pasted tab-separated text fills a new row', pasted, await evaluate(`[...document.querySelectorAll('input[data-row]')].map((i) => i.value).join('|')`))
  const types = await evaluate(`[...document.querySelectorAll('th.column select')].map((s) => s.selectedOptions[0]?.textContent)`)
  check('the types are detected from the values', types.join() === 'Auto: Text,Auto: Whole number', types.join())

  // A taken name is refused; Goals is free.
  await evaluate(`(() => { const i = document.querySelector('#enter-data-name'); i.focus(); i.select(); return true })()`)
  await type('Orders')
  await load()
  const taken = await waitFor(`${dialogError}.includes('Orders') && ${dialogError}`, 5000)
  check('a name taken by another table is refused', taken, await evaluate(dialogError))
  check('nothing was created', !(await evaluate(title)).includes('*'))
  await evaluate(`(() => { const i = document.querySelector('#enter-data-name'); i.focus(); i.select(); return true })()`)
  await type('Goals')
  await load()
  check('Load closes the dialog and marks the title', await waitFor(`!${anyDialog} && ${title}.includes('*')`, 30000), await evaluate(dialogError))
  check('the new table is selected in the Data pane', await waitFor(`${selectedTable} === 'Goals'`, 10000), await evaluate(selectedTable))
  check('QAT Undo names the creation', (await evaluate(qatUndo)).includes("Create table 'Goals'"), await evaluate(qatUndo))

  await viewData('Goals')
  const three = await waitFor(`${rowCount} === '3 rows' && ${gridText}.includes('West')`, 30000)
  check('the Table view shows its 3 rows', three, `${await evaluate(rowCount)} / ${(await evaluate(gridText)).slice(0, 120)}`)

  // Edit data: the same dialog with the content; a new row; Load replaces it.
  check('the Goals context menu has Edit data', await contextMenu(tableRow('Goals'), 'Edit data'))
  check('Edit data is enabled', await evaluate(`${menuItem('Edit data')}.disabled === false`))
  await evaluate(`${menuItem('Edit data')}.click(), true`)
  check('the dialog opens on the table', await waitFor(`!!${dialog('Edit data: Goals')}`, 10000))
  const content = await evaluate(`({ name: document.querySelector('#enter-data-name')?.value, disabled: document.querySelector('#enter-data-name')?.disabled, headers: [...document.querySelectorAll('th.column button.header')].map((b) => b.textContent).join(), cells: [...document.querySelectorAll('input[data-row]')].map((i) => i.value).join('|'), types: [...document.querySelectorAll('th.column select')].map((s) => s.value).join() })`)
  check(
    'it holds the names, chosen types and cells',
    content.name === 'Goals' && content.disabled && content.headers === 'Region,Goal' && content.cells === 'North|1200|South|800|West|300' && content.types === 'text,wholeNumber',
    JSON.stringify(content),
  )
  await evaluate(`document.querySelector('button[aria-label="Add a row"]').click(), true`)
  check('* adds a row and focuses it', await waitFor(`document.activeElement === ${cell(3, 0)}`, 5000))
  await type('East')
  await tabKey()
  await type('500')
  await load()
  check('Load replaces the content', await waitFor(`!${anyDialog} && ${qatUndo}.includes("Goals") && !${qatUndo}.includes('Create table')`, 30000), `${await evaluate(dialogError)} / ${await evaluate(qatUndo)}`)
  check('the Table view shows 4 rows', await waitFor(`${rowCount} === '4 rows' && ${gridText}.includes('East')`, 30000), await evaluate(rowCount))

  await evaluate(`${qat('Undo')}.click(), true`)
  check('Undo goes back to 3 rows', await waitFor(`${rowCount} === '3 rows'`, 30000), await evaluate(rowCount))
  await evaluate(`${qat('Redo')}.click(), true`)
  check('Redo has the 4 rows again', await waitFor(`${rowCount} === '4 rows'`, 30000), await evaluate(rowCount))

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const saved = existsSync(goalsFile) ? readFileSync(goalsFile, 'utf8') : ''
  check('Goals.tmdl has the Enter-data M', saved.includes('Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText(') && saved.includes('Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [Region = _t, Goal = _t])'))
  check('and its Changed Type step', saved.includes('#"Changed Type" = Table.TransformColumnTypes(Source,{{"Region", type text}, {"Goal", Int64.Type}})'))
  check('an import partition named after the table', /\n\tpartition '?Goals-[0-9a-f-]{36}'? = m\r?\n\t\tmode: import\r?\n/.test(saved))

  // The app started again on the saved project evaluates the M.
  session.close()
  await sleep(1500)
  session = await launch(PORT, undefined, { keep: true })
  const again = session
  check('the saved project opens again', await again.waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  await again.waitFor(`!!${tableRow('Goals')}`, 30000)
  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await again.evaluate(`${tab('Home')}?.click(), true`)
  await again.waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await again.waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Refresh runs the queries', refreshed, (await again.evaluate(message)) || 'no message')
  await again.evaluate(`(() => { const r = ${tableRow('Goals')}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
  await again.waitFor(`!!${menuItem('View data')}`, 5000)
  await again.evaluate(`${menuItem('View data')}.click(), true`)
  const reopened = await again.waitFor(`${rowCount} === '4 rows' && ${gridText}.includes('East')`, 30000)
  check('the reopened table has the 4 rows from its M', reopened, `${await again.evaluate(rowCount)} / ${(await again.evaluate(gridText)).slice(0, 120)}`)
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
