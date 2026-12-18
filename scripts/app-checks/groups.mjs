// M10.8 groups and bins check of the desktop app (Windows, WebView2): a column's "New group" in
// the Data pane opens the Groups dialog; selected values become a list group and "Include Other
// group" puts the rest in Other; OK creates the group column (selected, one undo step) with its
// values in the Table view; the Table view's column menu "Edit groups" reopens the dialog with
// the groups, a new group is added and renamed, and OK redefines the column; undo and redo follow;
// Column tools → Data groups makes bins by size of a number column, the Data pane bins a date
// column by count; Ctrl+S writes the group columns as Power BI Desktop does (DAX expression,
// GroupingMetadata, relatedColumnDetails, GroupingDesignState), and the app started again on the
// saved project reads them back as groups and computes them on Refresh.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/groups.mjs [path/to/dashcraft-app.exe]
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const PORT = 9350
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const qat = (label) => `document.querySelector('.qat button[aria-label="${label}"]')`
const tableRow = (name) => `[...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === ${js(name)})`
const tableItem = (name) => `${tableRow(name)}?.parentElement`
const fieldRow = (table, name) => `[...${tableItem(table)}.querySelectorAll('.row')].find((r) => r.querySelector(':scope > .name, :scope > .label > .name, :scope > .label .name')?.textContent === ${js(name)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const columnMenuItem = (label) => `[...document.querySelectorAll('.column-menu [role="menuitem"]')].find((b) => b.textContent.trim() === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const dialog = `document.querySelector('[role="dialog"][aria-label="Groups"]')`
const anyDialog = `document.querySelector('[role="dialog"]')`
const dialogError = `(document.querySelector('[role="dialog"] .error')?.textContent ?? '')`
const options = (id) => `[...document.querySelectorAll(${js(`#${id} option`)})].map((o) => o.textContent.trim())`
const header = (column) => `[...document.querySelectorAll('.scroller .header .th')].find((h) => h.querySelector('.th-name')?.textContent === ${js(column)})`
/** The text of `column`'s cell in grid row `row` (1-based). */
const cellText = (column, row = 1) =>
  `(() => { const i = [...document.querySelectorAll('.scroller .header .th')].findIndex((h) => h.querySelector('.th-name')?.textContent === ${js(column)}); const r = document.querySelector('.scroller .row[aria-rowindex="${row}"]'); return i < 0 || !r ? null : (r.querySelectorAll('.td')[i]?.textContent.trim() ?? null) })()`

let session
try {
  session = await launch(PORT)
  const { evaluate, waitFor, key, type, copy } = session
  const productsFile = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'tables', 'Products.tmdl')

  const contextMenu = async (target, item) => {
    await key('Escape', 'Escape', 27)
    await evaluate(`(() => { const r = ${target}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
    return waitFor(`!!${menuItem(item)}`, 5000)
  }
  const clickMenu = (label) => evaluate(`(() => { const b = ${menuItem(label)}; if (!b || b.disabled) return false; b.click(); return true })()`)
  const expand = async (table) => {
    await waitFor(`!!${tableRow(table)}`)
    await evaluate(`(() => { const t = ${tableRow(table)}.querySelector('.twisty'); if (!t.classList.contains('open')) t.click(); return true })()`)
  }
  const refreshAll = async (s) => {
    const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
    await s.evaluate(`${tab('Home')}?.click(), true`)
    await s.waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
    return s.waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  }
  /** Selects the options of a multi-select list whose text is in `labels` (as a Ctrl+click would). */
  const pick = (id, labels) =>
    evaluate(`(() => { const s = document.querySelector(${js(`#${id}`)}); const want = ${js(labels)}; let n = 0; for (const o of s.options) { o.selected = want.includes(o.textContent.trim()); if (o.selected) n++ } s.dispatchEvent(new Event('change', { bubbles: true })); return n })()`)
  const choose = (selector, value) =>
    evaluate(`(() => { const s = document.querySelector(${js(selector)}); s.value = ${js(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return s.value === ${js(value)} })()`)
  const dialogButton = (label) => evaluate(`(() => { const b = [...document.querySelectorAll('[role="dialog"] button')].find((x) => x.textContent.trim() === ${js(label)}); if (!b || b.disabled) return false; b.click(); return true })()`)
  const fill = async (selector, value) => {
    await evaluate(`(() => { const i = document.querySelector(${js(selector)}); i.focus(); i.select(); return true })()`)
    await type(value)
  }
  const ok = () => dialogButton('OK')
  /** Sorts the Table view by `column` in `direction` (`ascending`/`descending`) with header clicks. */
  const sortBy = async (column, direction) => {
    for (let i = 0; i < 3; i++) {
      if ((await evaluate(`${header(column)}?.getAttribute('aria-sort')`)) === direction) return true
      await evaluate(`${header(column)}.click(), true`)
      await sleep(400)
    }
    return (await evaluate(`${header(column)}?.getAttribute('aria-sort')`)) === direction
  }
  const viewData = async (table) => {
    await contextMenu(tableRow(table), 'View data')
    await clickMenu('View data')
  }
  const ribbonMenu = async (group, button, item) => {
    if (!(await waitFor(`!!document.querySelector('.ribbon [data-group=${js(group)}]')`, 5000))) return false
    if (await evaluate(`!!${ribbonButton(button)}`)) {
      if (!(await evaluate(`(() => { const b = ${ribbonButton(button)}; if (b.disabled) return false; b.click(); return true })()`))) return false
    } else await evaluate(`document.querySelector('.ribbon [data-group=${js(group)}][data-compact="true"] button')?.click(), true`)
    if (!(await waitFor(`!!${menuItem(item)}`, 5000))) return false
    return clickMenu(item)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  check('Refresh loads the data', await refreshAll(session), (await evaluate(message)) || 'no message')
  await expand('Products')
  await waitFor(`!!${fieldRow('Products', 'Category')}`)

  // Data pane → Category → New group: a list group of Camping and Hiking, the rest in Other.
  check('a column menu has New group', await contextMenu(fieldRow('Products', 'Category'), 'New group'))
  check('New group is enabled', await clickMenu('New group'))
  check('the Groups dialog opens', await waitFor(`!!${dialog}`, 10000))
  const initial = await evaluate(`({ name: document.querySelector('#group-name')?.value, type: document.querySelector('#group-type')?.value, ungrouped: ${options('group-ungrouped')}, binDisabled: document.querySelector('#group-type option[value="bins"]')?.disabled })`)
  check(
    'it proposes "Category (groups)", a list of the 5 categories, no bins for text',
    initial.name === 'Category (groups)' && initial.type === 'list' && initial.ungrouped.join() === 'Apparel,Camping,Climbing,Hiking,Paddling' && initial.binDisabled === true,
    JSON.stringify(initial),
  )
  check('two values are selected', (await pick('group-ungrouped', ['Camping', 'Hiking'])) === 2)
  check('Group is enabled', await dialogButton('Group'))
  const grouped = await waitFor(`${options('group-members')}.join() === 'Camping & Hiking,Camping,Hiking' && ${options('group-ungrouped')}.join() === 'Apparel,Climbing,Paddling'`, 5000)
  check('Group makes "Camping & Hiking" of them', grouped, `${await evaluate(`${options('group-members')}.join()`)} / ${await evaluate(`${options('group-ungrouped')}.join()`)}`)
  await evaluate(`[...document.querySelectorAll('[role="dialog"] label.check')].find((l) => l.textContent.includes('Include Other group')).querySelector('input').click(), true`)
  check('Include Other group shows its name', await waitFor(`document.querySelector('input[aria-label="Other group name"]')?.value === 'Other'`, 5000))
  await ok()
  check('OK closes the dialog and marks the title', await waitFor(`!${anyDialog} && ${title}.includes('*')`, 30000), await evaluate(dialogError))
  check('QAT Undo names the new group', await waitFor(`${qatUndo}.includes("New group 'Category (groups)'")`, 5000), await evaluate(qatUndo))
  check('the group column is in the Data pane and selected', await waitFor(`!!${fieldRow('Products', 'Category (groups)')} && (document.querySelector('.leaf.selected .name')?.textContent ?? '') === 'Category (groups)'`, 10000))

  // The Table view computes it: sorted ascending the first row is "Camping & Hiking", descending "Other".
  await viewData('Products')
  check('the Table view shows the group column', await waitFor(`!!${header('Category (groups)')}`, 30000))
  check('sorted ascending', await sortBy('Category (groups)', 'ascending'))
  check('… the first value is "Camping & Hiking"', await waitFor(`${cellText('Category (groups)')} === 'Camping & Hiking'`, 15000), await evaluate(cellText('Category (groups)')))
  check('sorted descending', await sortBy('Category (groups)', 'descending'))
  const otherRow = await waitFor(`${cellText('Category (groups)')} === 'Other' && ['Apparel', 'Climbing', 'Paddling'].includes(${cellText('Category')})`, 15000)
  check('… the first value is "Other", of an ungrouped category', otherRow, `${await evaluate(cellText('Category (groups)'))} / ${await evaluate(cellText('Category'))}`)

  // Table view column menu → Edit groups: Climbing becomes its own group, renamed "Vertical".
  await evaluate(`(() => { const h = ${header('Category (groups)')}; const b = h.getBoundingClientRect(); h.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 10, clientY: b.bottom })); return true })()`)
  check('the column menu has Edit groups', await waitFor(`!!${columnMenuItem('Edit groups')}`, 5000), await evaluate(`[...document.querySelectorAll('.column-menu [role="menuitem"]')].map((b) => b.textContent.trim()).join(' | ')`))
  await evaluate(`${columnMenuItem('Edit groups')}.click(), true`)
  check('the dialog reopens on the group', await waitFor(`!!${dialog} && document.querySelector('#group-name')?.value === 'Category (groups)'`, 10000))
  const reopened = await evaluate(`({ members: ${options('group-members')}.join(), ungrouped: ${options('group-ungrouped')}.join(), other: document.querySelector('input[aria-label="Other group name"]')?.value })`)
  check('with its groups, ungrouped values and Other', reopened.members === 'Camping & Hiking,Camping,Hiking' && reopened.ungrouped === 'Apparel,Climbing,Paddling' && reopened.other === 'Other', JSON.stringify(reopened))
  await pick('group-ungrouped', ['Climbing'])
  await dialogButton('Group')
  check('Group makes a "Climbing" group', await waitFor(`${options('group-members')}.join() === 'Camping & Hiking,Camping,Hiking,Climbing,Climbing'`, 5000), await evaluate(`${options('group-members')}.join()`))
  await evaluate(`(() => { const s = document.querySelector('#group-members'); for (const o of s.options) o.selected = o.value === 'g:1'; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
  check('a selected group can be renamed', await waitFor(`document.querySelector('#group-rename')?.value === 'Climbing'`, 5000))
  await fill('#group-rename', 'Vertical')
  check('… to "Vertical"', await waitFor(`${options('group-members')}.join() === 'Camping & Hiking,Camping,Hiking,Vertical,Climbing'`, 5000), await evaluate(`${options('group-members')}.join()`))
  await ok()
  check('OK redefines the column', await waitFor(`!${anyDialog} && ${qatUndo}.includes("Edit group 'Category (groups)'")`, 30000), `${await evaluate(dialogError)} / ${await evaluate(qatUndo)}`)
  await sortBy('Category (groups)', 'descending')
  check('sorted descending the first value is "Vertical"', await waitFor(`${cellText('Category (groups)')} === 'Vertical' && ${cellText('Category')} === 'Climbing'`, 15000), await evaluate(cellText('Category (groups)')))
  await evaluate(`${qat('Undo')}.click(), true`)
  check('Undo goes back to "Other" first', await waitFor(`${cellText('Category (groups)')} === 'Other'`, 30000), await evaluate(cellText('Category (groups)')))
  await evaluate(`${qat('Redo')}.click(), true`)
  check('Redo has "Vertical" again', await waitFor(`${cellText('Category (groups)')} === 'Vertical'`, 30000), await evaluate(cellText('Category (groups)')))

  // Column tools → Data groups → New data group on List Price: bins of 100.
  const priceCell = `(() => { const i = [...document.querySelectorAll('.scroller .header .th')].findIndex((h) => h.querySelector('.th-name')?.textContent === 'List Price'); return document.querySelector('.scroller .row[aria-rowindex="1"]')?.querySelectorAll('.td')[i] })()`
  await evaluate(`${priceCell}.click(), true`)
  check('selecting a column shows Column tools', await waitFor(`!!${tab('Column tools')}`, 10000))
  await evaluate(`${tab('Column tools')}.click(), true`)
  check('Column tools → Data groups → New data group', await ribbonMenu('groups', 'Data groups', 'New data group'))
  check('the dialog opens on List Price', await waitFor(`!!${dialog} && !!document.querySelector('#group-name')`, 10000))
  const numberDefaults = await evaluate(`({ name: document.querySelector('#group-name')?.value, type: document.querySelector('#group-type')?.value, bin: document.querySelector('#bin-type')?.value, size: document.querySelector('#bin-size')?.value })`)
  check('a number column starts as "List Price (bins)" by a suggested size', numberDefaults.name === 'List Price (bins)' && numberDefaults.type === 'bins' && numberDefaults.bin === 'size' && Number(numberDefaults.size) > 0, JSON.stringify(numberDefaults))
  check('List switches the default name', (await choose('#group-type', 'list')) && (await waitFor(`document.querySelector('#group-name')?.value === 'List Price (groups)'`, 5000)))
  await choose('#group-type', 'bins')
  await fill('#bin-size', '100')
  await ok()
  check('OK creates the bin column', await waitFor(`!${anyDialog} && ${qatUndo}.includes("New group 'List Price (bins)'")`, 30000), `${await evaluate(dialogError)} / ${await evaluate(qatUndo)}`)
  check('the Table view shows it', await waitFor(`!!${header('List Price (bins)')}`, 30000))
  const bins = await waitFor(
    `(() => { const names = [...document.querySelectorAll('.scroller .header .th')].map((h) => h.querySelector('.th-name')?.textContent); const p = names.indexOf('List Price'); const b = names.indexOf('List Price (bins)'); const out = []; for (let r = 1; r <= 8; r++) { const row = document.querySelector('.scroller .row[aria-rowindex="' + r + '"]'); const tds = row?.querySelectorAll('.td'); if (!tds || p < 0 || b < 0 || !tds[b]?.textContent.trim()) return null; out.push([tds[p].textContent.trim(), tds[b].textContent.trim()]) } return out })()`,
    15000,
  )
  const num = (s) => Number(String(s).replace(/[^0-9.-]/g, ''))
  check('each price is in the bin of 100 below it', Array.isArray(bins) && bins.length === 8 && bins.every(([p, b]) => num(b) === Math.floor(num(p) / 100) * 100), JSON.stringify(bins))

  // Data pane → Launch Date → New group: 10 bins by count of a date column.
  await expand('Products')
  check('a date column menu has New group', await contextMenu(fieldRow('Products', 'Launch Date'), 'New group'))
  await clickMenu('New group')
  check('the dialog opens on Launch Date with bins', await waitFor(`!!${dialog} && document.querySelector('#group-name')?.value === 'Launch Date (bins)' && document.querySelector('#group-type')?.value === 'bins'`, 10000))
  const unit = await evaluate(`document.querySelector('select[aria-label="Bin size unit"]')?.value ?? ''`)
  check('a date column has a bin size unit', ['year', 'month', 'day', 'hour', 'minute', 'second'].includes(unit), unit)
  check('Bin by count of a date column', await choose('#bin-type', 'count'))
  check('… 10 bins by default', await waitFor(`document.querySelector('#bin-count')?.value === '10'`, 5000), await evaluate(`document.querySelector('#bin-count')?.value ?? ''`))
  await ok()
  check('OK creates the date bin column', await waitFor(`!${anyDialog} && ${qatUndo}.includes("New group 'Launch Date (bins)'")`, 30000), `${await evaluate(dialogError)} / ${await evaluate(qatUndo)}`)
  check('the Table view shows it with a date', await waitFor(`!!${header('Launch Date (bins)')} && /\\d/.test(${cellText('Launch Date (bins)')} ?? '')`, 30000), await evaluate(cellText('Launch Date (bins)')))

  // Ctrl+S writes the group columns as Desktop does.
  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const saved = readFileSync(productsFile, 'utf8').replaceAll('\r\n', '\n')
  check('Products.tmdl has the list group as a SWITCH', saved.includes("column 'Category (groups)' =") && saved.includes('SWITCH(') && saved.includes('"Vertical"'))
  check('… with relatedColumnDetails / groupByColumn: Category', /relatedColumnDetails\n\t+groupByColumn: Category\n/.test(saved))
  check('… and GroupingMetadata', (saved.match(/extendedProperty GroupingMetadata =/g) ?? []).length === 3, String((saved.match(/extendedProperty GroupingMetadata =/g) ?? []).length))
  check('the bins have a GroupingDesignState', saved.includes("column 'List Price (bins)' =") && (saved.match(/annotation GroupingDesignState =/g) ?? []).length === 2)

  // The app started again on the saved project reads the groups back and computes them.
  session.close()
  await sleep(1500)
  session = await launch(PORT, undefined, { keep: true })
  const again = session
  check('the saved project opens again', await again.waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  check('Refresh computes the group columns', await refreshAll(again), (await again.evaluate(message)) || 'no message')
  await again.waitFor(`!!${tableRow('Products')}`)
  await again.evaluate(`(() => { const t = ${tableRow('Products')}.querySelector('.twisty'); if (!t.classList.contains('open')) t.click(); return true })()`)
  await again.waitFor(`!!${fieldRow('Products', 'Category (groups)')}`, 10000)
  await again.evaluate(`(() => { const r = ${fieldRow('Products', 'Category (groups)')}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
  check('the reopened group column offers Edit groups', await again.waitFor(`!!${menuItem('Edit groups')}`, 5000))
  await again.evaluate(`${menuItem('Edit groups')}.click(), true`)
  const back = await again.waitFor(`!!${dialog} && ${options('group-members')}.join() === 'Camping & Hiking,Camping,Hiking,Vertical,Climbing' && ${options('group-members')}.join()`, 10000)
  check('… with its groups read back', back, await again.evaluate(`${options('group-members')}.join()`))
  await again.evaluate(`[...document.querySelectorAll('[role="dialog"] button')].find((x) => x.textContent.trim() === 'Cancel').click(), true`)
  check('Cancel closes the dialog unchanged', await again.waitFor(`!${anyDialog} && !${title}.includes('*')`, 5000))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
