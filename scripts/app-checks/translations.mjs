// M11.7 translations check of the desktop app (Windows, WebView2): Modeling → Translations opens
// the Translations dialog (a DashCraft addition: Desktop has no translation editor) with Acme's
// de-DE culture and its captions; Add creates the culture pt-PT (one undo step), an invalid or duplicate language tag is refused in place, and
// the caption cell of a measure translates it (Enter commits; one undo step). View as the culture
// shows the caption in the Data pane (the name stays in the tooltip) and in the visuals; Stop
// viewing shows the names again. Ctrl+S writes cultures/pt-PT.tmdl; Delete removes the culture and
// Ctrl+Z brings it back.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/translations.mjs [path/to/dashcraft-app.exe]
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const dialog = (name) => `document.querySelector(${js(`[role="dialog"][aria-label="${name}"]`)})`
const TRANSLATIONS = dialog('Translations')
const cultures = `[...(${TRANSLATIONS}?.querySelectorAll('input[name="culture"]') ?? [])].map((r) => r.value)`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const status = `(${TRANSLATIONS}?.querySelector('.status')?.textContent ?? '')`
const alert = `(${TRANSLATIONS}?.querySelector('[role="alert"]')?.textContent ?? '')`
const newField = `document.querySelector('#culture-new')`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const button = (label) => `[...${TRANSLATIONS}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${js(label)})`
const cell = (label) => `${TRANSLATIONS}?.querySelector(${js(`input[aria-label="${label}"]`)})`
const CAPTION = "Caption of measure 'Orders'[Total Sales] in pt-PT"
const GERMAN = "Caption of measure 'Orders'[Total Sales] in de-DE"
const dataTable = (table) => `[...document.querySelectorAll('[role="tree"] > li')].find((li) => li.querySelector('.table-row .name')?.textContent === ${js(table)})`
const fields = (table) => `[...(${dataTable(table)}?.querySelectorAll('ul .name') ?? [])].map((n) => n.textContent)`
const canvasText = `[...document.querySelectorAll('.svg-layer svg text')].map((t) => t.textContent).join('|')`
const stopViewing = `[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Stop viewing')`

let session
try {
  session = await launch(9357)
  const { evaluate, waitFor, key, type, copy } = session
  const culturesDir = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'cultures')

  const ribbonCommand = async (group, label) => {
    await waitFor(`!!document.querySelector('.ribbon [data-group=${js(group)}]')`, 5000)
    if (await evaluate(`!!${ribbonButton(label)}`)) {
      await waitFor(`!${ribbonButton(label)}.disabled`, 15000)
      return evaluate(`(() => { const b = ${ribbonButton(label)}; if (b.disabled) return false; b.click(); return true })()`)
    }
    await evaluate(`document.querySelector('.ribbon [data-group=${js(group)}][data-compact="true"] button')?.click(), true`)
    if (!(await waitFor(`!!${menuItem(label)}`, 5000))) return false
    return evaluate(`(() => { const b = ${menuItem(label)}; if (b.disabled) return false; b.click(); return true })()`)
  }
  const click = (selector) => evaluate(`(() => { const b = ${selector}; if (!b || b.disabled) return false; b.click(); return true })()`)
  const fill = async (selector, text, enter = true) => {
    await evaluate(`(() => { const f = ${selector}; f.focus(); f.select(); return true })()`)
    await type(text)
    if (enter) await key('Enter', 'Enter', 13)
  }
  const openTranslations = async () => {
    await evaluate(`${tab('Modeling')}?.click(), true`)
    return (await ribbonCommand('security', 'Translations')) && (await waitFor(`!!${TRANSLATIONS}`, 5000))
  }
  const selectCulture = (name) => click(`${TRANSLATIONS}?.querySelector(${js(`input[name="culture"][value="${name}"]`)})`)
  const closeTranslations = async () => {
    await click(button('Close'))
    return waitFor(`!${TRANSLATIONS}`, 5000)
  }
  const expandOrders = async () => {
    await evaluate(`(() => { const li = ${dataTable('Orders')}; if (li && li.getAttribute('aria-expanded') !== 'true') li.querySelector('.twisty').click(); return true })()`)
    await sleep(300)
    await evaluate(`(() => { for (const li of ${dataTable('Orders')}?.querySelectorAll('ul li[aria-expanded="false"]') ?? []) li.querySelector('.twisty')?.click(); return true })()`)
    await sleep(300)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  check('the canvas shows Total Sales', await waitFor(`${canvasText}.includes('Total Sales')`, 30000), (await evaluate(canvasText)).slice(0, 300))
  check('Modeling → Translations opens the dialog', await openTranslations())
  check('Acme has its de-DE culture', await waitFor(`${cultures}.join('|') === 'de-DE'`, 5000), JSON.stringify(await evaluate(cultures)))
  check('with its captions', await waitFor(`${cell(GERMAN)}?.value === 'Gesamtumsatz'`, 5000), String(await evaluate(`${cell(GERMAN)}?.value`)))

  // An invalid tag is refused in place; Add creates pt-PT.
  await fill(newField, 'not a tag', false)
  check('an invalid language tag is refused in place', await waitFor(`!!document.querySelector('#culture-new-error')`, 5000))
  await evaluate(`(() => { const f = ${newField}; f.focus(); f.select(); return true })()`)
  await key('Backspace', 'Backspace', 8)
  await fill(newField, 'pt-PT')
  check('Add creates pt-PT', await waitFor(`${cultures}.join('|') === 'de-DE|pt-PT'`, 10000), `${JSON.stringify(await evaluate(cultures))} ${await evaluate(alert)}`)
  check('QAT Undo names it', await waitFor(`${qatUndo}.includes("New culture 'pt-PT'")`, 5000), await evaluate(qatUndo))
  check('the title is marked', await waitFor(`${title}.includes('*')`, 5000))
  await fill(newField, 'PT-pt', false)
  check('a duplicate culture is refused in place', await waitFor(`(document.querySelector('#culture-new-error')?.textContent ?? '').includes('already')`, 5000))
  await evaluate(`(() => { const f = ${newField}; f.focus(); f.select(); return true })()`)
  await key('Backspace', 'Backspace', 8)

  // The grid: translate a measure's caption.
  check('the grid lists the measure', await waitFor(`!!${cell(CAPTION)}`, 10000))
  check('the grid has a row header per object', await evaluate(`${TRANSLATIONS}.querySelectorAll('table.grid th[scope="row"]').length > 10`))
  await fill(cell(CAPTION), 'Vendas totais')
  check('Enter translates the caption', await waitFor(`${status}.includes('into pt-PT')`, 10000), `${await evaluate(status)} ${await evaluate(alert)}`)
  check('QAT Undo names the edit', await waitFor(`${qatUndo}.includes("Edit translation of")`, 5000), await evaluate(qatUndo))
  check('the culture counts the translation', await waitFor(`${cell(CAPTION)}.value === 'Vendas totais'`, 5000))
  check('the dialog closes', await closeTranslations())

  // View as the culture: captions in the Data pane and the visuals.
  await evaluate(`${tab('Modeling')}?.click(), true`)
  check('Modeling → View as opens', (await ribbonCommand('security', 'View as')) && (await waitFor(`!!${dialog('View as roles')}`, 5000)))
  check(
    'View as offers the culture',
    await evaluate(`(() => { const s = document.querySelector('#view-as-culture'); if (!s) return false; s.value = 'pt-PT'; s.dispatchEvent(new Event('change', { bubbles: true })); return s.value === 'pt-PT' })()`),
  )
  await click(`[...${dialog('View as roles')}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'OK')`)
  check('View as the culture applies', await waitFor(`!${dialog('View as roles')} && !!${stopViewing}`, 15000))
  check('the bar names the culture', await evaluate(`document.querySelector('.bar.view-as')?.textContent.includes("culture 'pt-PT'")`))
  await expandOrders()
  check('the Data pane shows the caption', await waitFor(`${fields('Orders')}.includes('Vendas totais') && !${fields('Orders')}.includes('Total Sales')`, 10000), JSON.stringify(await evaluate(fields('Orders'))))
  check(
    'with the name in the tooltip',
    await evaluate(`[...(${dataTable('Orders')}?.querySelectorAll('ul li') ?? [])].some((li) => (li.title ?? '').includes('Total Sales') || [...li.querySelectorAll('[title]')].some((e) => e.title.includes('Total Sales')))`),
  )
  check('the visuals show the caption', await waitFor(`${canvasText}.includes('Vendas totais')`, 15000), (await evaluate(canvasText)).slice(0, 300))
  await click(stopViewing)
  check('Stop viewing shows the names again', await waitFor(`!${stopViewing} && ${canvasText}.includes('Total Sales') && !${canvasText}.includes('Vendas totais')`, 15000))
  await expandOrders()
  check('and the Data pane names', await waitFor(`${fields('Orders')}.includes('Total Sales')`, 10000), JSON.stringify(await evaluate(fields('Orders'))))

  // Save, then delete and undo.
  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const file = join(culturesDir, 'pt-PT.tmdl')
  const saved = existsSync(file) ? readFileSync(file, 'utf8') : ''
  check('the culture is saved as a culture file', /^cultureInfo pt-PT\r?\n/.test(saved), saved.slice(0, 200))
  check('with the translated caption', saved.includes("measure 'Total Sales'") && saved.includes('Vendas totais'), saved)

  check('Translations opens again', await openTranslations())
  await selectCulture('pt-PT')
  check('pt-PT is selected', await waitFor(`${cultures}.join('|') === 'de-DE|pt-PT' && !!${cell(CAPTION)}`, 5000))
  await click(button('Delete'))
  check('Delete asks first', await waitFor(`!!${button('Delete culture')}`, 5000))
  await click(button('Delete culture'))
  check('Delete removes the culture', await waitFor(`${cultures}.join('|') === 'de-DE'`, 10000), JSON.stringify(await evaluate(cultures)))
  check('QAT Undo names the delete', await waitFor(`${qatUndo}.includes('Undo Delete culture')`, 5000), await evaluate(qatUndo))
  await closeTranslations()
  await evaluate(`document.activeElement?.blur(), true`)
  await key('z', 'KeyZ', 90, CTRL)
  await sleep(500)
  check(
    'Ctrl+Z brings it back with its caption',
    (await openTranslations()) &&
      (await waitFor(`${cultures}.includes('pt-PT')`, 10000)) &&
      (await selectCulture('pt-PT')) &&
      (await waitFor(`${cell(CAPTION)}?.value === 'Vendas totais'`, 10000)),
    JSON.stringify(await evaluate(cultures)),
  )
  await closeTranslations()
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
