// M10.2 Mark as date table check of the desktop app (Windows, WebView2): after a refresh, the Data
// pane's Date menu shows Date as the date table, Date table settings validates its date column
// ("Validated successfully", 731 dates) and refuses a column with repeated dates, OK with the
// toggle off unmarks it (one undo step), Table tools → Calendars → Mark as date table marks it
// again, Orders' date columns fail validation (blanks, repeated dates) and a calculation group
// refuses it, undo and redo follow, and Ctrl+S saves Date.tmdl as it was (`dataCategory: Time`,
// `isKey` on Date).
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/date-table.mjs [path/to/dashcraft-app.exe]
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, root, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const tableRow = (name) => `[...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === ${js(name)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const dialog = `document.querySelector('[role="dialog"][aria-label="Mark as date table"]')`
const toggle = `${dialog}?.querySelector('input[role="switch"]')`
const column = `${dialog}?.querySelector('#date-table-column')`
const result = `(${dialog}?.querySelector('.result')?.textContent.trim() ?? '')`
const button = (label) => `[...(${dialog}?.querySelectorAll('footer button') ?? [])].find((b) => b.textContent.trim() === ${js(label)})`

let session
try {
  session = await launch(9346)
  const { copy, evaluate, waitFor, key } = session
  const tmdl = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'tables', 'Date.tmdl')
  const original = readFileSync(join(root, 'reference', 'examples', 'acme-outfitters', 'AcmeOutfitters.SemanticModel', 'definition', 'tables', 'Date.tmdl'), 'utf8')

  /** The table's Data pane menu: the date table entries' state, or `null`. */
  const dateMenu = async (table) => {
    await evaluate(`(() => { const r = ${tableRow(table)}; const b = r.getBoundingClientRect(); r.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + 20, clientY: b.top + 5 })); return true })()`)
    if (!(await waitFor(`!!${menuItem('Mark as date table')}`, 5000))) return null
    return evaluate(`(() => {
      const mark = ${menuItem('Mark as date table')}, settings = ${menuItem('Date table settings')}
      return { checked: !!mark.querySelector('.check svg'), enabled: !mark.disabled, title: mark.title, settings: !settings.disabled }
    })()`)
  }
  const choose = (label) => evaluate(`${menuItem(label)}.click(), true`)
  const pick = async (name) => {
    await evaluate(`(() => { const s = ${column}; s.value = ${js(name)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
    return waitFor(`!${dialog}.getAttribute('aria-busy')?.includes('true') && ${column}.value === ${js(name)} && ${result} && !${result}.startsWith('Validating') && ${result}`, 30000)
  }
  const okEnabled = () => evaluate(`${button('OK')}?.disabled === false`)

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  await waitFor(`!!${tableRow('Date')}`)

  // A PBIP without a data cache opens empty: refresh first so the dates can be validated.
  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await evaluate(`${tab('Home')}?.click(), true`)
  await waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Home → Refresh loads the data', refreshed, (await evaluate(message)) || 'no message')

  let menu = await dateMenu('Date')
  check('the Date menu shows it as the date table', menu?.checked && menu.enabled && menu.settings, JSON.stringify(menu))
  await choose('Date table settings')
  check('Date table settings opens the dialog', await waitFor(`!!${dialog}`, 5000))
  check('the toggle is on with Date chosen', await evaluate(`${toggle}.checked && ${column}.value === 'Date'`))
  const valid = await waitFor(`${result}.includes('Validated successfully') && ${result}`, 30000)
  check('Date validates', valid?.includes('731 dates from 2024-01-01 to 2025-12-31'), valid ?? (await evaluate(result)))

  const repeated = await pick('Month Start')
  check('a column with repeated dates fails validation', /duplicate|repeated|more than once/i.test(repeated ?? '') && repeated.includes('2024-01-01'), repeated)
  check('OK is disabled for it', !(await okEnabled()))
  check('Date validates again', (await pick('Date'))?.includes('Validated successfully'))

  await evaluate(`${toggle}.click(), true`)
  check('the toggle turns off', await waitFor(`${toggle}.checked === false && !${column}`, 5000))
  check('OK is enabled to unmark', await okEnabled())
  await evaluate(`${button('OK')}.click(), true`)
  check('OK closes the dialog', await waitFor(`!${dialog}`, 15000))
  check('unmarking marks the title', await waitFor(`${title}.includes('*')`, 10000))
  check('the status bar names it', await waitFor(`${message}.includes("Unmark 'Date'")`, 5000), await evaluate(message))
  check('QAT Undo names it', (await evaluate(qatUndo)).includes('Unmark as date table'), await evaluate(qatUndo))
  await key('Escape', 'Escape', 27)
  menu = await dateMenu('Date')
  check('Date is no longer the date table', menu && !menu.checked && menu.enabled && !menu.settings, JSON.stringify(menu))
  await key('Escape', 'Escape', 27)

  // Table tools → Calendars → Mark as date table.
  await evaluate(`${tableRow('Date')}.querySelector('.label').click(), true`)
  check('selecting Date shows Table tools', await waitFor(`!!${tab('Table tools')}`, 5000))
  await evaluate(`${tab('Table tools')}.click(), true`)
  check('Table tools → Mark as date table is enabled', await waitFor(`${ribbonButton('Mark as date table')}?.disabled === false`, 5000))
  await evaluate(`${ribbonButton('Mark as date table')}.click(), true`)
  check('its dropdown has Date table settings, disabled', await waitFor(`${menuItem('Date table settings')}?.disabled === true`, 5000))
  await choose('Mark as date table')
  check('Mark as date table opens the dialog', await waitFor(`!!${dialog}`, 5000))
  check('Date is chosen and validates', await waitFor(`${column}?.value === 'Date' && ${result}.includes('Validated successfully')`, 30000), await evaluate(result))
  await evaluate(`${button('OK')}.click(), true`)
  check('OK marks it', await waitFor(`!${dialog}`, 15000))
  check('QAT Undo names the marking', (await evaluate(qatUndo)).includes('Mark as date table'), await evaluate(qatUndo))
  menu = await dateMenu('Date')
  check('Date is the date table again', menu?.checked && menu.settings, JSON.stringify(menu))
  await key('Escape', 'Escape', 27)

  // Tables that fail: Orders' date columns, a calculation group.
  menu = await dateMenu('Orders')
  check('Orders can open the dialog', menu?.enabled && !menu.checked, JSON.stringify(menu))
  await choose('Mark as date table')
  check('the dialog opens for Orders', await waitFor(`!!${dialog}`, 5000))
  const blanks = await pick('Ship Date')
  check('Orders[Ship Date] fails: blanks', /blank/i.test(blanks ?? ''), blanks)
  check('OK is disabled for blanks', !(await okEnabled()))
  const orders = await pick('Order Date')
  check('Orders[Order Date] fails: repeated dates', /duplicate|repeated|more than once/i.test(orders ?? ''), orders)
  await evaluate(`${button('Cancel')}.click(), true`)
  check('Cancel closes the dialog', await waitFor(`!${dialog}`, 5000))
  menu = await dateMenu('Orders')
  check('Orders is still not a date table', menu && !menu.checked, JSON.stringify(menu))
  await key('Escape', 'Escape', 27)
  menu = await dateMenu('Time Calc')
  check('a calculation group refuses it', menu && !menu.enabled && menu.title.includes('calculation group'), JSON.stringify(menu))
  await key('Escape', 'Escape', 27)

  // Undo the marking, redo it.
  await evaluate(`document.activeElement?.blur(), true`)
  await key('z', 'KeyZ', 90, CTRL)
  check('Ctrl+Z undoes the marking', await waitFor(`${qatUndo}.includes('Unmark as date table')`, 10000), await evaluate(qatUndo))
  menu = await dateMenu('Date')
  check('after undo Date is not the date table', menu && !menu.checked, JSON.stringify(menu))
  await key('Escape', 'Escape', 27)
  await evaluate(`document.activeElement?.blur(), true`)
  await key('y', 'KeyY', 89, CTRL)
  check('Ctrl+Y redoes it', await waitFor(`${qatUndo}.includes('Mark as date table') && !${qatUndo}.includes('Unmark')`, 10000), await evaluate(qatUndo))
  menu = await dateMenu('Date')
  check('after redo Date is the date table', menu?.checked, JSON.stringify(menu))
  await key('Escape', 'Escape', 27)

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const saved = readFileSync(tmdl, 'utf8')
  check('Date.tmdl has dataCategory: Time', /\n\tdataCategory: Time\r?\n/.test(saved))
  check('Date[Date] is its key', /\n\tcolumn Date\r?\n(\t\t.*\r?\n)*?\t\tisKey\r?\n/.test(saved))
  check('Date.tmdl is saved as it was', saved === original, `${saved.length} vs ${original.length} bytes`)
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
