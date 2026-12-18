// M10.3 / M10.4 check of the desktop app (Windows, WebView2): the Formatting controls of Measure
// tools and the Properties pane (Format list, currency, %, thousands separator, decimal places)
// write Desktop's format strings, each change one undo step; Format → Dynamic gives a measure a
// format string expression that the formula bar's Measure / Format list edits, and the report's
// card shows the dynamically formatted value (undo and redo follow); the KPI dialog sets and
// removes a KPI; the save writes them into Orders.tmdl and leaves the other files byte-identical.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/measure-props.mjs [path/to/dashcraft-app.exe]
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'
import { CTRL, js, launch, openProperties, reporter, root, selectTotalSales, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const bar = `document.querySelector('.formula-bar textarea')`
const barValue = `(${bar}?.value ?? null)`
const barError = `(document.querySelector('.formula-bar .error')?.textContent ?? '')`
const mode = `document.querySelector('.formula-bar select.mode')`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const qat = (label) => `document.querySelector('.qat button[aria-label="${label}"]')`
const leaf = (name) => `[...document.querySelectorAll('.leaf')].find((b) => b.querySelector('.name')?.textContent === ${js(name)})`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"], .menu [role="menuitemcheckbox"], .menu [role="menuitemradio"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const ribbonFormat = `document.querySelector('.ribbon select[aria-label="Format"]')`
const ribbonDecimals = `document.querySelector('.ribbon input[aria-label="Decimal places"]')`
const prop = (id) => `document.querySelector(${js(id)})`
const propValue = (id) => `(${prop(id)}?.value ?? null)`
const formatString = propValue('#prop-format-string')
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const svgText = `(document.querySelector('.svg-layer')?.textContent ?? '')`
const kpiDialog = '[role="dialog"][aria-label="KPI of Total Sales"]'
const footerButton = (text) => `[...document.querySelectorAll(${js(`${kpiDialog} footer button`)})].find((b) => b.textContent.trim() === ${js(text)})`

/** Every file under `dir`, by path relative to it. */
function files(dir, base = dir, out = new Map()) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) files(path, base, out)
    else out.set(relative(base, path).replaceAll('\\', '/'), readFileSync(path))
  }
  return out
}

let session
try {
  session = await launch(9353)
  const { evaluate, waitFor, key, type, copy } = session
  const choose = async (select, value) => {
    await waitFor(`[...(${select})?.options ?? []].some((o) => o.value === ${js(value)})`, 5000)
    return evaluate(`(() => { const s = ${select}; s.value = ${js(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true })()`)
  }
  const click = (expr) => evaluate(`(() => { const b = ${expr}; if (!b || b.disabled) return false; b.click(); return true })()`)
  // A ribbon command: its button, or the item of its group's menu when the group is compacted.
  const ribbonCommand = async (group, label) => {
    await waitFor(`!!document.querySelector('.ribbon [data-group=${js(group)}]')`, 5000)
    if (await evaluate(`!!${ribbonButton(label)}`)) return click(ribbonButton(label))
    await evaluate(`document.querySelector('.ribbon [data-group=${js(group)}][data-compact="true"] button')?.click(), true`)
    if (!(await waitFor(`!!${menuItem(label)}`, 5000))) return false
    return click(menuItem(label))
  }
  // An Orders measure, opening its display folder (Sales or Orders) when it is closed.
  const select = async (name) => {
    await evaluate(`document.querySelectorAll('button[aria-label="Expand folder Sales"], button[aria-label="Expand folder Orders"]').forEach((b) => b.click()), true`)
    if (!(await waitFor(`!!${leaf(name)}`, 5000))) return false
    await evaluate(`${leaf(name)}.click(), true`)
    return waitFor(`(${barValue} ?? '').startsWith(${js(`${name} = `)}) || (${barValue} ?? '').startsWith(${js(`'${name}' = `)})`, 10000)
  }
  const undoIs = (text) => waitFor(`${qatUndo}.includes(${js(text)})`, 5000)
  const before = files(join(copy, 'AcmeOutfitters.SemanticModel'))

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await evaluate(`${tab('Home')}?.click(), true`)
  await waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Home → Refresh loads the data', refreshed, (await evaluate(message)) || 'no message')
  check('the Executive Summary card shows Order Count', await waitFor(`${svgText}.includes('2,024')`, 60000), (await evaluate(svgText)).slice(0, 120))

  // Measure tools → Formatting reads the format string back into the controls.
  check('Total Sales is selected', await selectTotalSales(session))
  await evaluate(`${tab('Measure tools')}?.click(), true`)
  check('Measure tools → Format shows Currency', await waitFor(`${ribbonFormat}?.value === 'currency'`, 5000), await evaluate(`${ribbonFormat}?.value ?? 'missing'`))
  check('Decimal places shows 2', await waitFor(`${ribbonDecimals}?.value === '2'`, 5000), await evaluate(`${ribbonDecimals}?.value ?? 'missing'`))
  check('the thousands separator is on', await evaluate(`${ribbonButton('Thousands separator')}?.getAttribute('aria-pressed') === 'true'`))
  check('Percentage is off', await evaluate(`${ribbonButton('Percentage')}?.getAttribute('aria-pressed') === 'false'`))

  check('Properties opens', await openProperties(session))
  check('the Properties pane shows the format string', await waitFor(`${formatString} === '\\\\$#,0.00'`, 5000), await evaluate(formatString))
  check('… the Format list (Currency) and the currency (en-US)', await waitFor(`${propValue('#prop-format-preset')} === 'currency' && ${propValue('#prop-format-currency')} === 'en-US'`, 5000), `${await evaluate(propValue('#prop-format-preset'))} / ${await evaluate(propValue('#prop-format-currency'))}`)

  // Decrease decimals: Desktop's currency string with one decimal place.
  await evaluate(`${tab('Measure tools')}?.click(), true`)
  check('Measure tools → Decrease decimals is enabled', await ribbonCommand('formatting', 'Decrease decimals'))
  const one = '\\$#,0.0;(\\$#,0.0);\\$#,0.0'
  check('it writes Desktop\'s currency string with one decimal', await waitFor(`${formatString} === ${js(one)}`, 10000), await evaluate(formatString))
  check('QAT Undo names the format change', await undoIs("Change the format of measure 'Total Sales'"), await evaluate(qatUndo))
  check('Decimal places follows', await waitFor(`${ribbonDecimals}?.value === '1'`, 5000), await evaluate(`${ribbonDecimals}?.value ?? 'missing'`))

  // The Properties pane: another currency, the thousands separator, decimal places.
  await choose(prop('#prop-format-currency'), 'de-DE')
  const euro = await waitFor(`${formatString}?.includes('€') && ${formatString}`, 10000)
  check('Currency → Euro (de-DE) writes the euro string', euro === '#,0.0 \\€;-#,0.0 \\€;#,0.0 \\€', euro ?? (await evaluate(formatString)))
  await click(prop('#prop-format-thousands'))
  const plain = await waitFor(`!${formatString}?.includes('#,') && ${formatString}`, 10000)
  check('the thousands separator check box turns it off', plain === '0.0 \\€;-0.0 \\€;0.0 \\€', plain ?? (await evaluate(formatString)))
  await evaluate(`(() => { const i = ${prop('#prop-format-decimals')}; i.focus(); i.select(); return true })()`)
  await type('3')
  await key('Enter', 'Enter', 13)
  check('Decimal places 3', await waitFor(`${formatString} === '0.000 \\\\€;-0.000 \\\\€;0.000 \\\\€'`, 10000), await evaluate(formatString))
  await evaluate(`(() => { const i = ${prop('#prop-format-decimals')}; i.focus(); i.select(); return true })()`)
  await type('16')
  await key('Enter', 'Enter', 13)
  const tooMany = await waitFor(`document.querySelector('#prop-format-decimals-error')?.textContent || null`, 5000)
  check('more than 15 decimal places are refused', tooMany?.includes('0 to 15') && (await evaluate(formatString)) === '0.000 \\€;-0.000 \\€;0.000 \\€', tooMany ?? 'no message')
  await key('Escape', 'Escape', 27)

  // Undo and redo step through the changes.
  await click(qat('Undo'))
  check('Undo restores one decimal place', await waitFor(`${formatString} === '0.0 \\\\€;-0.0 \\\\€;0.0 \\\\€'`, 10000), await evaluate(formatString))
  await click(qat('Undo'))
  check('Undo brings the thousands separator back', await waitFor(`${formatString} === '#,0.0 \\\\€;-#,0.0 \\\\€;#,0.0 \\\\€'`, 10000), await evaluate(formatString))
  await click(qat('Redo'))
  check('Redo removes it again', await waitFor(`${formatString} === '0.0 \\\\€;-0.0 \\\\€;0.0 \\\\€'`, 10000), await evaluate(formatString))

  // Percentage and the Format list.
  await evaluate(`${tab('Measure tools')}?.click(), true`)
  check('Measure tools → Percentage is enabled', await ribbonCommand('formatting', 'Percentage'))
  check('it writes a percentage', await waitFor(`${formatString}?.endsWith('%') && ${ribbonFormat}?.value === 'percentage'`, 10000), await evaluate(formatString))
  await choose(ribbonFormat, 'wholeNumber')
  check('Format → Whole number keeps the separator off: 0', await waitFor(`${formatString} === '0'`, 10000), await evaluate(formatString))
  check('Measure tools → Thousands separator is enabled', await ribbonCommand('formatting', 'Thousands separator'))
  check('it writes #,0', await waitFor(`${formatString} === '#,0' && ${ribbonButton('Thousands separator')}?.getAttribute('aria-pressed') === 'true'`, 10000), await evaluate(formatString))
  check('a whole number has no decimal places', await waitFor(`${ribbonDecimals}?.value === '0' || !!${ribbonDecimals}?.closest('label')?.title.includes('applies')`, 5000), await evaluate(`${ribbonDecimals}?.value ?? 'missing'`))

  // Format → Dynamic: the formula bar's Format mode edits the format string expression.
  check('Order Count is selected', await select('Order Count'))
  check('the Properties pane shows #,0', await waitFor(`${formatString} === '#,0'`, 5000), await evaluate(formatString))
  check('a static format has no Measure / Format list', !(await evaluate(`!!${mode}`)))
  await choose(prop('#prop-format-preset'), 'dynamic')
  check('Format → Dynamic switches the formula bar to Format', await waitFor(`${mode}?.value === 'format'`, 10000), await evaluate(`${mode}?.value ?? 'no list'`))
  check('… on the static format as DAX text', await waitFor(`${barValue} === '"#,0"'`, 5000), await evaluate(barValue))
  check('QAT Undo names the format string expression', await undoIs("Change the format string expression of measure 'Order Count'"), await evaluate(qatUndo))
  check('the Properties pane shows the expression', await waitFor(`${propValue('#prop-format-expression')} === '"#,0"' && !${prop('#prop-format-string')}`, 5000), await evaluate(propValue('#prop-format-expression')))
  await evaluate(`(() => { const t = ${bar}; t.focus(); t.select(); return true })()`)
  await type('IF([Order Count] > 1000, "#,0.0", "#,0")')
  await key('Enter', 'Enter', 13)
  check('Enter applies the expression', await waitFor(`${barValue} === 'IF([Order Count] > 1000, "#,0.0", "#,0")'`, 10000), `${await evaluate(barValue)} ${await evaluate(barError)}`)
  check('the card shows the dynamically formatted value', await waitFor(`${svgText}.includes('2,024.0')`, 30000), (await evaluate(svgText)).slice(0, 300))
  await choose(mode, 'measure')
  check('Measure shows the measure formula again', await waitFor(`${barValue} === 'Order Count = COUNTROWS(Orders)'`, 5000), await evaluate(barValue))
  await choose(mode, 'format')
  check('Format shows the expression again', await waitFor(`${barValue}?.startsWith('IF(')`, 5000), await evaluate(barValue))
  await click(qat('Undo'))
  check('Undo restores the previous expression', await waitFor(`${barValue} === '"#,0"' && !${svgText}.includes('2,024.0')`, 30000), await evaluate(barValue))
  await click(qat('Redo'))
  check('Redo applies it again', await waitFor(`${barValue}?.startsWith('IF(') && ${svgText}.includes('2,024.0')`, 30000), await evaluate(barValue))
  check('Measure tools → Format shows Dynamic', await evaluate(`${tab('Measure tools')}?.click(), true`) && (await waitFor(`${ribbonFormat}?.value === 'dynamic'`, 5000)), await evaluate(`${ribbonFormat}?.value ?? 'missing'`))

  // An existing dynamic format: Sales (Scaled) opens on its formula, the list offers Format.
  check('Sales (Scaled) is selected', await select('Sales (Scaled)'))
  check('a dynamic measure has the Measure / Format list on Measure', await waitFor(`${mode}?.value === 'measure'`, 5000), await evaluate(`${mode}?.value ?? 'no list'`))

  // KPI: set, edit, remove, undo.
  check('Total Sales is selected again', await select('Total Sales'))
  await evaluate(`${tab('Measure tools')}?.click(), true`)
  check('Measure tools → KPI is enabled', await ribbonCommand('dashcraft-kpi', 'KPI'))
  check('the KPI dialog opens', await waitFor(`!!document.querySelector(${js(kpiDialog)})`, 10000))
  check('no Remove KPI without a KPI', !(await evaluate(`!!${footerButton('Remove KPI')}`)))
  await choose(`document.querySelector('#kpi-target-measure')`, 'Target')
  check('thresholds default to 40 and 80 % of the target', (await evaluate(`document.querySelector('#kpi-low').value + '/' + document.querySelector('#kpi-high').value`)) === '40/80')
  await click(`document.querySelector(${js(`${kpiDialog} footer button[type="submit"]`)})`)
  check('OK applies the KPI', await waitFor(`!document.querySelector(${js(kpiDialog)})`, 10000), await evaluate(`document.querySelector(${js(`${kpiDialog} [role="alert"]`)})?.textContent ?? ''`))
  check('QAT Undo names the KPI', await undoIs("Change the KPI of measure 'Total Sales'"), await evaluate(qatUndo))
  check('the Properties pane offers Edit KPI', await waitFor(`${prop('#prop-kpi')}?.textContent.includes('Edit KPI')`, 5000))
  check('the KPI button is pressed', await waitFor(`${ribbonButton('KPI')}?.getAttribute('aria-pressed') === 'true'`, 5000))
  await click(prop('#prop-kpi'))
  check('the dialog reopens on the KPI', await waitFor(`document.querySelector('#kpi-target-measure')?.value === 'Target' && !!${footerButton('Remove KPI')}`, 10000))
  await click(footerButton('Remove KPI'))
  check('Remove KPI removes it', await waitFor(`!document.querySelector(${js(kpiDialog)}) && ${prop('#prop-kpi')}?.textContent.includes('Add KPI')`, 10000))
  check('QAT Undo names the removal', await undoIs("Remove the KPI of measure 'Total Sales'"), await evaluate(qatUndo))
  await click(qat('Undo'))
  check('Undo brings the KPI back', await waitFor(`${prop('#prop-kpi')}?.textContent.includes('Edit KPI')`, 10000))

  // Save: Orders.tmdl has the formats, the expression and the KPI; nothing else changed.
  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const after = files(join(copy, 'AcmeOutfitters.SemanticModel'))
  const changed = [...after.keys()].filter((k) => !before.has(k) || !before.get(k).equals(after.get(k)))
  check('only Orders.tmdl changed', changed.length === 1 && changed[0] === 'definition/tables/Orders.tmdl', changed.join(', '))
  const orders = after.get('definition/tables/Orders.tmdl')?.toString('utf8').replace(/\r\n/g, '\n') ?? ''
  const block = (name) => orders.split(/\n(?=\tmeasure )/).find((b) => b.startsWith(`\tmeasure ${name} =`)) ?? ''
  check('Total Sales is saved as a whole number', block("'Total Sales'").includes('\t\tformatString: #,0\n'), block("'Total Sales'"))
  check('… with its KPI', block("'Total Sales'").includes('\t\tkpi\n') && block("'Total Sales'").includes('\t\t\ttargetExpression = [Target]\n'), block("'Total Sales'"))
  check('Order Count is saved with its format string expression', block("'Order Count'").includes('\t\tformatStringDefinition = IF([Order Count] > 1000, "#,0.0", "#,0")\n'), block("'Order Count'"))
  check('the other measures are unchanged', !!before.get('definition/tables/Orders.tmdl')?.toString('utf8').includes(block("'Sales (Scaled)'")))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
void root
