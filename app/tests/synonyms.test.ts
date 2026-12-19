// Tests of the Q&A synonyms' pure helpers (src/lib/synonyms.ts): the Properties pane's Synonyms
// fields per culture, the terms of a field's text and the `model.synonyms.set` parameters of an
// edit. Run by `npm test`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ModelSynonymsOut, SynonymCultureOut } from '../src/lib/ops.gen.ts'
import { XML_REASON, formatSynonyms, parseSynonyms, synonymFields, synonymsMessage, synonymsOf, synonymsParams } from '../src/lib/synonyms.ts'

const enUS: SynonymCultureOut = {
  name: 'en-US',
  editable: true,
  entities: [
    { key: 'stores', kind: 'table', table: 'Stores', terms: [], synonyms: ['store', 'shops'] },
    { key: 'stores.region', kind: 'column', table: 'Stores', field: 'Region', terms: [], synonyms: ['area'] },
    { key: 'stores.region_2', kind: 'column', table: 'Stores', field: 'Region', terms: [], synonyms: ['Area', 'territory'] },
    { key: 'orders.total_sales', kind: 'measure', table: 'Orders', field: 'Total Sales', terms: [], synonyms: ['revenue'] },
    { key: 'stores.gone', table: 'Stores', field: 'Gone', terms: [], synonyms: ['old'] },
  ],
}

test('parses and formats a field: commas, blanks and repeats', () => {
  assert.deepEqual(parseSynonyms(' shops,outlets , ,Shops,  branch office '), ['shops', 'outlets', 'branch office'])
  assert.deepEqual(parseSynonyms(''), [])
  assert.equal(formatSynonyms(['shops', 'outlets']), 'shops, outlets')
})

test("finds an object's synonyms across its entities, by kind", () => {
  assert.deepEqual(synonymsOf(enUS, { table: 'stores' }), ['store', 'shops'])
  assert.deepEqual(synonymsOf(enUS, { table: 'Stores', column: 'region' }), ['area', 'territory'])
  assert.deepEqual(synonymsOf(enUS, { table: 'Orders', measure: 'Total Sales' }), ['revenue'])
  assert.deepEqual(synonymsOf(enUS, { table: 'Orders', column: 'Total Sales' }), [])
  assert.deepEqual(synonymsOf(enUS, { table: 'Stores', column: 'Gone' }), ['old'])
})

test('lists one field per culture, the default culture first', () => {
  const xml: SynonymCultureOut = { name: 'fr-FR', editable: false, entities: [] }
  const data: ModelSynonymsOut = { defaultCulture: 'en-US', cultures: [xml, enUS] }
  assert.deepEqual(synonymFields(data, { table: 'Stores' }), [
    { key: 'en-us', culture: 'en-US', label: 'Synonyms (en-US)', value: 'store, shops', disabledReason: null },
    { key: 'fr-fr', culture: 'fr-FR', label: 'Synonyms (fr-FR)', value: '', disabledReason: XML_REASON },
  ])
  assert.deepEqual(synonymFields({ defaultCulture: 'en-US', cultures: [enUS] }, { table: 'Stores' }), [
    { key: 'en-us', culture: 'en-US', label: 'Synonyms', value: 'store, shops', disabledReason: null },
  ])
  assert.deepEqual(synonymFields(null, { table: 'Stores' }), [])
})

test('offers the missing default culture, which the first edit adds', () => {
  assert.deepEqual(synonymFields({ cultures: [] }, { table: 'Stores' }), [{ key: 'en-us', culture: null, label: 'Synonyms', value: '', disabledReason: null }])
  const fields = synonymFields({ defaultCulture: 'de-DE', cultures: [enUS] }, { table: 'Stores' })
  assert.deepEqual(
    fields.map((f) => [f.culture, f.label]),
    [
      [null, 'Synonyms (de-DE)'],
      ['en-US', 'Synonyms (en-US)'],
    ],
  )
})

test('builds the model.synonyms.set parameters and the status line', () => {
  assert.deepEqual(synonymsParams('d1', { culture: null }, { table: 'Orders', measure: 'Total Sales' }, 'revenue, turnover,'), {
    docId: 'd1',
    culture: null,
    table: 'Orders',
    column: null,
    measure: 'Total Sales',
    synonyms: ['revenue', 'turnover'],
  })
  assert.deepEqual(synonymsParams('d1', { culture: 'en-US' }, { table: 'Stores' }, '').synonyms, [])
  assert.equal(synonymsMessage({ table: 'Orders', measure: 'Total Sales' }, 'en-US', 2), "Set 2 synonyms of 'Orders'[Total Sales] (en-US)")
  assert.equal(synonymsMessage({ table: 'Stores' }, null, 0), "Removed the synonyms of 'Stores'")
})
