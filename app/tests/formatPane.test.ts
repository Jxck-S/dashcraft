import assert from 'node:assert/strict'
import { test } from 'node:test'
import { colorHex, formatSections, isSatisfied, shade, shownValue } from '../src/lib/formatPane.ts'

const p = (id: string, extra: Record<string, unknown> = {}) => {
  const [object, property] = id.split('.')
  return {
    id,
    object,
    property,
    tab: 'visual',
    section: object === 'legend' ? 'Legend' : 'Title',
    label: property,
    scope: 'objects',
    kind: 'bool',
    selector: 'none',
    status: 'implemented',
    family: object,
    ...extra,
  } as never
}

test('formatSections groups by section in order, by tab and search', () => {
  const props = [p('legend.show'), p('legend.position', { kind: 'enum' }), p('title.show', { tab: 'general' })]
  const visual = formatSections(props, 'visual')
  assert.deepEqual(
    visual.map((s) => [s.title, s.properties.length]),
    [['Legend', 2]],
  )
  assert.equal(formatSections(props, 'general')[0].title, 'Title')
  assert.equal(formatSections(props, 'visual', 'posit')[0].properties.length, 1)
  assert.deepEqual(formatSections(props, 'visual', 'nothing'), [])
})

test('shownValue and isSatisfied follow value, effective and default', () => {
  const show = p('legend.show', { default: true })
  const pos = p('legend.position', { requires: { property: 'show', value: true } })
  assert.equal(shownValue(show), true)
  assert.equal(isSatisfied(pos, [show, pos]), true)
  const hidden = p('legend.show', { default: true, value: false })
  assert.equal(isSatisfied(pos, [hidden, pos]), false)
  assert.equal(shownValue(p('legend.show', { effective: false, default: true })), false)
})

test('colorHex resolves hex and theme colors', () => {
  const theme = [{ colorId: 2, hex: '#118DFF', label: 'Theme color 1' }]
  assert.equal(colorHex('#aabbcc', theme), '#AABBCC')
  assert.equal(colorHex({ themeColor: 2, percent: 0 }, theme), '#118DFF')
  assert.equal(colorHex({ themeColor: 9 }, theme), null)
  assert.equal(colorHex(null, theme), null)
  assert.equal(shade('#808080', -0.5), '#404040')
  assert.equal(shade('#000000', 1), '#FFFFFF')
})
