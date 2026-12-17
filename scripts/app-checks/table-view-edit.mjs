// M10.10 Table view editing check of the desktop app (Windows, WebView2): the column header menu
// sorts, hides and unhides, renames (undone), refuses deleting a data column and asks before
// deleting a calculated one; Column tools sets a sort-by column; the status bar counts the rows a
// filter keeps; and changing a data column's type converts its loaded values (saved to TMDL,
// undone), while a value that does not convert refuses the change (M10.3).
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/table-view-edit.mjs [path/to/dashcraft-app.exe]
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const statusText = `(document.querySelector('.status-bar .text')?.textContent ?? '')`
const qatUndo = `document.querySelector('.qat button[aria-label="Undo"]')`
const tableRow = (name) => `[...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === ${js(name)})`
const header = (column) => `document.querySelector('.table-view .th[data-column=' + ${js(JSON.stringify(column))} + ']')`
const action = (name) => `document.querySelector('.column-menu [data-action="${name}"]')`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const ribbonSelect = (label) => `document.querySelector('.ribbon select[aria-label=' + ${js(JSON.stringify(label))} + ']')`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const dialogButton = (label) => `[...document.querySelectorAll('[role="dialog"] button')].find((b) => b.textContent.trim() === ${js(label)})`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
// The visible cells of a column, in row order.
const cells = (column) =>
  `(() => { const hs = [...document.querySelectorAll('.table-view .th')]; const i = hs.findIndex((h) => h.dataset.column === ${js(column)}); if (i < 0) return null; return [...document.querySelectorAll('.table-view .window .row')].map((r) => r.querySelectorAll('.td')[i]?.textContent.trim() ?? null) })()`

let session
try {
  session = await launch(9344)
  const { evaluate, waitFor, key, type, copy } = session
  const tmdl = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'tables', 'Stores.tmdl')
  const undo = async (label) => {
    const t = await evaluate(`${qatUndo}?.title ?? ''`)
    check(`QAT Undo names "${label}"`, t.includes(label), t)
    await evaluate(`${qatUndo}.click(), true`)
  }
  const openMenu = async (column) => {
    await evaluate(`(() => { document.querySelector('.column-menu') && window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); return true })()`)
    await waitFor(`!document.querySelector('.column-menu')`, 5000)
    await evaluate(`${header(column)}.querySelector('.menu-btn').click(), true`)
    return waitFor(`!!${action('sortAsc')}`, 5000)
  }
  const selectColumn = async (column) => {
    await waitFor(`${cells(column)}?.[0] != null`, 15000)
    const hs = await evaluate(`[...document.querySelectorAll('.table-view .th')].findIndex((h) => h.dataset.column === ${js(column)})`)
    await evaluate(`document.querySelector('.table-view .window .row').querySelectorAll('.td')[${hs}].click(), true`)
    await evaluate(`${tab('Column tools')}?.click(), true`)
    return waitFor(`!!${ribbonSelect('Data type')} && document.querySelector('.ribbon input[aria-label="Name"]')?.value === ${js(column)}`, 10000)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))

  // A PBIP without a data cache opens empty (as in Desktop): load the data first.
  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await evaluate(`${tab('Home')}?.click(), true`)
  await waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Home → Refresh loads the data', refreshed, (await evaluate(message)) || 'no message')

  await evaluate(`document.querySelector('.rail button[aria-label="Table view"]').click(), true`)
  await waitFor(`!!${tableRow('Stores')}`)
  await evaluate(`${tableRow('Stores')}.querySelector('.label').click(), true`)
  check('Table view shows Stores', await waitFor(`!!${header('Region')} && ${cells('Region')}?.[0] != null`, 15000))
  const plain = await waitFor(`/^Table: Stores \\([\\d,]+ rows?\\)/.test(${statusText}) && ${statusText}`, 10000)
  check('the status bar counts the rows', plain, await evaluate(statusText))
  const total = Number((plain || '').match(/\(([\d,]+) row/)?.[1]?.replaceAll(',', '') ?? NaN)

  // Header menu: sort.
  check('the header menu opens', await openMenu('Region'))
  await evaluate(`${action('sortDesc')}.click(), true`)
  check('Sort descending sorts the grid', await waitFor(`${header('Region')}.getAttribute('aria-sort') === 'descending'`, 5000))
  await sleep(500)
  const regions = await evaluate(cells('Region'))
  check('the rows are in descending order', Array.isArray(regions) && regions.length > 1 && regions.every((v, i) => i === 0 || regions[i - 1].localeCompare(v) >= 0), JSON.stringify(regions?.slice(0, 6)))
  await openMenu('Region')
  check('Clear sort is enabled on the sorted column', await evaluate(`${action('clearSort')}.disabled === false`))
  await evaluate(`${action('clearSort')}.click(), true`)
  check('Clear sort clears it', await waitFor(`${header('Region')}.getAttribute('aria-sort') === 'none'`, 5000))

  // Header menu: hide and unhide.
  await openMenu('Region')
  check('a shown column offers "Hide in report view"', (await evaluate(`${action('hide')}.textContent.trim()`)) === 'Hide in report view')
  await evaluate(`${action('hide')}.click(), true`)
  check('Hide marks the column hidden', await waitFor(`${header('Region')}?.classList.contains('hidden-col')`, 10000))
  check('the document is modified', (await evaluate(title)).includes('*'))
  await openMenu('Region')
  check('a hidden column offers Unhide', (await evaluate(`${action('hide')}.textContent.trim()`)) === 'Unhide')
  await evaluate(`${action('hide')}.click(), true`)
  check('Unhide shows it again', await waitFor(`${header('Region')} && !${header('Region')}.classList.contains('hidden-col')`, 10000))

  // Header menu: rename, then undo.
  await openMenu('Channel')
  await evaluate(`${action('rename')}.click(), true`)
  check('Rename opens an input with the focus', await waitFor(`document.activeElement?.classList.contains('rename-input') && document.activeElement.value === 'Channel'`, 5000))
  await type('Store Name')
  await key('Enter', 'Enter', 13)
  const taken = await waitFor(`document.querySelector('.rename-error')?.textContent || null`, 10000)
  check('a taken name is refused in place', taken?.includes('Store Name'), taken)
  await evaluate(`(() => { const i = document.querySelector('.rename-input'); i.focus(); i.select(); return true })()`)
  await type('Sales Channel')
  await key('Enter', 'Enter', 13)
  check('Enter renames the column', await waitFor(`!!${header('Sales Channel')} && !document.querySelector('.rename-input')`, 10000), await evaluate(message))
  await undo('Rename')
  check('Undo restores the name', await waitFor(`!!${header('Channel')} && !${header('Sales Channel')}`, 10000))

  // Header menu: delete.
  await openMenu('City')
  await evaluate(`${action('delete')}.click(), true`)
  const refused = await waitFor(`document.querySelector('.status-bar .message.error') && ${message}`, 10000)
  check('deleting a data column shows the refusal', refused && !(await evaluate(`!!document.querySelector('[role="dialog"]')`)), refused)
  await openMenu('Store Label')
  await evaluate(`${action('delete')}.click(), true`)
  const question = await waitFor(`document.querySelector('[role="dialog"] .body')?.textContent || null`, 10000)
  check('deleting a calculated column asks first', question?.includes("Delete the column 'Store Label' from 'Stores'?"), question)
  await evaluate(`${dialogButton('Cancel')}.click(), true`)
  check('Cancel keeps it', await waitFor(`!document.querySelector('[role="dialog"]') && !!${header('Store Label')}`, 5000))

  // Column tools: sort by column.
  check('Column tools shows Store Name', await selectColumn('Store Name'))
  check('Column tools → Sort by column is enabled', await waitFor(`${ribbonButton('Sort by column')}?.disabled === false`, 5000))
  await evaluate(`${ribbonButton('Sort by column')}.click(), true`)
  check('it lists the other columns', await waitFor(`!!${menuItem('Store ID')}`, 5000))
  await evaluate(`${menuItem('Store ID')}.click(), true`)
  const sorted = await waitFor(`${ribbonButton('Sort by column')}?.title.startsWith('Sorted by Store ID') && ${ribbonButton('Sort by column')}.title`, 10000)
  check('Store Name is sorted by Store ID', sorted, await evaluate(`${ribbonButton('Sort by column')}?.title`))
  await undo('sort by column')
  check('Undo removes the sort-by column', await waitFor(`!${ribbonButton('Sort by column')}?.title.startsWith('Sorted by')`, 10000))

  // Statistics of the filtered rows.
  await evaluate(`(() => { const i = document.querySelector('.table-view .filter-bar input'); i.focus(); i.value = ${js(`"Region" = 'West'`)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true })()`)
  await key('Enter', 'Enter', 13)
  // The counts change once the filtered rows arrive (never "n of n" while they load).
  const filtered = await waitFor(`(() => { const m = ${statusText}.match(/^Table: Stores \\(([\\d,]+) of ([\\d,]+) rows\\)/); return m && Number(m[1].replaceAll(',', '')) < Number(m[2].replaceAll(',', '')) && ${statusText} })()`, 10000)
  const [kept, of] = (filtered || '').match(/\(([\d,]+) of ([\d,]+) rows\)/)?.slice(1).map((n) => Number(n.replaceAll(',', ''))) ?? []
  check('the status bar counts the filtered rows of all rows', filtered && kept < of && of === total, filtered || (await evaluate(statusText)))
  await selectColumn('Region')
  const distinct = await waitFor(`${statusText}.includes('Column: Region (') && ${statusText}`, 10000)
  check('the distinct values are those of the filtered rows', distinct?.includes('Column: Region (1 distinct value)'), distinct)
  await openMenu('Region')
  check('Clear filter is enabled on a column the filter names', await evaluate(`${action('clearFilter')}.disabled === false`))
  await evaluate(`${action('clearFilter')}.click(), true`)
  check('Clear filter shows every row again', await waitFor(`${statusText}.startsWith(${js(plain.split('   ')[0])})`, 10000), await evaluate(statusText))

  // Data type conversion of a data column (M10.3).
  check('Column tools still shows Region', (await evaluate(`document.querySelector('.ribbon input[aria-label="Name"]')?.value`)) === 'Region')
  await evaluate(`(() => { const s = ${ribbonSelect('Data type')}; s.value = 'int64'; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
  const cannot = await waitFor(`${message}.includes('Cannot convert value') && ${message}`, 15000)
  check('text that is not a number refuses the change', cannot?.includes('of type Text to type'), cannot || (await evaluate(message)))
  check('Region stays Text', await waitFor(`${ribbonSelect('Data type')}?.value === 'string'`, 5000), await evaluate(`${ribbonSelect('Data type')}?.value`))

  check('Column tools shows Square Feet', await selectColumn('Square Feet'))
  const before = await evaluate(cells('Square Feet'))
  check('Square Feet is numeric', await evaluate(`${header('Square Feet')}.classList.contains('num')`))
  await evaluate(`(() => { const s = ${ribbonSelect('Data type')}; s.value = 'string'; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
  check('the type change converts the column to text', await waitFor(`${ribbonSelect('Data type')}?.value === 'string' && !${header('Square Feet')}.classList.contains('num')`, 15000), await evaluate(message))
  const after = await evaluate(cells('Square Feet'))
  check('its values are converted to text', Array.isArray(after) && after.length === before?.length && after.every((v, i) => v === before[i].replaceAll(',', '')), `${JSON.stringify(before?.slice(0, 3))} → ${JSON.stringify(after?.slice(0, 3))}`)

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const lines = readFileSync(tmdl, 'utf8').split(/\r?\n/)
  const start = lines.findIndex((l) => l === "\tcolumn 'Square Feet'")
  const body = []
  for (let i = start + 1; start >= 0 && i < lines.length && lines[i].startsWith('\t\t'); i++) body.push(lines[i])
  check('Stores.tmdl has the new data type', body.includes('\t\tdataType: string'), body.join(' | '))

  await undo("data type of column 'Square Feet'")
  check('Undo restores the number column', await waitFor(`${header('Square Feet')}?.classList.contains('num') && ${ribbonSelect('Data type')}?.value === 'int64'`, 15000), await evaluate(message))
  const restored = await evaluate(cells('Square Feet'))
  check('and its values', JSON.stringify(restored) === JSON.stringify(before), `${JSON.stringify(before?.slice(0, 3))} / ${JSON.stringify(restored?.slice(0, 3))}`)
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
