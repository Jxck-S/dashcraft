// M10.2 / M10.4 check of the desktop app (Windows, WebView2): New measure from the Data pane and
// the ribbon opens the formula bar on `Measure = ` (the next free name across the model), Enter
// creates it in its table (selected, one undo step), Esc drops it and a calculation group refuses
// it; New table creates a calculated table; the Properties pane's Home table moves a measure to
// another table (undo and redo follow), Measure tools shows the same list, and the save writes the
// measure into the other table's TMDL file.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/new-measure-table.mjs [path/to/dashcraft-app.exe]
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const bar = `document.querySelector('.formula-bar textarea')`
const barValue = `(${bar}?.value ?? null)`
const barError = `(document.querySelector('.formula-bar .error')?.textContent ?? '')`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const qat = (label) => `document.querySelector('.qat button[aria-label="${label}"]')`
const tableRow = (name) => `[...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === ${js(name)})`
const leaf = (name) => `[...document.querySelectorAll('.leaf')].find((b) => b.querySelector('.name')?.textContent === ${js(name)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const selectedLeaf = `(document.querySelector('.leaf.selected .name')?.textContent ?? '')`
const selectedTable = `(document.querySelector('.table-row.selected .name')?.textContent ?? '')`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const homeTable = `document.querySelector('#prop-home-table')`
const ribbonHomeTable = `document.querySelector('.ribbon select[aria-label="Home table"]')`
const parent = `(document.querySelector('.properties .parent')?.textContent ?? '')`

let session
try {
  session = await launch(9343)
  const { evaluate, waitFor, key, type, copy } = session
  const tables = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'tables')

  const open = (table) => evaluate(`(() => { const t = ${tableRow(table)}.querySelector('.twisty'); if (!t.classList.contains('open')) t.click(); return true })()`)
  const contextMenu = async (target, item) => {
    await evaluate(`(() => { const r = ${target}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
    return waitFor(`!!${menuItem(item)}`, 5000)
  }
  // A ribbon command of `group`: its button, or the item of the group's menu when the window is
  // too narrow for the group (compacted). Resolves whether it was enabled and clicked.
  const ribbonCommand = async (group, label) => {
    await waitFor(`!!document.querySelector('.ribbon [data-group=${js(group)}]')`, 5000)
    if (await evaluate(`!!${ribbonButton(label)}`)) return evaluate(`(() => { const b = ${ribbonButton(label)}; if (b.disabled) return false; b.click(); return true })()`)
    await evaluate(`document.querySelector('.ribbon [data-group=${js(group)}][data-compact="true"] button')?.click(), true`)
    if (!(await waitFor(`!!${menuItem(label)}`, 5000))) return false
    return evaluate(`(() => { const b = ${menuItem(label)}; if (b.disabled) return false; b.click(); return true })()`)
  }
  const replaceFormula = async (text) => {
    await evaluate(`(() => { const t = ${bar}; t.focus(); t.select(); return true })()`)
    await type(text)
    await key('Enter', 'Enter', 13)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  await waitFor(`!!${tableRow('Orders')}`)
  await open('Orders')

  // New measure from the Data pane: Orders, `Measure = `, focused; Enter creates it.
  check('the Orders context menu has New measure', await contextMenu(tableRow('Orders'), 'New measure'))
  await evaluate(`${menuItem('New measure')}.click(), true`)
  const opened = await waitFor(`${barValue}`)
  check('the formula bar opens on "Measure = "', opened === 'Measure = ', js(opened))
  check('the formula bar has the focus, caret at the end', await waitFor(`document.activeElement === ${bar} && ${bar}.selectionStart === ${bar}.value.length`, 5000))
  await key('Enter', 'Enter', 13)
  const empty = await waitFor(`${barError} || null`, 5000)
  check('an empty expression is refused in the bar', !!empty, empty)
  check('nothing was created', !(await evaluate(title)).includes('*'))

  await replaceFormula('Total Sales = 1')
  const taken = await waitFor(`${barError}.includes('Total Sales') && ${barError}`, 10000)
  check('a measure name taken in the model is refused', taken, taken ?? (await evaluate(barError)))

  await replaceFormula('Measure = SUM(Orders[Quantity])')
  check('Enter creates the measure and marks the title', await waitFor(`${title}.includes('*')`, 30000), await evaluate(barError))
  const created = await waitFor(`${barValue} === 'Measure = SUM(Orders[Quantity])' && ${selectedLeaf} === 'Measure'`, 15000)
  check('the new measure is selected with its formula', created, `${await evaluate(barValue)} / ${await evaluate(selectedLeaf)}`)
  check('QAT Undo names the creation', (await evaluate(qatUndo)).includes("Create measure 'Measure'"), await evaluate(qatUndo))

  // The measure's own menu: the next free name; Esc drops it.
  check('a measure context menu has New measure', await contextMenu(leaf('Measure'), 'New measure'))
  await evaluate(`${menuItem('New measure')}.click(), true`)
  const second = await waitFor(`${barValue} === 'Measure 2 = ' && ${barValue}`, 5000)
  check('the next new measure is "Measure 2"', second, js(await evaluate(barValue)))
  check('it goes to the home table of the measure', (await evaluate(selectedTable)) === 'Orders', await evaluate(selectedTable))
  await waitFor(`document.activeElement === ${bar}`, 5000)
  await key('Escape', 'Escape', 27)
  check('Esc drops the new measure', await waitFor(`${barValue} !== 'Measure 2 = '`, 5000))

  // Ribbon: Home → New measure (the selected table).
  await evaluate(`${tab('Home')}?.click(), true`)
  check('Home → New measure is enabled', await ribbonCommand('calculations', 'New measure'))
  check('Home → New measure opens "Measure 2 = "', await waitFor(`${barValue} === 'Measure 2 = '`, 5000), js(await evaluate(barValue)))
  await waitFor(`document.activeElement === ${bar}`, 5000)
  await key('Escape', 'Escape', 27)
  await waitFor(`${barValue} !== 'Measure 2 = '`, 5000)

  check('the calculation group context menu opens', await contextMenu(tableRow('Time Calc'), 'New measure'))
  const group = await evaluate(`(() => { const b = ${menuItem('New measure')}; return { disabled: b.disabled, title: b.title } })()`)
  check('a calculation group refuses New measure', group?.disabled && group.title.includes('calculation group'), group?.title)
  await key('Escape', 'Escape', 27)

  // New table needs data for its columns: refresh first (a PBIP without a cache opens empty).
  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await evaluate(`${tab('Home')}?.click(), true`)
  await waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Home → Refresh loads the data', refreshed, (await evaluate(message)) || 'no message')

  await evaluate(`${tab('Modeling')}?.click(), true`)
  check('Modeling → New table is enabled', await ribbonCommand('calculations', 'New table'))
  check('the formula bar opens on "Table = "', await waitFor(`${barValue} === 'Table = '`, 5000), js(await evaluate(barValue)))
  await waitFor(`document.activeElement === ${bar}`, 5000)
  await replaceFormula('Table = DISTINCT(Stores[Region])')
  const table = await waitFor(`${barValue} === 'Table = DISTINCT(Stores[Region])' && ${selectedTable} === 'Table'`, 30000)
  check('Enter creates the calculated table and selects it', table, `${await evaluate(barValue)} / ${await evaluate(selectedTable)} / ${await evaluate(barError)}`)
  check('QAT Undo names the table', (await evaluate(qatUndo)).includes("Create table 'Table'"), await evaluate(qatUndo))

  // Home table: the Properties pane moves the measure to Targets; undo and redo follow.
  check('the measure menu has Properties', await contextMenu(leaf('Measure'), 'Properties'))
  await evaluate(`${menuItem('Properties')}.click(), true`)
  check('the Properties pane shows the Home table list', await waitFor(`${homeTable}?.value === 'Orders'`, 10000), await evaluate(`${homeTable}?.value ?? 'missing'`))
  const choices = await evaluate(`[...${homeTable}.options].map((o) => o.value)`)
  check('the list has the tables but not the calculation group', choices.includes('Targets') && choices.includes('Table') && !choices.includes('Time Calc'), choices.join(', '))
  const choose = (select, value) => evaluate(`(() => { const s = ${select}; s.value = ${js(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
  const homeIs = (table) => waitFor(`${parent} === ${js(`in ${table}`)} && ${homeTable}?.value === ${js(table)}`, 15000)
  await choose(homeTable, 'Targets')
  check('the measure moves to Targets', await homeIs('Targets'), await evaluate(parent))
  check('QAT Undo names the move', await waitFor(`${qatUndo}.includes("Change the home table of measure 'Measure'")`, 5000), await evaluate(qatUndo))
  await evaluate(`${tab('Measure tools')}?.click(), true`)
  check('Measure tools → Home table shows Targets', await waitFor(`${ribbonHomeTable}?.value === 'Targets'`, 5000), await evaluate(`${ribbonHomeTable}?.value ?? 'missing'`))
  await evaluate(`${qat('Undo')}.click(), true`)
  check('Undo moves it back to Orders', await homeIs('Orders'), await evaluate(parent))
  check('the ribbon list follows', await waitFor(`${ribbonHomeTable}?.value === 'Orders'`, 5000), await evaluate(`${ribbonHomeTable}?.value ?? 'missing'`))
  await choose(ribbonHomeTable, 'Targets')
  check('Measure tools → Home table moves it to Targets', await homeIs('Targets'), await evaluate(parent))
  await evaluate(`${qat('Undo')}.click(), true`)
  await homeIs('Orders')
  await evaluate(`${qat('Redo')}.click(), true`)
  check('Redo moves it to Targets again', await homeIs('Targets'), await evaluate(parent))
  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const targets = readFileSync(join(tables, 'Targets.tmdl'), 'utf8')
  const orders = readFileSync(join(tables, 'Orders.tmdl'), 'utf8')
  check('Targets.tmdl has the moved measure', /\n\tmeasure Measure = SUM\(Orders\[Quantity\]\)\r?\n/.test(targets))
  check('Orders.tmdl no longer has it', !/\n\tmeasure Measure = /.test(orders))
  const tableFile = join(tables, 'Table.tmdl')
  check('Table.tmdl holds the calculated table', existsSync(tableFile) && readFileSync(tableFile, 'utf8').includes('DISTINCT(Stores[Region])'))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
