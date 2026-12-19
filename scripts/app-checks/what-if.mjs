// M11.3 numeric range (what-if) parameters check of the desktop app (Windows, WebView2): after a
// refresh, in the Report view, Modeling → New parameter → Numeric range opens the Parameters dialog with Desktop's
// defaults; an increment of 0 is refused; Create adds the Discount table, its measure and a single
// value slider on the page (one undo step); the slider starts at the default, the arrow keys move
// it by the increment and its box takes a typed value; undo and redo follow, and Ctrl+S writes the
// GENERATESERIES table and the slicer visual while Orders.tmdl stays as it was.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/what-if.mjs [path/to/dashcraft-app.exe]
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, root, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const dialog = `document.querySelector('[role="dialog"][aria-label="Parameters"]')`
const dialogError = `(document.querySelector('[role="dialog"] .error')?.textContent ?? '')`
const slider = `document.querySelector('.range-handle[role="slider"][aria-label="Value"]')`
const sliderValue = `(${slider}?.getAttribute('aria-valuenow') ?? '')`
const box = `document.querySelector('input.range-box[aria-label="Value"]')`

const files = (dir) =>
  existsSync(dir) ? readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(join(dir, e.name)) : [join(dir, e.name)])) : []

let session
try {
  session = await launch(9359)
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
    evaluate(`(() => { const b = [...document.querySelectorAll('[role="dialog"] button')].find((x) => x.textContent.trim() === ${js(label)}); if (!b || b.disabled) return false; b.click(); return true })()`)
  const undoKey = async (k, code, keyCode) => {
    await evaluate(`document.activeElement?.blur(), true`)
    await key(k, code, keyCode, CTRL)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  check('the report page renders', await waitFor(`!!document.querySelector('[aria-label*=" › "]')`, 30000))
  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Home → Refresh loads the data (blob map)', refreshed, (await evaluate(message)) || 'no message')
  check('Modeling → New parameter → Numeric range', await ribbonMenu('parameters', 'New parameter', 'Numeric range'))
  check('the Parameters dialog opens', await waitFor(`!!${dialog} && !!document.querySelector('#wi-name')`, 5000))
  const defaults = await evaluate(`['#wi-name', '#wi-type', '#wi-min', '#wi-max', '#wi-inc', '#wi-default'].map((s) => document.querySelector(s).value).join('|')`)
  check("… with Desktop's defaults", defaults === 'Parameter|whole|0|20|1|', defaults)
  check('… and Add slicer to this page checked', await evaluate(`(() => { const c = document.querySelector('[role="dialog"] input[type="checkbox"]'); return c.checked && !c.disabled })()`))
  check('the focus starts in Name', await evaluate(`document.activeElement?.id === 'wi-name'`))
  await input(`document.querySelector('#wi-name')`, 'Discount')
  await input(`document.querySelector('#wi-max')`, '50')
  await input(`document.querySelector('#wi-inc')`, '0')
  await dialogButton('Create')
  check('an increment of 0 is refused', await waitFor(`${dialogError}.includes('greater than 0')`, 5000), await evaluate(dialogError))
  await input(`document.querySelector('#wi-inc')`, '5')
  await input(`document.querySelector('#wi-default')`, '10')
  check('the value count is announced', await waitFor(`document.querySelector('#wi-count')?.textContent.includes('11 values')`, 5000), await evaluate(`document.querySelector('#wi-count')?.textContent`))
  await dialogButton('Create')
  check('Create closes the dialog', await waitFor(`!${dialog}`, 30000), await evaluate(dialogError))
  check('the status bar names it', await waitFor(`${message}.includes("New what-if parameter 'Discount'")`, 10000), await evaluate(message))
  check('QAT Undo names it', (await evaluate(qatUndo)).includes("New what-if parameter 'Discount'"), await evaluate(qatUndo))
  check('a single value slider is on the page at the default', await waitFor(`${sliderValue} === '10'`, 20000), await evaluate(sliderValue))
  check('its box shows the value', (await evaluate(`${box}?.value`)) === '10', await evaluate(`${box}?.value`))

  await evaluate(`${slider}.focus(), true`)
  await key('ArrowRight', 'ArrowRight', 39)
  check('ArrowRight moves it by the increment', await waitFor(`${sliderValue} === '15'`, 10000), await evaluate(sliderValue))
  await evaluate(`(() => { const b = ${box}; b.focus(); b.value = '33'; b.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
  check('a typed value snaps to the series', await waitFor(`${sliderValue} === '35'`, 10000), await evaluate(sliderValue))

  await undoKey('z', 'KeyZ', 90)
  check('Ctrl+Z removes the parameter and its slider', await waitFor(`!${slider} && !${qatUndo}.includes('what-if')`, 10000), await evaluate(qatUndo))
  await undoKey('y', 'KeyY', 89)
  check('Ctrl+Y brings them back', await waitFor(`!!${slider} && ${qatUndo}.includes("New what-if parameter 'Discount'")`, 20000), await evaluate(qatUndo))

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const file = join(tables, 'Discount.tmdl')
  const saved = existsSync(file) ? readFileSync(file, 'utf8').replaceAll('\r\n', '\n') : ''
  check('the parameter is saved as a GENERATESERIES table', saved.includes('source = GENERATESERIES(0, 50, 5)') && saved.includes("measure 'Discount Value' = SELECTEDVALUE('Discount'[Discount], 10)"), saved.slice(0, 300))
  check('with ParameterMetadata on its column', saved.includes('extendedProperty ParameterMetadata ='))
  const visuals = files(copy).filter((f) => f.endsWith('visual.json')).map((f) => readFileSync(f, 'utf8'))
  check('the slider visual is saved', visuals.some((v) => v.includes('"slicer"') && v.includes('Discount') && v.includes("'Single'")))
  check('Orders.tmdl is unchanged', readFileSync(join(tables, 'Orders.tmdl'), 'utf8') === fixture('Orders.tmdl'))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
