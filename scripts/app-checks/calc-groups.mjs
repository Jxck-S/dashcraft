// M11.1 calculation groups check of the desktop app (Windows, WebView2): Modeling → Calculation
// group creates one (one undo step) and shows it in the Model view with its first item in the
// formula bar; the formula bar renames the item and sets its DAX as one undo step; the Properties
// pane sets the precedence (a duplicate is refused in place), adds, moves and deletes items and
// sets a selection expression; the Model explorer selects Time Calc's items into the formula bar;
// undo and redo follow, and Ctrl+S writes the new group's table file while Time Calc.tmdl and the
// other tables stay as they were.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/calc-groups.mjs [path/to/dashcraft-app.exe]
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, openProperties, reporter, root, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const bar = `document.querySelector('.formula-bar textarea')`
const barValue = `(${bar}?.value ?? null)`
const barError = `(document.querySelector('.formula-bar .error')?.textContent ?? '')`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const items = (group) => `[...(document.querySelector(${js(`ol[aria-label="Calculation items of ${group}"]`)})?.querySelectorAll('.item-row .item-name span') ?? [])].map((s) => s.textContent)`
const itemButton = (label) => `document.querySelector(${js(`button[aria-label="${label}"]`)})`
const newItem = `document.querySelector('.properties .new-item')`
const precedence = `document.querySelector('#prop-precedence')`
const precedenceError = `(document.querySelector('#prop-precedence-error')?.textContent ?? '')`
const section = (label) => `[...document.querySelectorAll('.explorer .section')].find((b) => b.querySelector('.name')?.textContent === ${js(label)})`
const explorerChild = (name) => `[...document.querySelectorAll('.explorer .item.child')].find((b) => b.querySelector('.name')?.textContent === ${js(name)})`

let session
try {
  session = await launch(9354)
  const { evaluate, waitFor, key, type, copy } = session
  const tables = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'tables')
  const fixture = (name) => readFileSync(join(root, 'reference', 'examples', 'acme-outfitters', 'AcmeOutfitters.SemanticModel', 'definition', 'tables', name), 'utf8')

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
  const setField = async (selector, text, modifiers = 0) => {
    await evaluate(`(() => { const f = ${selector}; f.focus(); f.select(); return true })()`)
    await type(text)
    await key('Enter', 'Enter', 13, modifiers)
  }
  const undoKey = async (k, code, keyCode) => {
    await evaluate(`document.activeElement?.blur(), true`)
    await key(k, code, keyCode, CTRL)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))

  // Modeling → Calculation group.
  await evaluate(`${tab('Modeling')}?.click(), true`)
  check('Modeling → Calculation group is enabled and clicked', await ribbonCommand('calculations', 'Calculation group'))
  check('the formula bar shows the first item', await waitFor(`${barValue} === 'Calculation item = SELECTEDMEASURE()'`, 30000), js(await evaluate(barValue)))
  check('the Model view is shown', await waitFor(`!!document.querySelector('.model-view')`, 5000))
  check('the status bar names it', (await evaluate(message)).includes("New calculation group 'Calculation group'"), await evaluate(message))
  check('QAT Undo names it', (await evaluate(qatUndo)).includes('New calculation group'), await evaluate(qatUndo))
  check('the title is marked', await waitFor(`${title}.includes('*')`, 5000))

  // The formula bar renames the item and sets its DAX.
  await replaceFormula('Doubled = SELECTEDMEASURE() * 2')
  check('Enter renames the item and sets its DAX', await waitFor(`${barValue} === 'Doubled = SELECTEDMEASURE() * 2'`, 15000), `${js(await evaluate(barValue))} ${await evaluate(barError)}`)
  check('QAT Undo names the item edit', await waitFor(`${qatUndo}.includes('Edit calculation item')`, 10000), await evaluate(qatUndo))

  // The Properties pane.
  check('the Properties pane opens', await openProperties(session))
  check('it lists the items', await waitFor(`${items('Calculation group')}.join('|') === 'Doubled'`, 10000), JSON.stringify(await evaluate(items('Calculation group'))))
  await setField(precedence, '10')
  check('a precedence Time Calc has is refused in place', await waitFor(`${precedenceError}.length > 0 && ${precedenceError}`, 10000), await evaluate(precedenceError))
  await key('Escape', 'Escape', 27)
  await setField(precedence, '25')
  check('a free precedence is set', await waitFor(`${qatUndo}.includes('Edit calculation group') && ${message}.includes('precedence')`, 10000), `${await evaluate(qatUndo)} / ${await evaluate(message)}`)
  await evaluate(`${newItem}.click(), true`)
  check('New calculation item adds one', await waitFor(`${items('Calculation group')}.join('|') === 'Doubled|Calculation item'`, 10000), JSON.stringify(await evaluate(items('Calculation group'))))
  check('and selects it in the formula bar', await waitFor(`${barValue} === 'Calculation item = SELECTEDMEASURE()'`, 5000), js(await evaluate(barValue)))
  await evaluate(`${itemButton('Move Calculation item up')}.click(), true`)
  check('Move up reorders the items', await waitFor(`${items('Calculation group')}.join('|') === 'Calculation item|Doubled'`, 10000), JSON.stringify(await evaluate(items('Calculation group'))))
  check('QAT Undo names the move', (await evaluate(qatUndo)).includes('Move calculation item'), await evaluate(qatUndo))
  await undoKey('z', 'KeyZ', 90)
  check('Ctrl+Z undoes the move', await waitFor(`${items('Calculation group')}.join('|') === 'Doubled|Calculation item'`, 10000), JSON.stringify(await evaluate(items('Calculation group'))))
  await undoKey('y', 'KeyY', 89)
  check('Ctrl+Y redoes it', await waitFor(`${items('Calculation group')}.join('|') === 'Calculation item|Doubled'`, 10000), JSON.stringify(await evaluate(items('Calculation group'))))
  await evaluate(`${itemButton('Delete Calculation item')}.click(), true`)
  check('Delete removes the item', await waitFor(`${items('Calculation group')}.join('|') === 'Doubled'`, 10000), JSON.stringify(await evaluate(items('Calculation group'))))
  await setField(`document.querySelector('#prop-no-selection')`, 'SELECTEDMEASURE()', CTRL)
  check('the no-selection expression is set', await waitFor(`${qatUndo}.includes('Edit calculation group') && ${message}.includes('no selection expression')`, 10000), `${await evaluate(qatUndo)} / ${await evaluate(message)}`)

  // The Model explorer selects Time Calc's items into the formula bar.
  await waitFor(`!!${section('Calculation groups')}`, 10000)
  await evaluate(`(() => { const s = ${section('Calculation groups')}; if (s.parentElement.getAttribute('aria-expanded') !== 'true') s.click(); return true })()`)
  await waitFor(`!!document.querySelector('.explorer button[aria-label="Expand Time Calc"], .explorer button[aria-label="Collapse Time Calc"]')`, 5000)
  await evaluate(`document.querySelector('.explorer button[aria-label="Expand Time Calc"]')?.click(), true`)
  check('Time Calc lists its items', await waitFor(`!!${explorerChild('YTD')} && !${explorerChild('YTD')}.disabled`, 5000))
  await evaluate(`${explorerChild('YTD')}.click(), true`)
  check('selecting YTD puts it in the formula bar', await waitFor(`${barValue}?.startsWith('YTD = CALCULATE(SELECTEDMEASURE()')`, 10000), js(await evaluate(barValue)))
  check('the explorer marks it selected', await evaluate(`${explorerChild('YTD')}.closest('[role="treeitem"]').getAttribute('aria-selected') === 'true'`))

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const file = join(tables, 'Calculation group.tmdl')
  const saved = existsSync(file) ? readFileSync(file, 'utf8') : ''
  check('the new group is saved as a table file', /\n\tcalculationGroup\r?\n\t\tprecedence: 25\r?\n/.test(saved), saved.slice(0, 200))
  check('with its item, the selection expression and the partition', saved.includes('calculationItem Doubled = SELECTEDMEASURE() * 2') && saved.includes('noSelectionExpression = SELECTEDMEASURE()') && saved.includes('= calculationGroup'))
  check('Time Calc.tmdl is unchanged', readFileSync(join(tables, 'Time Calc.tmdl'), 'utf8') === fixture('Time Calc.tmdl'))
  check('Orders.tmdl is unchanged', readFileSync(join(tables, 'Orders.tmdl'), 'utf8') === fixture('Orders.tmdl'))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
