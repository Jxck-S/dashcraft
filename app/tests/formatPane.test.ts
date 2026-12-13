import assert from 'node:assert/strict'
import { test } from 'node:test'
import { activeCoverage, colorHex, coverageKey, coverageOf, createEditQueue, enumIndex, enumPlaceholder, formatSections, isSatisfied, shade, shownValue, uncoveredCards } from '../src/lib/formatPane.ts'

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

const catalog = (properties: unknown[], supported = true) => ({ visualType: 'lineChart', supported, fonts: [], themeColors: [], properties }) as never

test('uncoveredCards drops covered properties, keeps uncovered entries and dataPoint selectors', () => {
  const coverage = coverageOf(
    coverageKey('p', 'v'),
    catalog([
      p('legend.show'),
      p('labels.color'),
      p('dataPoint.fill', { selector: 'perMeasure', series: [{ label: 'Sales', selector: { metadata: 'Sum(Orders.Sales)' } }] }),
    ]),
  )
  const prop = (name: string) => ({ label: name, value: 'x', tooltip: name, mono: false })
  const cards = [
    { name: 'legend', label: 'Legend', entries: [{ selector: null, properties: [prop('show')] }] },
    { name: 'labels', label: 'Data labels', entries: [{ selector: null, properties: [prop('color'), prop('labelPosition')] }] },
    {
      name: 'dataPoint',
      label: 'Data colors',
      entries: [
        { selector: 'metadata: Sum(Orders.Sales)', properties: [prop('fill')] },
        { selector: 'metadata: Sum(Orders.Cost)', properties: [prop('fill')] },
        { selector: 'data: [Region = West]', properties: [prop('fill')] },
      ],
    },
  ]
  const shown = uncoveredCards(cards, coverage)
  assert.deepEqual(
    shown.map((c) => [c.name, c.entries.map((e) => [e.selector, e.properties.map((x) => x.tooltip)])]),
    [
      ['labels', [[null, ['labelPosition']]]],
      [
        'dataPoint',
        [
          ['metadata: Sum(Orders.Cost)', ['fill']],
          ['data: [Region = West]', ['fill']],
        ],
      ],
    ],
  )
  assert.equal(uncoveredCards(cards, null), cards)
  assert.equal(coverageOf('k', catalog([], false)), null)
})

test('activeCoverage only applies to the visual it was loaded for while the pane is mounted', () => {
  const c = coverageOf(coverageKey('p', 'v'), catalog([p('legend.show')]))
  assert.equal(activeCoverage(c, coverageKey('p', 'v'), true), c)
  assert.equal(activeCoverage(c, coverageKey('p', 'group1'), true), null)
  assert.equal(activeCoverage(c, coverageKey('p', 'v'), false), null)
  assert.equal(activeCoverage(c, null, true), null)
})

test('enumIndex matches text case-insensitively and enumPlaceholder names unlisted values', () => {
  const pos = p('legend.position', { kind: 'enum', options: [{ value: 'Top', label: 'Top' }, { value: 'RightCenter', label: 'Right center' }] })
  assert.equal(enumIndex(pos, 'rightcenter'), 1)
  assert.equal(enumIndex(pos, 'Sideways'), -1)
  assert.equal(enumIndex(pos, undefined), -1)
  assert.equal(enumPlaceholder(undefined), 'Auto')
  assert.equal(enumPlaceholder('Sideways'), 'Sideways (not listed)')
  assert.equal(enumPlaceholder(3), '3 (not listed)')
})
test('createEditQueue runs an edit queued during another one, in order, after a failure too', async () => {
  const log: string[] = []
  const pending: number[] = []
  const errors: unknown[] = []
  const q = createEditQueue(
    (n) => pending.push(n),
    (e) => errors.push(e),
  )
  let release!: () => void
  const first = q.run(async () => {
    log.push('font size start')
    await new Promise<void>((r) => (release = r))
    log.push('font size end')
    throw new Error('rejected')
  })
  // The switch click lands while the font-size edit is still in flight.
  const second = q.run(async () => {
    log.push('switch')
  })
  await Promise.resolve()
  assert.equal(q.pending, 2)
  assert.deepEqual(log, ['font size start'])
  release()
  await Promise.all([first, second])
  assert.deepEqual(log, ['font size start', 'font size end', 'switch'])
  assert.equal(q.pending, 0)
  assert.deepEqual(pending, [1, 2, 1, 0])
  assert.equal(errors.length, 1, 'the failure is reported, not swallowed')
})
