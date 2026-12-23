// Tests of the model settings helpers (src/lib/modelSettings.ts): when the Options dialog's model
// settings can be changed, the culture pickers, the calculation-group rule of discourage implicit
// measures and the compatibility level note. Run by `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { compatibilityNote, cultureOptions, discourageBlocker, modelSettingsBlocker, settingsMessage } from '../src/lib/modelSettings.ts'

test('the settings need an editable document', () => {
  assert.equal(modelSettingsBlocker(false, false), 'Open a file to change its model settings.')
  assert.equal(modelSettingsBlocker(true, false), 'This document cannot be edited: it has no local model.')
  assert.equal(modelSettingsBlocker(true, true), null)
})

test('culture pickers list the supported cultures and keep an unsupported current one', () => {
  assert.deepEqual(cultureOptions(['fr-FR', 'de-DE', 'en-US'], 'en-us'), ['de-DE', 'en-US', 'fr-FR'])
  assert.deepEqual(cultureOptions(['fr-FR', 'en-US'], 'x-custom'), ['x-custom', 'en-US', 'fr-FR'])
  assert.deepEqual(cultureOptions(['en-US'], null), ['en-US'])
})

test('a calculation group keeps implicit measures discouraged', () => {
  assert.equal(discourageBlocker({ discourageImplicitMeasures: true, hasCalculationGroups: true }), 'The model has a calculation group, which needs this option on.')
  assert.equal(discourageBlocker({ discourageImplicitMeasures: true, hasCalculationGroups: false }), null)
  assert.equal(discourageBlocker({ discourageImplicitMeasures: false, hasCalculationGroups: true }), null)
})

test('the compatibility note names the features and their levels', () => {
  const features = [
    { id: 'calculationGroups', description: 'calculation groups', minLevel: 1500, verified: false },
    { id: 'formatStringDefinition', description: 'dynamic format strings', minLevel: 1601, verified: true },
  ]
  assert.equal(
    compatibilityNote({ requiredCompatibilityLevel: 1601, compatibilityFeatures: features, raisableCompatibilityLevels: [1603, 1702] }),
    "The model's features need at least 1601: calculation groups (1500, unverified); dynamic format strings (1601). The level can only be raised.",
  )
  assert.equal(
    compatibilityNote({ requiredCompatibilityLevel: null, compatibilityFeatures: [], raisableCompatibilityLevels: [] }),
    'No feature DashCraft checks needs a higher level. It cannot be raised further.',
  )
})

test('the status line says whether the edit changed the file', () => {
  assert.equal(settingsMessage(true, 'Model culture'), 'Model culture updated.')
  assert.equal(settingsMessage(false, 'Model culture'), 'Model culture is already set.')
})
