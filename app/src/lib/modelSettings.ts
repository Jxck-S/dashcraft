// Pure helpers of the model settings (M11.10): the CURRENT FILE → Regional settings and Model pages of
// the Options dialog (`model.settings.get` / `model.settings.update`). No backend calls, so they are
// unit-tested with `node --test`.

import type { ModelSettingsOut } from './ops.gen.ts'

/** Why the settings cannot be changed now, or `null` when they can. */
export function modelSettingsBlocker(hasDocument: boolean, editable: boolean): string | null {
  if (!hasDocument) return 'Open a file to change its model settings.'
  if (!editable) return 'This document cannot be edited: it has no local model.'
  return null
}

/** The cultures a picker offers: the supported ones sorted, plus the current one when it is not supported. */
export function cultureOptions(supported: readonly string[], current: string | null | undefined): string[] {
  const sorted = [...supported].sort((a, b) => a.localeCompare(b, 'en'))
  if (current && !sorted.some((c) => c.toLowerCase() === current.toLowerCase())) sorted.unshift(current)
  return sorted
}

/** Why "Discourage implicit measures" cannot be turned off, or `null` when it can. */
export function discourageBlocker(settings: Pick<ModelSettingsOut, 'discourageImplicitMeasures' | 'hasCalculationGroups'>): string | null {
  if (settings.discourageImplicitMeasures && settings.hasCalculationGroups) return 'The model has a calculation group, which needs this option on.'
  return null
}

/** The line under the compatibility level: what the model's features need. */
export function compatibilityNote(settings: Pick<ModelSettingsOut, 'requiredCompatibilityLevel' | 'compatibilityFeatures' | 'raisableCompatibilityLevels'>): string {
  const features = settings.compatibilityFeatures.map((f) => `${f.description} (${f.minLevel}${f.verified ? '' : ', unverified'})`)
  const needs = settings.requiredCompatibilityLevel == null ? 'No feature DashCraft checks needs a higher level.' : `The model's features need at least ${settings.requiredCompatibilityLevel}: ${features.join('; ')}.`
  const raise = settings.raisableCompatibilityLevels.length === 0 ? ' It cannot be raised further.' : ' The level can only be raised.'
  return needs + raise
}

/** The status line after `model.settings.update`. */
export function settingsMessage(changed: boolean, what: string): string {
  return changed ? `${what} updated.` : `${what} is already set.`
}
