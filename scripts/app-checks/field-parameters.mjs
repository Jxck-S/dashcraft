// M11.2 field parameters check of the desktop app (Windows, WebView2): Modeling → New parameter →
// Fields opens the Parameters dialog; searching and Add pick Total Sales and Units Sold, Alt+Down
// reorders them from the keyboard and a display name is renamed; Create adds the field parameter
// (one undo step, selected); New parameter → Edit fields reopens it with its fields in order and
// Remove drops one; undo and redo follow, and Ctrl+S writes the parameter's table file in Power BI
// Desktop's shape while Orders.tmdl stays as it was.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/field-parameters.mjs [path/to/dashcraft-app.exe]
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { ALT, CTRL, js, launch, reporter, root, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const dialog = `document.querySelector('[role="dialog"][aria-label="Parameters"]')`
const dialogError = `(document.querySelector('[role="dialog"] .error')?.textContent ?? '')`
const displayNames = `[...document.querySelectorAll('[role="dialog"] ol.selected input')].map((i) => i.value)`

let session
try {
  session = await launch(9356)
  const { evaluate, waitFor, key, copy } = session
  const tables = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'tables')
  const fixture = (name) => readFileSync(join(root, 'reference', 'examples', 'acme-outfitters', 'AcmeOutfitters.SemanticModel', 'definition', 'tables', name), 'utf8')

  const clickMenu = (label) => evaluate(`(() => { const b = ${menuItem(label)}; if (!b || b.disabled) return false; b.click(); return true })()`)
  const ribbonMenu = async (group, button, item) => {
    await evaluate(`${tab('Modeling')}?.click(), true`)
    if (!(await waitFor(`!!document.querySelector('.ribbon [data-group=${js(group)}]')`, 5000))) return false
    if (await evaluate(`!!${ribbonButton(button)}`)) {
      if (!(await evaluate(`(() => { const b = ${ribbonButton(button)}; if (b.disabled) return false; b.click(); return true })()`))) return false
    } else await evaluate(`document.querySelector('.ribbon [data-group=${js(group)}][data-compact="true"] button')?.click(), true`)
    if (!(await waitFor(`!!${menuItem(item)}`, 5000))) return false
    return clickMenu(item)
  }
  const input = (selector, value) =>
    evaluate(`(() => { const i = ${selector}; i.focus(); i.value = ${js(value)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true })()`)
  const dialogButton = (label) =>
    evaluate(`(() => { const b = [...document.querySelectorAll('[role="dialog"] button')].find((x) => x.textContent.trim() === ${js(label)} || x.getAttribute('aria-label') === ${js(label)}); if (!b || b.disabled) return false; b.click(); return true })()`)
  const pick = async (search, key) => {
    await input(`document.querySelector('#fp-search')`, search)
    await waitFor(`!!document.querySelector(${js(`#fp-fields option[value="${key}"]`)})`, 5000)
    await evaluate(`(() => { const s = document.querySelector('#fp-fields'); for (const o of s.options) o.selected = o.value === ${js(key)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
    return dialogButton('Add')
  }
  const undoKey = async (k, code, keyCode) => {
    await evaluate(`document.activeElement?.blur(), true`)
    await key(k, code, keyCode, CTRL)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  check('Modeling → New parameter → Fields', await ribbonMenu('parameters', 'New parameter', 'Fields'))
  check('the Parameters dialog opens', await waitFor(`!!${dialog}`, 5000))
  check('… named Parameter by default', (await evaluate(`document.querySelector('#fp-name').value`)) === 'Parameter')
  await input(`document.querySelector('#fp-name')`, 'Sales Metric')
  check('Add picks Total Sales', await pick('Total Sales', 'Orders[Total Sales]'))
  check('Add picks Units Sold', await pick('Units Sold', 'Orders[Units Sold]'))
  check('the fields are listed in order', await waitFor(`${displayNames}.join('|') === 'Total Sales|Units Sold'`, 5000), JSON.stringify(await evaluate(displayNames)))
  check('a listed field cannot be added again', await evaluate(`document.querySelector('#fp-fields option[value="Orders[Units Sold]"]').disabled`))
  await evaluate(`document.querySelector('#fp-name-0').focus(), true`)
  await key('ArrowDown', 'ArrowDown', 40, ALT)
  check('Alt+Down moves a field down', await waitFor(`${displayNames}.join('|') === 'Units Sold|Total Sales'`, 5000), JSON.stringify(await evaluate(displayNames)))
  await input(`document.querySelector('#fp-name-0')`, 'Total Sales')
  await dialogButton('Create')
  check('a repeated display name is refused', await waitFor(`${dialogError}.includes('Two fields')`, 5000), await evaluate(dialogError))
  await input(`document.querySelector('#fp-name-0')`, 'Units')
  await dialogButton('Create')
  check('Create closes the dialog', await waitFor(`!${dialog}`, 30000), await evaluate(dialogError))
  check('the status bar names it', await waitFor(`${message}.includes("New field parameter 'Sales Metric'")`, 10000), await evaluate(message))
  check('QAT Undo names it', (await evaluate(qatUndo)).includes('New field parameter'), await evaluate(qatUndo))

  // Edit fields reopens the selected parameter; Remove drops Total Sales.
  check('New parameter → Edit fields of the selected parameter', await ribbonMenu('parameters', 'New parameter', "Edit fields of 'Sales Metric'"))
  check('it lists the fields in order', await waitFor(`!!${dialog} && ${displayNames}.join('|') === 'Units|Total Sales'`, 10000), JSON.stringify(await evaluate(displayNames)))
  check('the name is read-only', await evaluate(`document.querySelector('#fp-name').readOnly`))
  check('Remove drops a field', (await dialogButton('Remove Total Sales')) && (await waitFor(`${displayNames}.join('|') === 'Units'`, 5000)))
  await dialogButton('OK')
  check('OK applies the edit', await waitFor(`!${dialog} && ${qatUndo}.includes('Edit field parameter')`, 30000), await evaluate(qatUndo))
  await undoKey('z', 'KeyZ', 90)
  check('Ctrl+Z undoes the edit', await waitFor(`${qatUndo}.includes('New field parameter')`, 10000), await evaluate(qatUndo))
  await undoKey('y', 'KeyY', 89)
  check('Ctrl+Y redoes it', await waitFor(`${qatUndo}.includes('Edit field parameter')`, 10000), await evaluate(qatUndo))

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const file = join(tables, 'Sales Metric.tmdl')
  const saved = existsSync(file) ? readFileSync(file, 'utf8').replaceAll('\r\n', '\n') : ''
  check('the parameter is saved as a calculated table of NAMEOF rows', saved.includes(`("Units", NAMEOF('Orders'[Units Sold]), 0)`) && !saved.includes('Total Sales') && saved.includes('= calculated'), saved.slice(0, 300))
  check('with its hidden fields column and ParameterMetadata', saved.includes("column 'Sales Metric Fields'") && saved.includes('extendedProperty ParameterMetadata =') && /relatedColumnDetails\n\t+groupByColumn: 'Sales Metric Fields'\n/.test(saved))
  check('Orders.tmdl is unchanged', readFileSync(join(tables, 'Orders.tmdl'), 'utf8') === fixture('Orders.tmdl'))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
