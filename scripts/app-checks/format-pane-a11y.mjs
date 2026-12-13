// Accessibility checks A1 to A5 (docs/DESKTOP-PLAN.md, W5; ADR-0015) of the M19 Format pane on
// Windows and WebView2: a visual selected from the keyboard, the Visualizations pane's Format
// visual tab with its Visual and General tabs, the search box, the collapsible sections and the
// typed editors (switch, list, number, theme swatches, hex field, Reset). Keyboard-only edits and
// Ctrl+Z, focus order and focus rings, names and roles in the DOM and in UI Automation, the IBM
// Equal Access checker (WCAG 2.2 A and AA), contrast and reduced motion.
// Results: docs/accessibility/m19-format-pane.md.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   npm install --prefix target/tmp/a11y --no-save accessibility-checker-engine
//   node scripts/app-checks/format-pane-a11y.mjs [path/to/dashcraft-app.exe]
import { installChecker, requireChecker } from './a11y.mjs'
import { CTRL, js, launch, reporter, sleep, title } from './cdp.mjs'

requireChecker()
const pane = '.format'

const { check, finish } = reporter()
let session
try {
  session = await launch(9341)
  const { evaluate, waitFor, send, uia, type } = session
  /** A key as a keyboard sends it: keyDown with its text (Enter and letters act), then keyUp. */
  const press = async (key, code, keyCode, text = '', modifiers = 0) => {
    await send('Input.dispatchKeyEvent', { type: 'keyDown', key, code, windowsVirtualKeyCode: keyCode, text, unmodifiedText: text, modifiers })
    await send('Input.dispatchKeyEvent', { type: 'keyUp', key, code, windowsVirtualKeyCode: keyCode, modifiers })
    await sleep(80)
  }
  const enter = () => press('Enter', 'Enter', 13, '\r')
  const space = () => press(' ', 'Space', 32, ' ')
  const tab = (shift = false) => press('Tab', 'Tab', 9, '', shift ? 8 : 0)
  const undo = () => press('z', 'KeyZ', 90, '', CTRL)
  const typeKeys = async (text) => {
    for (const c of text) await press(c, `Key${c.toUpperCase()}`, c.toUpperCase().charCodeAt(0), c)
  }
  const focus = (selector) => evaluate(`(document.querySelector(${js(selector)})?.focus(), document.activeElement === document.querySelector(${js(selector)}))`)
  const focused = () => evaluate('__a11y.focused()')
  const dirty = `${title}.includes('*')`
  const idle = `!document.querySelector('${pane} .format-busy')`
  const checker = async (surface, scope) => {
    const issues = await evaluate(`__a11y.check(${js(scope)})`)
    const violations = issues.filter((i) => i.level === 'VIOLATION/FAIL')
    check(`A3 checker (WCAG 2.2 A and AA), ${surface}: no violation`, violations.length === 0, violations.map((i) => `${i.rule} on ${i.where}: ${i.msg}`).join('; '))
    const review = new Set(issues.filter((i) => i.level === 'VIOLATION/POTENTIAL').map((i) => i.rule))
    if (review.size) console.log(`  to review by hand: ${[...review].join(', ')}`)
  }
  const tree = (names) => {
    const lines = uia(names).trimEnd().split(/\r?\n/)
    for (const line of lines) console.log(`  uia ${line.replace(/\t/g, ' | ')}`)
    return lines
  }
  const ring = async (selector) => ({ name: selector, ...(await evaluate(`__a11y.ring(document.querySelector(${js(selector)}))`)) })

  await waitFor(`${title}.includes('AcmeOutfitters')`, 60000)
  await installChecker(session)

  // ---- Select a chart from the keyboard and open Format visual ----
  const chart = `[...document.querySelectorAll('.focus-target')].find((e) => /column chart/i.test(e.getAttribute('aria-label') ?? ''))`
  check('the canvas lists a column chart to focus', await waitFor(`!!${chart}`, 60000))
  const chartName = await evaluate(`${chart}.getAttribute('aria-label')`)
  await evaluate(`(${chart}.focus(), true)`)
  await enter()
  check('A1 Enter on a focused visual selects it', await waitFor(`!!document.querySelector('.selected-outline')`, 5000), chartName)
  const formatTab = 'button[role="tab"][aria-label="Format visual"]'
  await focus(formatTab)
  await enter()
  check('A1 Enter on Format visual opens the Format pane', await waitFor(`document.querySelector(${js(formatTab)})?.getAttribute('aria-selected') === 'true' && !!document.querySelector('${pane} details.card summary')`, 10000))

  // A2: Tab order from the search box: the Visual and General tabs, then the sections.
  await focus(`${pane} input[type="search"]`)
  const order = [await focused()]
  for (let i = 0; i < 3; i++) {
    await tab()
    order.push(await focused())
  }
  const names = order.map((f) => f?.name).join(', ')
  check('A2 Tab goes search, Visual, General, then the first section', order[0]?.name === 'Search format settings' && order[1]?.name === 'Visual' && order[2]?.name === 'General' && (await evaluate(`document.activeElement?.tagName === 'SUMMARY'`)), names)
  const sectionCount = await evaluate(`document.querySelectorAll('${pane} details.card').length`)

  // A1: General with Enter, then the Title section opened with Enter.
  await focus(`${pane} .subtabs button:nth-child(2)`)
  await enter()
  check('A1 Enter on General switches the tab', await waitFor(`document.querySelector('${pane} .subtabs button:nth-child(2)')?.getAttribute('aria-selected') === 'true'`, 3000))
  const titleSummary = `[...document.querySelectorAll('${pane} details.card > summary')].find((s) => s.textContent.trim() === 'Title')`
  await waitFor(`!!${titleSummary}`, 5000)
  await evaluate(`(${titleSummary}.focus(), true)`)
  await enter()
  check('A1 Enter on a section heading expands it', await waitFor(`${titleSummary}.parentElement.open && !!document.querySelector('#fmt-title-show')`, 3000))
  await enter()
  check('A1 Enter again collapses it', await waitFor(`!${titleSummary}.parentElement.open`, 3000))
  await enter()
  await waitFor(`!!document.querySelector('#fmt-title-show')`, 3000)

  // A1: the switch, one undo step.
  const shown = await evaluate(`document.querySelector('#fmt-title-show').checked`)
  await focus('#fmt-title-show')
  await space()
  check('A1 Space toggles Title Show and the edit is applied', await waitFor(`${dirty} && document.querySelector('#fmt-title-show').checked === ${!shown}`, 5000))
  await waitFor(idle, 5000)
  check('A2 focus stays on the switch after the edit', await waitFor(`document.activeElement?.id === 'fmt-title-show'`, 3000), (await focused())?.name)
  await undo()
  check('A1 Ctrl+Z undoes it', await waitFor(`!${dirty} && document.querySelector('#fmt-title-show').checked === ${shown}`, 5000))
  await waitFor(idle, 5000)

  // A1: a list by type-ahead in the closed list.
  const align = await evaluate(`document.querySelector('#fmt-title-alignment').selectedOptions[0]?.textContent`)
  await focus('#fmt-title-alignment')
  await typeKeys(align?.trim().toLowerCase().startsWith('c') ? 'r' : 'c')
  const aligned = await waitFor(`${dirty} && document.querySelector('#fmt-title-alignment').selectedOptions[0]?.textContent`, 5000)
  check('A1 Alignment changes with the keyboard and the edit is applied', !!aligned && aligned !== align, `${align} → ${aligned}`)
  await waitFor(idle, 5000)
  check('A2 focus stays on the list after the edit', await waitFor(`document.activeElement?.id === 'fmt-title-alignment'`, 3000), (await focused())?.name)
  await undo()
  check('A1 Ctrl+Z undoes it', await waitFor(`!${dirty} && document.querySelector('#fmt-title-alignment').selectedOptions[0]?.textContent === ${js(align)}`, 5000))
  await waitFor(idle, 5000)

  // A1: a number typed and committed with Enter, then Reset with Enter.
  await focus('#fmt-title-fontSize')
  await evaluate(`document.activeElement.select?.(), true`)
  await type('15')
  await enter()
  check('A1 Font size is typed and committed with Enter', await waitFor(`${dirty} && document.querySelector('#fmt-title-fontSize').value === '15'`, 5000))
  await waitFor(idle, 5000)
  const reset = 'button[aria-label="Reset Title Font size"]'
  check('A3 the property gets an enabled, named Reset button', await waitFor(`!!document.querySelector(${js(reset)}) && !document.querySelector(${js(reset)}).disabled`, 5000))
  await focus(reset)
  await enter()
  check('A1 Enter on Reset clears the property', await waitFor(`document.querySelector(${js(reset)})?.disabled === true && document.querySelector('#fmt-title-fontSize').value !== '15'`, 5000))
  check('A2 focus moves from the disabled Reset to the Font size field', await waitFor(`document.activeElement?.id === 'fmt-title-fontSize'`, 3000), (await focused())?.name)
  await waitFor(idle, 5000)
  await evaluate(`document.activeElement?.blur(), true`)
  await undo()
  await waitFor(idle, 5000)
  await undo()
  check('A1 Ctrl+Z twice undoes the reset and the edit', await waitFor(`!${dirty}`, 5000))
  await waitFor(idle, 5000)

  // A1: an edit made while another is in flight is queued, not dropped (the blur commits the
  // font size, the Space on the Text wrap switch lands before that edit returns).
  const shownBefore = await evaluate(`document.querySelector('#fmt-title-titleWrap').checked`)
  // The row's Reset is enabled only once the edit is stored (a dropped edit still looks toggled).
  const wrapStored = `!!document.querySelector('#fmt-title-titleWrap').closest('.row')?.querySelector('.reset:not(:disabled)')`
  check('A1 Text wrap starts unset', !(await evaluate(wrapStored)))
  await focus('#fmt-title-fontSize')
  await evaluate(`document.activeElement.select?.(), true`)
  await type('16')
  await focus('#fmt-title-titleWrap')
  await space()
  await waitFor(`!!document.querySelector('${pane} .format-busy')`, 1000)
  await waitFor(idle, 8000)
  check(
    'A1 a switch toggled during a font-size edit is applied too',
    await waitFor(`document.querySelector('#fmt-title-fontSize').value === '16' && document.querySelector('#fmt-title-titleWrap').checked === ${!shownBefore} && !!document.querySelector('button[aria-label="Reset Title Font size"]:not(:disabled)') && ${wrapStored}`, 5000),
  )
  await evaluate(`document.activeElement?.blur(), true`)
  await undo()
  await waitFor(idle, 5000)
  await undo()
  check('A1 Ctrl+Z twice undoes both edits', await waitFor(`!${dirty} && document.querySelector('#fmt-title-titleWrap').checked === ${shownBefore}`, 5000))
  await waitFor(idle, 5000)

  // A1: a theme swatch with Enter.
  const swatch = `${pane} [role="group"][aria-label="Title Text color"] .swatch-btn`
  check('A3 Text color is a named group of theme swatches', await waitFor(`document.querySelectorAll(${js(swatch)}).length > 0`, 5000))
  await evaluate(`(document.querySelectorAll(${js(swatch)})[1].focus(), true)`)
  await enter()
  check('A1 Enter on a swatch sets the color and marks it pressed', await waitFor(`${dirty} && document.querySelectorAll(${js(swatch)})[1].getAttribute('aria-pressed') === 'true'`, 5000))
  await waitFor(idle, 5000)
  await evaluate(`document.activeElement?.blur(), true`)
  await undo()
  check('A1 Ctrl+Z undoes it', await waitFor(`!${dirty}`, 5000))
  await waitFor(idle, 5000)

  // A1: the hex field. An invalid color is refused in the status bar, nothing is applied.
  const hex = `${pane} [role="group"][aria-label="Title Text color"] input.hex`
  await focus(hex)
  await evaluate(`document.activeElement.select?.(), true`)
  await type('zz')
  await enter()
  await sleep(500)
  check('A1 an invalid hex color is refused and nothing is applied', !(await evaluate(dirty)))

  // A3: names, the checker and UI Automation.
  const controls = await evaluate(`[...document.querySelectorAll('${pane} input, ${pane} select, ${pane} button, ${pane} summary')].filter((e) => e.getClientRects().length).map((e) => e.tagName.toLowerCase() + ':' + (__a11y.name(e) || '?'))`)
  check('A3 every Format pane control has an accessible name', controls.length > 10 && controls.every((n) => !n.endsWith(':?')), `${controls.length} controls; ${controls.filter((n) => n.endsWith(':?')).join(', ')}`)
  check('A3 the switches have role switch and the Visual/General tabs are in a tablist', await evaluate(`document.querySelector('#fmt-title-show').getAttribute('role') === 'switch' && !!document.querySelector('${pane} .subtabs[role="tablist"] [role="tab"][aria-selected="true"]')`))
  const openAll = `[...document.querySelectorAll('${pane} details.card')].forEach((d) => (d.open = true)), true`
  await evaluate(openAll)
  await sleep(300)
  await checker('Format pane, General tab (every section open)', pane)
  uia(['Search format settings'])
  await sleep(1500)
  const uiaPane = tree(['Search format settings', 'Format visual', 'General', 'Horizontal alignment', 'Font size', 'Reset Title Font size', 'Title Text color'])
  check(
    'A3 UI Automation exposes the search box, tabs, list, number field, Reset and the color group',
    !uiaPane.some((l) => l.startsWith('MISSING')) && uiaPane.some((l) => l.includes('Horizontal alignment\tControlType.ComboBox')) && uiaPane.some((l) => /General\tControlType\.TabItem/.test(l)) && uiaPane.some((l) => l.includes('Reset Title Font size\tControlType.Button')),
  )

  // A2: focus rings.
  const rings = []
  await focus(`${pane} input[type="search"]`)
  rings.push({ name: 'search box', ...(await evaluate(`__a11y.ring(document.querySelector('${pane} .search'), document.activeElement)`)) })
  for (const s of [`${pane} .subtabs button:nth-child(2)`, '#fmt-title-show', '#fmt-title-alignment', '#fmt-title-fontSize', hex]) {
    await focus(s)
    rings.push(await ring(s))
  }
  await evaluate(`(${titleSummary}.focus(), true)`)
  rings.push({ name: 'Title summary', ...(await evaluate(`__a11y.ring(${titleSummary})`)) })
  await evaluate(`(document.querySelectorAll(${js(swatch)})[0].focus(), true)`)
  rings.push({ name: 'swatch', ...(await evaluate(`__a11y.ring(document.querySelectorAll(${js(swatch)})[0])`)) })
  for (const r of rings) console.log(`  focus ring ${r.name}: ${r.outline}, ${r.ratio}:1`)
  check('A2 focus rings at least 2 px and 3:1', rings.every((r) => r.ok && r.ratio >= 3))

  // A4 and A5.
  const text = await evaluate(`[...document.querySelectorAll('${pane} summary, ${pane} .head label, ${pane} .head .name, ${pane} .reset:not(:disabled), ${pane} select, ${pane} input[type="number"], ${pane} input.hex, ${pane} .subtabs button, ${pane} .other-head')].filter((e) => e.getClientRects().length).map((e) => [e.textContent.trim().slice(0, 20) || e.id, __a11y.ratio(getComputedStyle(e).color, __a11y.bg(e))])`)
  const low = text.filter(([, r]) => r < 4.5)
  check('A4 Format pane text at least 4.5:1', text.length > 0 && low.length === 0, `lowest ${Math.min(...text.map(([, r]) => r))}:1 of ${text.length}${low.length ? `; ${low.map(([n, r]) => `${n} ${r}`).join(', ')}` : ''}`)
  const borders = await evaluate(`[...document.querySelectorAll('${pane} select, ${pane} input[type="number"], ${pane} input.hex')].filter((e) => e.getClientRects().length).map((e) => __a11y.ratio(getComputedStyle(e).borderBottomColor, __a11y.bg(e.parentElement)))`)
  check('A4 field borders at least 3:1', borders.length > 0 && borders.every((r) => r >= 3), `lowest ${Math.min(...borders)}:1 of ${borders.length}`)
  const switches = await evaluate(`[...document.querySelectorAll('${pane} input[role="switch"]')].filter((e) => e.getClientRects().length).map((e) => getComputedStyle(e).appearance)`)
  check('A4 switches are native check boxes (the platform draws their contrast)', switches.length > 0 && switches.every((a) => a === 'auto'), switches.join(', '))
  const moving = await evaluate(`[...document.querySelectorAll('${pane}, ${pane} *')].filter((e) => { const s = getComputedStyle(e); return s.animationName !== 'none' || s.transitionDuration.split(',').some((d) => parseFloat(d) > 0) }).map((e) => e.className || e.tagName)`)
  check('A5 no animation or transition in the Format pane', moving.length === 0, moving.join(', '))

  // Search: sections open with their matches; a miss says so.
  await focus(`${pane} input[type="search"]`)
  await type('alignment')
  check('A1 typing in the search box filters and opens the matching sections', await waitFor(`(() => { const d = [...document.querySelectorAll('${pane} details.card')]; return d.length > 0 && d.every((x) => x.open) && !!document.querySelector('#fmt-title-alignment') && !document.querySelector('#fmt-title-show') })()`, 3000))
  await type('zzz')
  check('A3 a search without match says so', await waitFor(`document.querySelector('${pane} .hint')?.textContent.includes('No matching settings')`, 3000))
  console.log(`  ${sectionCount} sections on the Visual tab`)

  // The Visual tab with every section open: the checker and the names again.
  await evaluate(`document.querySelector('${pane} input[type="search"]').value = '', document.querySelector('${pane} input[type="search"]').dispatchEvent(new Event('input', { bubbles: true })), true`)
  await focus(`${pane} .subtabs button:nth-child(1)`)
  await enter()
  await waitFor(`document.querySelector('${pane} .subtabs button:nth-child(1)')?.getAttribute('aria-selected') === 'true'`, 3000)
  await evaluate(openAll)
  await sleep(300)
  const visualNames = await evaluate(`[...document.querySelectorAll('${pane} input, ${pane} select, ${pane} button, ${pane} summary')].filter((e) => e.getClientRects().length).map((e) => e.tagName.toLowerCase() + ':' + (__a11y.name(e) || '?'))`)
  check('A3 every control of the Visual tab has an accessible name', visualNames.length > 10 && visualNames.every((n) => !n.endsWith(':?')), `${visualNames.length} controls`)
  await checker('Format pane, Visual tab (every section open)', pane)
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
