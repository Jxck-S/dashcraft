// Tests of the translations' pure helpers (src/lib/translations.ts): the objects the Translations
// dialog lists, the `model.translation.set` parameters of an edit, culture names, and the Data
// pane's captions and display folders when View as shows a culture. Run by `npm test`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ModelTreeDto, TableDto } from '../src/lib/bindings.ts'
import { treeTables } from '../src/lib/model.ts'
import type { TranslatableObjectOut, TranslationOut } from '../src/lib/ops.gen.ts'
import { viewAsLabel } from '../src/lib/perspectives.ts'
import {
  captionCount,
  captionOf,
  captionTooltip,
  cultureNameError,
  objectLabel,
  propertiesOf,
  translatedValue,
  translationIndex,
  translationParams,
  viewTranslations,
  visibleObjects,
} from '../src/lib/translations.ts'

const translations: TranslationOut[] = [
  { kind: 'model', name: 'Model', caption: 'Modelo' },
  { kind: 'table', name: 'Orders', caption: 'Pedidos' },
  { kind: 'measure', table: 'Orders', name: 'Total Sales', caption: 'Vendas totais', displayFolder: 'Vendas' },
  { kind: 'column', table: 'Orders', name: 'Region', caption: 'Região', description: 'Onde' },
  { kind: 'level', table: 'Date', hierarchy: 'Calendar', name: 'Year', caption: 'Ano' },
]

const objects: TranslatableObjectOut[] = [
  { kind: 'model', name: 'Model', hasDisplayFolder: false },
  { kind: 'table', name: 'Orders', hasDisplayFolder: false },
  { kind: 'column', table: 'Orders', name: 'Region', hasDisplayFolder: true },
  { kind: 'column', table: 'Orders', name: 'Order Key', hidden: true, hasDisplayFolder: true },
  { kind: 'measure', table: 'Orders', name: 'Total Sales', hasDisplayFolder: true },
  { kind: 'hierarchy', table: 'Date', name: 'Calendar', hasDisplayFolder: true },
  { kind: 'level', table: 'Date', hierarchy: 'Calendar', name: 'Year', hasDisplayFolder: false },
]

test('captions are found by object, ignoring case, and only non-blank ones count', () => {
  const index = translationIndex([...translations, { kind: 'column', table: 'Orders', name: 'Amount', caption: '  ' }])
  assert.equal(captionOf(index, 'table', null, 'orders'), 'Pedidos')
  assert.equal(captionOf(index, 'measure', 'ORDERS', 'total sales'), 'Vendas totais')
  assert.equal(captionOf(index, 'level', 'Date', 'Year', 'calendar'), 'Ano')
  // The same name in another hierarchy, kind or table has no caption.
  assert.equal(captionOf(index, 'level', 'Date', 'Year', 'Fiscal'), null)
  assert.equal(captionOf(index, 'column', 'Orders', 'Total Sales'), null)
  assert.equal(captionOf(index, 'column', 'Orders', 'Amount'), null)
  assert.equal(captionOf(null, 'table', null, 'Orders'), null)
  assert.equal(captionTooltip('Region', 'Região'), 'Name: Region')
  assert.equal(captionTooltip('Region', null), null)
})

test('the view translates only while it shows a culture', () => {
  assert.equal(viewTranslations({ active: true, culture: 'pt-PT', translations })?.size, 5)
  assert.equal(viewTranslations({ active: true, culture: null, translations: null }), null)
  assert.equal(viewTranslations({ active: false, culture: 'pt-PT', translations }), null)
  assert.equal(viewAsLabel({ roles: [], userName: null, perspective: null, culture: 'pt-PT' }), "culture 'pt-PT'")
  assert.equal(viewAsLabel({ roles: ['West'], userName: null, perspective: 'Sales', culture: 'pt-PT' }), "West · perspective 'Sales' · culture 'pt-PT'")
})

test('an edit sets one property of the object it is about, blank clearing it', () => {
  const level = objects[6]
  assert.deepEqual(translationParams('d1', 'pt-PT', level, 'caption', 'Ano'), { docId: 'd1', culture: 'pt-PT', table: 'Date', hierarchy: 'Calendar', level: 'Year', caption: 'Ano' })
  assert.deepEqual(translationParams('d1', 'pt-PT', objects[0], 'description', ' '), { docId: 'd1', culture: 'pt-PT', description: null })
  assert.deepEqual(translationParams('d1', 'pt-PT', objects[1], 'caption', 'Pedidos'), { docId: 'd1', culture: 'pt-PT', table: 'Orders', caption: 'Pedidos' })
  assert.deepEqual(translationParams('d1', 'pt-PT', objects[4], 'displayFolder', 'Vendas'), { docId: 'd1', culture: 'pt-PT', table: 'Orders', measure: 'Total Sales', displayFolder: 'Vendas' })
  assert.deepEqual(propertiesOf(objects[1]), ['caption', 'description'])
  assert.deepEqual(propertiesOf(objects[4]), ['caption', 'description', 'displayFolder'])
  assert.equal(objectLabel(level), "'Date'[Calendar] › Year")
  assert.equal(objectLabel(objects[4]), "'Orders'[Total Sales]")
})

test('the grid lists the objects matching the search, untranslated ones or hidden ones on request', () => {
  const index = translationIndex(translations)
  const names = (list: TranslatableObjectOut[]) => list.map((o) => o.name)
  assert.deepEqual(names(visibleObjects(objects, index, '', false, false)), ['Model', 'Orders', 'Region', 'Total Sales', 'Calendar', 'Year'])
  assert.deepEqual(names(visibleObjects(objects, index, '', false, true)).length, 7)
  assert.deepEqual(names(visibleObjects(objects, index, '', true, true)), ['Order Key', 'Calendar'])
  // A search finds translations too.
  assert.deepEqual(names(visibleObjects(objects, index, 'vendas', false, false)), ['Total Sales'])
  assert.deepEqual(names(visibleObjects(objects, index, 'date', false, false)), ['Calendar', 'Year'])
  assert.equal(translatedValue(index, objects[2], 'description'), 'Onde')
  assert.equal(translatedValue(index, objects[5], 'caption'), '')
  assert.equal(captionCount({ translations }, objects), 5)
})

test('a new culture needs a language tag the model does not have', () => {
  const cultures = [{ name: 'pt-PT' }]
  assert.equal(cultureNameError('de-DE', cultures), null)
  assert.equal(cultureNameError('zh-Hans-CN', cultures), null)
  assert.match(cultureNameError('PT-pt', cultures) ?? '', /already has/)
  assert.match(cultureNameError('', cultures) ?? '', /Enter/)
  assert.match(cultureNameError('Portuguese (Portugal)', cultures) ?? '', /not a culture name/)
  assert.match(cultureNameError('p-PT', cultures) ?? '', /not a culture name/)
})

test('the Data pane sorts and searches by caption and uses translated display folders', () => {
  const column = (id: number, name: string, displayFolder: string | null = null) => ({ id, name, kind: 'data', hidden: false, displayFolder }) as unknown as TableDto['columns'][number]
  const measure = (id: number, name: string, displayFolder: string | null = null) => ({ id, name, hidden: false, displayFolder }) as unknown as TableDto['measures'][number]
  const orders = {
    id: 1,
    name: 'Orders',
    hidden: false,
    columns: [column(2, 'Amount'), column(3, 'Region')],
    measures: [measure(4, 'Total Sales', 'Sales')],
    hierarchies: [],
  } as unknown as TableDto
  const tree = { tables: [orders], relationships: [], expressions: [] } as unknown as ModelTreeDto
  const index = translationIndex(translations)
  const plain = treeTables(tree, '', false)[0]
  assert.deepEqual(
    plain.nodes.map((n) => (n.kind === 'folder' ? `folder ${n.name}` : n.field.item.name)),
    ['folder Sales', 'Amount', 'Region'],
  )
  const translated = treeTables(tree, '', false, translationIndex([...translations, { kind: 'column', table: 'Orders', name: 'Amount', caption: 'Valor' }]))[0]
  // Sorted by caption: Região before Valor; the measure sits in its translated folder.
  assert.deepEqual(
    translated.nodes.map((n) => (n.kind === 'folder' ? `folder ${n.name}` : n.field.item.name)),
    ['folder Vendas', 'Region', 'Amount'],
  )
  assert.deepEqual(
    treeTables(tree, 'regiã', false, index)[0].fields.map((f) => f.item.name),
    ['Region'],
  )
  assert.deepEqual(
    treeTables(tree, 'pedidos', false, index)[0].fields.length,
    3,
  )
  assert.equal(treeTables(tree, 'pedidos', false).length, 0)
})
