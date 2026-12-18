// M10.9 Auto date/time check of the desktop app (Windows, WebView2): after a refresh, File →
// Options and settings → Options → CURRENT FILE → Data Load shows Auto date/time off for the
// example; turning it on is one undo step that gives the eligible date columns (Customers'
// Join Date, not Orders' Order Date on the many side of a relationship) Desktop's Date Hierarchy
// (Year, Quarter, Month, Day) in the Data pane without listing the hidden tables; undo and redo
// follow; Ctrl+S writes the LocalDateTable_ and DateTableTemplate_ files, the variation and the
// datePartOnly relationships; turning it off and saving gives back the example's files.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/auto-date-time.mjs [path/to/dashcraft-app.exe]
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, openFileMenu, reporter, root, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const tableRow = (name) => `[...document.querySelectorAll('.table-row')].find((r) => r.querySelector('.label .name')?.textContent === ${js(name)})`
const message = `(document.querySelector('.status-bar .message')?.textContent ?? '')`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const qat = (label) => `document.querySelector('.qat button[aria-label="${label}"]')`
const options = `document.querySelector('[role="dialog"][aria-label="Options"]')`
const checkbox = `document.querySelector('.data-load-page input[type="checkbox"]')`
const pageStatus = `(document.querySelector('.data-load-page [role="status"]')?.textContent.trim() ?? '')`
const hierarchyTwisty = (column) => `document.querySelector(${js(`button.twisty[aria-label$="date hierarchy of ${column}"]`)})`
const levels = (column) =>
  `[...(${hierarchyTwisty(column)}?.closest('li')?.querySelectorAll('.variation .level .name') ?? [])].map((n) => n.textContent)`
const model = (copy, ...parts) => join(copy, 'AcmeOutfitters.SemanticModel', 'definition', ...parts)
const original = (...parts) => readFileSync(model(join(root, 'reference', 'examples', 'acme-outfitters'), ...parts), 'utf8').replace(/\r\n/g, '\n')
const read = (path) => (existsSync(path) ? readFileSync(path, 'utf8').replace(/\r\n/g, '\n') : '')

let session
try {
  session = await launch(9351)
  const { evaluate, waitFor, key, copy } = session
  const dirty = () => evaluate(`${title}.includes('*')`)
  const tables = () => readdirSync(model(copy, 'tables'))
  const save = async () => {
    await evaluate(`document.activeElement?.blur(), true`)
    await key('s', 'KeyS', 83, CTRL)
    const saved = await waitFor(`!${title}.includes('*')`, 15000)
    await sleep(300)
    return saved
  }
  const openDataLoad = async () => {
    await openFileMenu(session)
    await evaluate(`[...document.querySelectorAll('.backstage .nav-item')].find((b) => b.textContent.trim() === 'Options and settings')?.click(), true`)
    await waitFor(`[...document.querySelectorAll('.backstage .action')].some((b) => b.querySelector('strong')?.textContent === 'Options')`, 5000)
    await evaluate(`[...document.querySelectorAll('.backstage .action')].find((b) => b.querySelector('strong')?.textContent === 'Options').click(), true`)
    if (!(await waitFor(`!!${options}`, 10000))) return false
    await evaluate(`[...${options}.querySelectorAll('.page-item:not([disabled])')].find((b) => b.textContent.trim() === 'Data Load')?.click(), true`)
    return waitFor(`${checkbox} && !${checkbox}.disabled`, 15000)
  }
  const closeOptions = async () => {
    await evaluate(`[...${options}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Close')?.click(), true`)
    return waitFor(`!${options}`, 5000)
  }
  const expand = async (table) => {
    await waitFor(`!!${tableRow(table)}`, 10000)
    return evaluate(`(() => { const row = ${tableRow(table)}; if (row.parentElement.getAttribute('aria-expanded') !== 'true') row.querySelector('.twisty').click(); return true })()`)
  }
  const openHierarchy = async (column) => {
    await evaluate(`(() => { const t = ${hierarchyTwisty(column)}; if (t?.getAttribute('aria-label').startsWith('Expand')) t.click(); return true })()`)
    await waitFor(`!!${hierarchyTwisty(column)}?.closest('li')?.querySelector('.variation .twisty')`, 5000)
    await evaluate(`(() => { const t = ${hierarchyTwisty(column)}.closest('li').querySelector('.variation .twisty'); if (t.getAttribute('aria-label').startsWith('Expand')) t.click(); return true })()`)
    return waitFor(`${levels(column)}.length === 4 && ${levels(column)}`, 5000)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  const refresh = `document.querySelector('button[title^="Refresh all tables"]')`
  await evaluate(`${tab('Home')}?.click(), true`)
  await waitFor(`${refresh} && !${refresh}.disabled && (${refresh}.click(), true)`, 10000)
  const refreshed = await waitFor(`${message}.startsWith('Refreshed') && ${message}`, 120000)
  check('Home → Refresh loads the data', refreshed, (await evaluate(message)) || 'no message')
  await expand('Customers')
  await expand('Orders')
  check('Join Date has no date hierarchy with the option off', await waitFor(`[...document.querySelectorAll('.name')].some((n) => n.textContent === 'Join Date') && !${hierarchyTwisty('Join Date')}`, 10000))

  // On: one undo step, the Date Hierarchy under each eligible date column.
  check('File → Options → Data Load opens on the current file', await openDataLoad())
  check('Auto date/time is off for the example', (await evaluate(`${checkbox}.checked`)) === false)
  await evaluate(`${checkbox}.click(), true`)
  const on = await waitFor(`${pageStatus}.startsWith('Auto date/time on') && ${checkbox}.checked && ${pageStatus}`, 60000)
  check('turning it on says how many date columns got a date hierarchy', /^Auto date\/time on: a date hierarchy for \d+ date columns?\.$/.test(on ?? ''), on ?? (await evaluate(pageStatus)))
  const created = Number(/(\d+)/.exec(on ?? '')?.[1] ?? 0)
  check('the status bar says it too', await waitFor(`${message} === ${js(on)}`, 5000), await evaluate(message))
  check('the document is dirty', await waitFor(`${title}.includes('*')`, 5000))
  check('QAT Undo names it', await waitFor(`${qatUndo}.includes('Turn on auto date/time')`, 5000), await evaluate(qatUndo))
  check('Close closes Options', await closeOptions())
  const shown = await waitFor(`!!${hierarchyTwisty('Join Date')}`, 10000)
  check('Customers[Join Date] expands to a date hierarchy', shown)
  const joinLevels = await openHierarchy('Join Date')
  check('its Date Hierarchy has Year, Quarter, Month, Day', JSON.stringify(joinLevels) === JSON.stringify(['Year', 'Quarter', 'Month', 'Day']), JSON.stringify(joinLevels))
  check('Orders[Order Date] (many side of a relationship) has none', !(await evaluate(`!!${hierarchyTwisty('Order Date')}`)))
  check(
    'the hidden local date tables are not listed',
    !(await evaluate(`[...document.querySelectorAll('.table-row .label .name')].some((n) => /^(LocalDateTable|DateTableTemplate)_/.test(n.textContent))`)),
  )
  await evaluate(`[...${hierarchyTwisty('Join Date')}.closest('li').querySelectorAll('.variation .level')].find((b) => b.textContent.trim() === 'Year').click(), true`)
  await sleep(500)
  check('selecting a level shows no error', !(await evaluate(`${message}.toLowerCase().includes('error')`)), await evaluate(message))

  await evaluate(`${qat('Undo')}.click(), true`)
  check('Undo removes the date hierarchies', await waitFor(`!${hierarchyTwisty('Join Date')}`, 15000))
  check('Undo leaves the document clean', await waitFor(`!${title}.includes('*')`, 5000))
  await evaluate(`${qat('Redo')}.click(), true`)
  check('Redo brings them back', await waitFor(`!!${hierarchyTwisty('Join Date')}`, 15000))

  // Save: Desktop's files.
  check('Ctrl+S saves', await save())
  const local = tables().filter((f) => f.startsWith('LocalDateTable_'))
  const template = tables().filter((f) => f.startsWith('DateTableTemplate_'))
  check(`one LocalDateTable_ file per date hierarchy (${created})`, created > 0 && local.length === created, local.join(', '))
  check('one DateTableTemplate_ file', template.length === 1, template.join(', '))
  const localTmdl = read(model(copy, 'tables', local[0] ?? 'missing'))
  check(
    'a local table is hidden, shown as variations only, with the Date Hierarchy and a calculated partition',
    localTmdl.includes('\tisHidden\n') && localTmdl.includes('\tshowAsVariationsOnly\n') && localTmdl.includes("\thierarchy 'Date Hierarchy'") && /partition LocalDateTable_\S+ = calculated/.test(localTmdl) && localTmdl.includes('annotation __PBI_LocalDateTable = true'),
    localTmdl.slice(0, 200),
  )
  const templateTmdl = read(model(copy, 'tables', template[0] ?? 'missing'))
  check('the template is hidden and private', templateTmdl.includes('\tisHidden\n') && templateTmdl.includes('\tisPrivate\n') && templateTmdl.includes('annotation __PBI_TemplateDateTable = true'), templateTmdl.slice(0, 200))
  const modelTmdl = read(model(copy, 'model.tmdl'))
  check('model.tmdl turns time intelligence on and lists the tables', modelTmdl.includes('annotation __PBI_TimeIntelligenceEnabled = 1') && local.every((f) => modelTmdl.includes(`ref table ${f.replace(/\.tmdl$/, '')}`)))
  const customers = read(model(copy, 'tables', 'Customers.tmdl'))
  check(
    "Customers[Join Date] has the variation of its local date table",
    /\t\tvariation Variation\n\t\t\tisDefault\n\t\t\trelationship: [0-9a-f-]+\n\t\t\tdefaultHierarchy: LocalDateTable_[0-9a-f-]+\.'Date Hierarchy'\n/.test(customers),
    customers.slice(customers.indexOf("column 'Join Date'"), customers.indexOf("column 'Join Date'") + 400),
  )
  const relationships = read(model(copy, 'relationships.tmdl'))
  check(`relationships.tmdl has ${created} datePartOnly relationships`, (relationships.match(/joinOnDateBehavior: datePartOnly/g) ?? []).length === created)

  // Off: removed again; the files are the example's.
  check('Options → Data Load shows it on', (await openDataLoad()) && (await evaluate(`${checkbox}.checked`)) === true)
  await evaluate(`${checkbox}.click(), true`)
  const off = await waitFor(`${pageStatus}.startsWith('Auto date/time off') && !${checkbox}.checked && ${pageStatus}`, 60000)
  check(`turning it off removes the ${created} date hierarchies`, off === `Auto date/time off: ${created} date ${created === 1 ? 'hierarchy' : 'hierarchies'} removed.`, off ?? (await evaluate(pageStatus)))
  check('QAT Undo names it', await waitFor(`${qatUndo}.includes('Turn off auto date/time')`, 5000), await evaluate(qatUndo))
  await closeOptions()
  check('Join Date has no date hierarchy again', await waitFor(`!${hierarchyTwisty('Join Date')}`, 10000))
  check('Ctrl+S saves', await save())
  check('the local date table files are deleted', tables().every((f) => !/^(LocalDateTable|DateTableTemplate)_/.test(f)), tables().join(', '))
  for (const file of [['model.tmdl'], ['relationships.tmdl'], ['tables', 'Customers.tmdl']]) {
    check(`${file.join('/')} is the example's again`, read(model(copy, ...file)) === original(...file))
  }
  check('the document is clean', !(await dirty()))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
