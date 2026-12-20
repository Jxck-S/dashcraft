// M11.4 / M11.5 roles check of the desktop app (Windows, WebView2): Modeling → Manage roles opens the
// Manage roles dialog with Acme's roles; New creates 'Untitled' (one undo step), the Role name
// field renames it, the rule builder sets its Stores filter (compiled to DAX), a DAX syntax error
// is kept with a warning, members are kept as text, picking another role while an edit applies
// keeps the role the edit started on, object security hides Customers[Email] and a
// duplicate name is refused in place; View as the new role hides Email in the Data pane; Delete
// removes it and Ctrl+Z brings it back; Ctrl+S writes roles/Region East.tmdl while the other role
// files stay as they were.
//
//   (cd app && npx tauri build --debug --no-bundle)
//   node scripts/app-checks/roles.mjs [path/to/dashcraft-app.exe]
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { CTRL, js, launch, reporter, root, sleep, title } from './cdp.mjs'

const { check, finish } = reporter()
const dialog = (name) => `document.querySelector(${js(`[role="dialog"][aria-label="${name}"]`)})`
const roles = `[...(${dialog('Manage roles')}?.querySelectorAll('input[name="role"]') ?? [])].map((r) => r.value)`
const qatUndo = `(document.querySelector('.qat button[aria-label="Undo"]')?.title ?? '')`
const status = `(${dialog('Manage roles')}?.querySelector('.status')?.textContent ?? '')`
const alert = `(${dialog('Manage roles')}?.querySelector('[role="alert"]')?.textContent ?? '')`
const note = `([...(${dialog('Manage roles')}?.querySelectorAll('[role="note"]') ?? [])].map((n) => n.textContent).join(' '))`
const current = `(${dialog('Manage roles')}?.querySelector('.current code')?.textContent ?? '')`
const nameField = `document.querySelector('#role-name')`
const tab = (label) => `[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === ${js(label)})`
const ribbonButton = (label) => `[...document.querySelectorAll('.ribbon .btn')].find((b) => b.querySelector('.label')?.textContent.trim() === ${js(label)})`
const menuItem = (label) => `[...document.querySelectorAll('.menu [role="menuitem"]')].find((b) => b.querySelector('.text')?.textContent === ${js(label)})`
const button = (label) => `[...${dialog('Manage roles')}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${js(label)})`
const radio = (name, value) => `${dialog('Manage roles')}.querySelector(${js(`input[name="${name}"][value="${value}"]`)})`

let session
try {
  session = await launch(9355)
  const { evaluate, waitFor, key, type, copy } = session
  const rolesDir = join(copy, 'AcmeOutfitters.SemanticModel', 'definition', 'roles')
  const fixture = (name) => readFileSync(join(root, 'reference', 'examples', 'acme-outfitters', 'AcmeOutfitters.SemanticModel', 'definition', 'roles', name), 'utf8')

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
  const choose = (selector, value) =>
    evaluate(`(() => { const s = ${selector}; s.value = ${js(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return s.value === ${js(value)} })()`)
  const openRoles = async () => {
    await evaluate(`${tab('Modeling')}?.click(), true`)
    return (await ribbonCommand('security', 'Manage roles')) && (await waitFor(`!!${dialog('Manage roles')}`, 5000))
  }
  const closeRoles = async () => {
    await click(button('Close'))
    return waitFor(`!${dialog('Manage roles')}`, 5000)
  }

  check('the document opens', await waitFor(`${title}.includes('AcmeOutfitters')`, 60000))
  check('Modeling → Manage roles opens the dialog', await openRoles())
  check('it lists the model roles', await waitFor(`${roles}.join('|') === 'Region West|Store Manager|Customer Privacy'`, 5000), JSON.stringify(await evaluate(roles)))
  check('the first role is selected', await waitFor(`${nameField}?.value === 'Region West'`, 5000), await evaluate(`${nameField}?.value`))

  // New, rename.
  check('New is clicked', await click(button('New')))
  check('New creates Untitled', await waitFor(`${roles}.includes('Untitled') && ${nameField}.value === 'Untitled'`, 10000), JSON.stringify(await evaluate(roles)))
  check('QAT Undo names it', await waitFor(`${qatUndo}.includes("New role 'Untitled'")`, 5000), await evaluate(qatUndo))
  check('the title is marked', await waitFor(`${title}.includes('*')`, 5000))
  await fill(nameField, 'Region East')
  check('the Role name field renames it', await waitFor(`${roles}.includes('Region East') && !${roles}.includes('Untitled')`, 10000), JSON.stringify(await evaluate(roles)))
  check('QAT Undo names the rename', await waitFor(`${qatUndo}.includes("Rename role 'Untitled' to 'Region East'")`, 5000), await evaluate(qatUndo))

  // The rule builder.
  await click(radio('role-table', 'Stores'))
  check('Stores has no filter yet and the rule builder shows', await waitFor(`${current} === '' && !!${dialog('Manage roles')}.querySelector('select[aria-label="Column of rule 1"]')`, 5000))
  check('the column is chosen', await choose(`${dialog('Manage roles')}.querySelector('select[aria-label="Column of rule 1"]')`, 'Region'))
  check('the condition is chosen', await choose(`${dialog('Manage roles')}.querySelector('select[aria-label="Condition of rule 1"]')`, 'equals'))
  await fill(`${dialog('Manage roles')}.querySelector('input[aria-label="Value of rule 1"]')`, 'East')
  check('Apply compiles the rule to DAX', await waitFor(`${current} === 'Stores[Region] = "East"'`, 10000), `${await evaluate(current)} ${await evaluate(alert)}`)
  check('the Stores table is marked filtered', await evaluate(`!!${radio('role-table', 'Stores')}.parentElement.querySelector('[aria-label="Filtered"]')`))
  check('QAT Undo names the filter edit', await waitFor(`${qatUndo}.includes("Edit filter of role 'Region East' on 'Stores'")`, 5000), await evaluate(qatUndo))

  // A DAX syntax error is kept with a warning.
  await click(radio('role-table', 'Products'))
  await click(radio('filter-mode', 'dax'))
  await fill(`document.querySelector('#role-dax')`, 'Products[Category] = ', false)
  await click(button('Apply filter'))
  check('a DAX syntax error is kept with a warning', await waitFor(`${note}.length > 0 && ${current}.trim() === 'Products[Category] ='`, 10000), `${await evaluate(note)} / ${await evaluate(current)} / ${await evaluate(alert)}`)
  await click(button('Clear filter'))
  check('Clear filter removes it', await waitFor(`${current} === '' && ${status}.includes('Cleared')`, 10000), await evaluate(status))

  // Members as text.
  await fill(`document.querySelector('#role-members')`, 'east.manager@acme.example', false)
  await click(button('Apply members'))
  check('members are kept as text', await waitFor(`${status}.includes('1 member')`, 10000), `${await evaluate(status)} ${await evaluate(alert)}`)

  // Picking another role while an edit applies keeps the role the edit started on.
  await evaluate(`(() => { const f = document.querySelector('#role-members'); f.value = 'east.manager@acme.example\\neast.lead@acme.example'; f.dispatchEvent(new Event('input', { bubbles: true })); return true })()`)
  await sleep(100)
  check(
    'Region West is clicked while Apply members runs',
    await evaluate(`(() => { const b = ${button('Apply members')}; if (!b || b.disabled) return false; b.click(); ${radio('role', 'Region West')}.click(); return true })()`),
  )
  check('the members edit applies to Region East', await waitFor(`${status}.includes("Role 'Region East' has 2 members")`, 10000), `${await evaluate(status)} ${await evaluate(alert)}`)
  check(
    'Region East stays selected with its own fields',
    await evaluate(
      `${radio('role', 'Region East')}.checked && !${radio('role', 'Region West')}.checked && ${nameField}.value === 'Region East' && document.querySelector('#role-members').value.includes('east.lead@acme.example')`,
    ),
    `${await evaluate(`${nameField}.value`)} / ${await evaluate(`document.querySelector('#role-members').value`)}`,
  )

  // Object-level security (M11.5): hide Customers[Email] from the role.
  const olsSelect = (label) =>
    `(() => { const l = [...${dialog('Manage roles')}.querySelectorAll('.access label')].find((x) => x.textContent.trim() === ${js(label)}); return l ? document.getElementById(l.htmlFor) : null })()`
  await click(radio('role-table', 'Customers'))
  check('object security lists the columns', await waitFor(`!!${olsSelect('Email')} && !!${olsSelect("Table 'Customers'")}`, 5000))
  check('Email is set to None', await choose(olsSelect('Email'), 'none'))
  check('the column is hidden from the role', await waitFor(`${status}.includes("no longer sees 'Customers'[Email]")`, 10000), `${await evaluate(status)} ${await evaluate(alert)}`)
  check('the Customers table is marked', await evaluate(`!!${radio('role-table', 'Customers')}.parentElement.querySelector('[aria-label="Object security"]')`))
  check('QAT Undo names the object security edit', await waitFor(`${qatUndo}.includes("Edit object security of role 'Region East' on 'Customers'")`, 5000), await evaluate(qatUndo))

  // A duplicate name is refused in place.
  await fill(nameField, 'region west', false)
  check('a duplicate name is refused in place', await waitFor(`(document.querySelector('#role-name-error')?.textContent ?? '').includes('already exists')`, 5000))
  await key('Enter', 'Enter', 13)
  await sleep(300)
  check('Enter does not rename', await evaluate(`${roles}.includes('Region East')`))
  await fill(nameField, 'Region East', false)
  check('the dialog closes', await closeRoles())

  // View as lists the new role.
  await evaluate(`${tab('Modeling')}?.click(), true`)
  check('Modeling → View as opens', (await ribbonCommand('security', 'View as')) && (await waitFor(`!!${dialog('View as roles')}`, 5000)))
  check('View as lists Region East', await waitFor(`[...${dialog('View as roles')}.querySelectorAll('.roles .name')].some((n) => n.textContent === 'Region East')`, 5000))
  await click(`[...${dialog('View as roles')}.querySelectorAll('.roles .name')].find((n) => n.textContent === 'Region East').parentElement.querySelector('input')`)
  await click(`[...${dialog('View as roles')}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'OK')`)
  const stopViewing = `[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Stop viewing')`
  check('View as Region East applies', await waitFor(`!${dialog('View as roles')} && !!${stopViewing}`, 15000))
  // The Data pane leaves out what the role hides.
  const customers = `[...document.querySelectorAll('[role="tree"] > li')].find((li) => li.querySelector('.table-row .name')?.textContent === 'Customers')`
  await evaluate(`(() => { const li = ${customers}; if (li && li.getAttribute('aria-expanded') !== 'true') li.querySelector('.twisty').click(); return true })()`)
  const fields = `[...(${customers}?.querySelectorAll('ul .name') ?? [])].map((n) => n.textContent)`
  check('the Data pane hides Customers[Email] under View as', await waitFor(`${fields}.includes('Segment') && !${fields}.includes('Email')`, 10000), JSON.stringify(await evaluate(fields)))
  await click(stopViewing)
  check('Stop viewing shows it again', await waitFor(`!${stopViewing} && ${fields}.includes('Email')`, 15000), JSON.stringify(await evaluate(fields)))

  // Delete, then undo.
  check('Manage roles opens again', await openRoles())
  await click(radio('role', 'Region East'))
  await click(button('Delete'))
  check('Delete asks first', await waitFor(`!!${button('Delete role')}`, 5000))
  await click(button('Delete role'))
  check('Delete removes the role', await waitFor(`${roles}.join('|') === 'Region West|Store Manager|Customer Privacy'`, 10000), JSON.stringify(await evaluate(roles)))
  check('QAT Undo names the delete', await waitFor(`${qatUndo}.includes('Undo Delete role')`, 5000), await evaluate(qatUndo))
  await closeRoles()
  await evaluate(`document.activeElement?.blur(), true`)
  await key('z', 'KeyZ', 90, CTRL)
  check('Ctrl+Z brings it back', await waitFor(`${qatUndo}.includes('Edit role') || ${qatUndo}.includes('Edit filter') || ${qatUndo}.includes('Rename role') || ${qatUndo}.includes('Edit object security')`, 10000), await evaluate(qatUndo))
  check('Manage roles lists it again', (await openRoles()) && (await waitFor(`${roles}.includes('Region East')`, 10000)), JSON.stringify(await evaluate(roles)))
  await closeRoles()

  await evaluate(`document.activeElement?.blur(), true`)
  await key('s', 'KeyS', 83, CTRL)
  check('Ctrl+S saves', await waitFor(`!${title}.includes('*')`, 15000))
  await sleep(300)
  const file = join(rolesDir, 'Region East.tmdl')
  const saved = existsSync(file) ? readFileSync(file, 'utf8') : ''
  check('the new role is saved as a role file', /^role 'Region East'\r?\n\tmodelPermission: read\r?\n/.test(saved), saved.slice(0, 200))
  check('with its filter and member', saved.includes('tablePermission Stores = Stores[Region] = "East"') && saved.includes('east.manager@acme.example') && !saved.includes('tablePermission Products'), saved)
  check('and its object-level security', /\ttablePermission Customers\r?\n\r?\n\t\tcolumnPermission Email\r?\n\t\t\tmetadataPermission: none\r?\n/.test(saved), saved)
  check('Region West.tmdl is unchanged', readFileSync(join(rolesDir, 'Region West.tmdl'), 'utf8') === fixture('Region West.tmdl'))
  check('Store Manager.tmdl is unchanged', readFileSync(join(rolesDir, 'Store Manager.tmdl'), 'utf8') === fixture('Store Manager.tmdl'))
  check('Customer Privacy.tmdl is unchanged', readFileSync(join(rolesDir, 'Customer Privacy.tmdl'), 'utf8') === fixture('Customer Privacy.tmdl'))
} catch (e) {
  check('no error', false, e.message)
} finally {
  session?.close()
}
finish()
