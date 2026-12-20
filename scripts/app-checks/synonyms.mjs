// M11.8 Q&A synonyms check of the desktop app (Windows, WebView2): the Properties pane of the
// selected measure has a labelled Synonyms field (Desktop's Model view Properties pane); Enter
// sets the comma-separated terms (repeats dropped) as one undo step that also adds the default
// culture en-US, which Acme does not have (it has de-DE, so each culture has its own field); Esc
// reverts a draft; Ctrl+Z and Ctrl+Y undo and redo; Ctrl+S writes cultures/en-US.tmdl with JSON
// linguistic metadata; clearing the field removes the synonyms.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/synonyms.mjs [path/to/dashcraft-app.exe]
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, launch, openProperties, reporter, selectTotalSales, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const FIELD = `document.querySelector('#prop-synonyms-en-us')`
const value = `(${FIELD}?.value ?? null)`
const label = `(document.querySelector('label[for="prop-synonyms-en-us"]')?.textContent.trim() ?? '')`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`

let session
try {
  session = await launch(9358)
  const { evaluate, waitFor, key, type, copy } = session
  const file = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'cultures', 'en-US.tmdl')
  const fill = async (text) => {
    await evaluate(`(() => { const f = ${FIELD}; f.focus(); f.select(); return true })()`)
    if (text === '') await key('Backspace', 'Backspace', 8)
    else await type(text)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  check('Total Sales is selected', await selectTotalSales(session))
  check('the Properties pane shows the editable fields', await openProperties(session))
  check('it has an empty Synonyms field', await waitFor(`${value} === ''`, 10000), String(await evaluate(value)))
  check('labelled Synonyms (en-US)', (await evaluate(label)) === 'Synonyms (en-US)', await evaluate(label))
  check('next to the de-DE field', await evaluate(`!!document.querySelector('#prop-synonyms-de-de')`))
  check('with a hint', await evaluate(`${FIELD}.placeholder.includes('separated by commas')`))

  // Esc reverts a draft.
  await fill('draft')
  await key('Escape', 'Escape', 27)
  check('Esc reverts the draft', await waitFor(`${value} === ''`, 5000), String(await evaluate(value)))

  // Enter sets the synonyms; the default culture is added in the same step.
  await fill('revenue, turnover, Revenue')
  await key('Enter', 'Enter', 13)
  check('Enter sets the synonyms (repeats dropped)', await waitFor(`${value} === 'revenue, turnover'`, 10000), String(await evaluate(value)))
  check('the title is marked', await waitFor(`${title}.includes('*')`, 5000))
  check('QAT Undo names the edit', await waitFor(`${qatUndo}.includes("Edit synonyms of 'Orders'[Total Sales] (en-US)")`, 5000), await evaluate(qatUndo))
  check('the status bar says so', await waitFor(`document.body.textContent.includes("Set 2 synonyms of 'Orders'[Total Sales] (en-US)")`, 5000))

  await evaluate(`document.activeElement?.blur(), true`)
  await key('z', 'KeyZ', 90, CTRL)
  check('Ctrl+Z removes them (and the culture)', await waitFor(`${value} === '' && !${title}.includes('*')`, 10000), String(await evaluate(value)))
  await key('y', 'KeyY', 89, CTRL)
  check('Ctrl+Y sets them again', await waitFor(`${value} === 'revenue, turnover'`, 10000), String(await evaluate(value)))

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const saved = existsSync(file) ? readFileSync(file, 'utf8').replace(/\r\n/g, '\n') : ''
  const written = saved.startsWith('cultureInfo en-US\n')
  check('the culture file is written', written, written ? '' : saved.slice(0, 200))
  const json = saved.includes('\tlinguisticMetadata =\n') && saved.includes('\t\tcontentType: json\n')
  check('with JSON linguistic metadata', json, json ? '' : saved)
  const bound = saved.includes('"ConceptualProperty": "Total Sales"') && saved.includes('"revenue"') && saved.includes('"turnover"')
  check('binding the measure to its terms', bound, bound ? '' : saved)

  // Clearing the field removes them.
  await fill('')
  await key('Enter', 'Enter', 13)
  check('clearing the field removes the synonyms', await waitFor(`${value} === '' && ${title}.includes('*')`, 10000), String(await evaluate(value)))
  check('QAT Undo names it', await waitFor(`${qatUndo}.includes('Edit synonyms of')`, 5000), await evaluate(qatUndo))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
