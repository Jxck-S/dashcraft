// Tests of the user-defined function helpers (src/lib/functions.ts): the name and definition
// checks of the New/Edit function dialog and the `model.function.*` parameters. Run by `npm test`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { callersSummary, createParams, definitionError, draftOf, functionNameError, signature, updateParams } from '../src/lib/functions.ts'

const net = { name: 'Sales.Net', description: 'Net of an amount', expression: '(amount) => amount * 0.9', parameters: [{ name: 'amount' }] }

test('function names follow the DAX rules and are unique (any case) except for the function itself', () => {
  const list = [{ name: 'Sales.Net' }, { name: 'Twice' }]
  assert.equal(functionNameError('  ', list, null), 'Enter a name')
  assert.equal(functionNameError('Ratio', list, null), null)
  assert.equal(functionNameError('_Ratio.V2', list, null), null)
  for (const bad of ['1st', 'Net Amount', 'Sales.', 'Sales..Net', 'Net-Amount']) assert.match(functionNameError(bad, list, null) ?? '', /letters, digits/, bad)
  assert.equal(functionNameError('twice', list, null), "A function named 'twice' already exists")
  assert.equal(functionNameError('SALES.NET', list, 'Sales.Net'), null)
  assert.equal(functionNameError('Twice', list, 'Sales.Net'), "A function named 'Twice' already exists")
})

test('a definition needs parameters and a body', () => {
  assert.match(definitionError(' ') ?? '', /Enter a definition/)
  assert.match(definitionError('x * 2') ?? '', /parameters and a body/)
  assert.equal(definitionError('() => 1'), null)
  assert.equal(definitionError('(x : SCALAR NUMERIC VAL) =>\n\tx * 2'), null)
})

test('create parameters trim the name and leave out an empty description', () => {
  assert.deepEqual(createParams('d1', { name: ' Twice ', description: ' ', expression: '(x) => x * 2' }), { docId: 'd1', name: 'Twice', expression: '(x) => x * 2' })
  assert.deepEqual(createParams('d1', { name: 'Twice', description: 'Doubles', expression: '(x) => x * 2' }), {
    docId: 'd1',
    name: 'Twice',
    expression: '(x) => x * 2',
    description: 'Doubles',
  })
  assert.deepEqual(draftOf(null), { name: '', description: '', expression: '(x) => x' })
  assert.deepEqual(draftOf({ ...net, description: null }), { name: 'Sales.Net', description: '', expression: '(amount) => amount * 0.9' })
})

test('update parameters carry only what changed; an empty description clears it', () => {
  assert.equal(updateParams('d1', net, draftOf(net)), null)
  assert.deepEqual(updateParams('d1', net, { ...draftOf(net), name: 'Sales.NetAmount ' }), { docId: 'd1', function: 'Sales.Net', name: 'Sales.NetAmount' })
  assert.deepEqual(updateParams('d1', net, { ...draftOf(net), expression: '(amount) => amount * 0.8', description: '' }), {
    docId: 'd1',
    function: 'Sales.Net',
    expression: '(amount) => amount * 0.8',
    description: null,
  })
})

test('signature and callers summary', () => {
  assert.equal(signature(net), 'Sales.Net(amount)')
  assert.equal(signature({ name: 'Pi', parameters: [] }), 'Pi()')
  assert.equal(callersSummary([]), null)
  assert.equal(callersSummary(undefined), null)
  assert.equal(callersSummary([{ location: "measure 'Sales'[Net]" }]), "measure 'Sales'[Net] calls it")
  assert.equal(callersSummary([{ location: "measure 'Sales'[Net]" }, { location: "column 'Sales'[Half]" }]), "measure 'Sales'[Net] and 1 more call it")
})
