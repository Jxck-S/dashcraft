// Object-level security (M11.5): a role's table and column settings as the Manage roles dialog
// shows them, the `security.role.setObjectPermission` parameters of a change, and the Data pane's
// model tree under View as without the objects the roles hide. No backend calls, so they are
// unit-tested with `node --test`.

import type { ModelTreeDto } from './bindings.ts'
import type { HiddenObjectsOut, ObjectPermissionParam, SecurityRoleOut, SetObjectPermissionParams, ViewAsOut } from './ops.gen.ts'

/** The settings the dialog offers, in menu order: `default` and `read` show the object, `none` hides it. */
export const OBJECT_PERMISSIONS: readonly { value: ObjectPermissionParam; label: string }[] = [
  { value: 'default', label: 'Default (visible)' },
  { value: 'read', label: 'Read' },
  { value: 'none', label: 'None (hidden)' },
]

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

function setting(value: string | null | undefined): ObjectPermissionParam {
  const v = (value ?? '').toLowerCase()
  return v === 'none' || v === 'read' ? v : 'default'
}

type RolePermissions = Pick<SecurityRoleOut, 'tablePermissions'> | null | undefined

function permissionOf(role: RolePermissions, table: string) {
  return role?.tablePermissions.find((p) => same(p.table, table)) ?? null
}

/** The role's object-level security on `table` itself. */
export function tableAccess(role: RolePermissions, table: string): ObjectPermissionParam {
  return setting(permissionOf(role, table)?.metadataPermission)
}

/** The role's object-level security on `column` of `table`. */
export function columnAccess(role: RolePermissions, table: string, column: string): ObjectPermissionParam {
  const entry = permissionOf(role, table)?.columnPermissions?.find((c) => same(c.column, column))
  return setting(entry?.metadataPermission)
}

/** How many objects of `table` the role hides (the table counts as one, else its hidden columns). */
export function securedCount(role: RolePermissions, table: string): number {
  if (tableAccess(role, table) === 'none') return 1
  return (permissionOf(role, table)?.columnPermissions ?? []).filter((c) => setting(c.metadataPermission) === 'none').length
}

/** The tables of which the role hides something, for the Tables list's marker. */
export function securedTables(role: RolePermissions): string[] {
  return (role?.tablePermissions ?? []).filter((p) => securedCount(role, p.table) > 0).map((p) => p.table)
}

/** `security.role.setObjectPermission` parameters setting `table` (when `column` is null) or one of its columns to `value`. */
export function objectPermissionParams(docId: string, role: string, table: string, column: string | null, value: ObjectPermissionParam): SetObjectPermissionParams {
  return column === null ? { docId, role, table, metadataPermission: value } : { docId, role, table, columnPermissions: [{ column, metadataPermission: value }] }
}

/** The status line after a change. */
export function objectPermissionMessage(role: string, table: string, column: string | null, value: ObjectPermissionParam): string {
  const object = column === null ? `'${table}'` : `'${table}'[${column}]`
  return value === 'none' ? `Role '${role}' no longer sees ${object}` : `Role '${role}' sees ${object}`
}

/** What the view's roles hide, or `null` when nothing (no view, or no object-level security). */
export function hiddenObjects(viewAs: Pick<ViewAsOut, 'active' | 'hiddenObjects'> | null | undefined): HiddenObjectsOut | null {
  const hidden = viewAs?.active ? (viewAs.hiddenObjects ?? null) : null
  if (!hidden || hidden.tables.length + hidden.columns.length + hidden.measures.length === 0) return null
  return hidden
}

/**
 * The model tree the Data pane shows under View as: without the tables, columns and measures the
 * roles' object-level security hides, nor the hierarchy levels on hidden columns (a hierarchy
 * left without levels goes too). The same tree when nothing is hidden.
 */
export function securedTree<T extends ModelTreeDto>(tree: T, viewAs: Pick<ViewAsOut, 'active' | 'hiddenObjects'> | null | undefined): T {
  const hidden = hiddenObjects(viewAs)
  if (!hidden) return tree
  const has = (list: readonly { table: string; name: string }[], table: string, name: string) => list.some((o) => same(o.table, table) && same(o.name, name))
  const tables = tree.tables
    .filter((t) => !hidden.tables.some((h) => same(h, t.name)))
    .map((t) => {
      const columns = t.columns.filter((c) => !has(hidden.columns, t.name, c.name))
      const measures = t.measures.filter((m) => !has(hidden.measures, t.name, m.name))
      const hierarchies = t.hierarchies
        .map((h) => ({ ...h, levels: h.levels.filter((l) => !has(hidden.columns, t.name, l.column)) }))
        .filter((h) => h.levels.length > 0)
      const unchanged =
        columns.length === t.columns.length &&
        measures.length === t.measures.length &&
        hierarchies.length === t.hierarchies.length &&
        hierarchies.every((h, i) => h.levels.length === t.hierarchies[i]?.levels.length)
      return unchanged ? t : { ...t, columns, measures, hierarchies }
    })
  const relationships = tree.relationships.filter((r) => tables.some((t) => same(t.name, r.fromTable)) && tables.some((t) => same(t.name, r.toTable)))
  return { ...tree, tables, relationships }
}
