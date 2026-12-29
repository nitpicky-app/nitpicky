// The list logic behind "Customize rules": rules.json (extension/public, the one list all three engines share) and the writer's
// overrides ({id: on}, only values that differ from the rule's default; settings.rs keeps the same). Plain functions, so a node test
// can run them (tests/rules.test.mjs).

export type Rule = {
  id: string; main?: boolean; group: string; name: string; description: string; default: boolean; apps: string[]; off_note?: string;
  example: { text: string; on: string; off: string };
};
export type Overrides = Record<string, boolean>;
export type Row = Rule & { desktop: boolean };

export const GROUPS = [
  ["checks", "Checks"],
  ["adds", "Extra fixes"],
  ["voice", "Keeps your voice"],
] as const;

export const effective = (r: Rule, o: Overrides): boolean => o[r.id] ?? r.default;
export const changed = (r: Rule, o: Overrides): boolean => effective(r, o) !== r.default;

/** The line under a voice rule that is off: what will now change. */
export const offNote = (r: Rule, o: Overrides): string | null => (r.group === "voice" && !effective(r, o) ? (r.off_note ?? null) : null);

/** How many listed rules differ from their defaults (an id the list lacks doesn't count). */
export const shown = (list: Rule[], o: Overrides): number => list.filter((r) => changed(r, o)).length;

/** Overrides after `id` is set: an unknown id is ignored, and a value equal to the default is not kept. */
export function setRule(list: Rule[], o: Overrides, id: string, on: boolean): Overrides {
  const r = list.find((x) => x.id === id);
  if (!r) return o;
  const { [id]: _, ...rest } = o;
  return on === r.default ? rest : { ...rest, [id]: on };
}

export const reset = (): Overrides => ({});

/** The rules the list opens with: the ones about how someone writes (`main` in rules.json) and `kept`, those the writer has changed. The rest say how
 *  the checking works inside: they are behind "Show all" and the search. */
export const inView = (list: Rule[], kept: string[]): Rule[] => list.filter((r) => r.main || kept.includes(r.id));

/** The groups with their rows, in rules.json's order, for a search (name or description, any case); a group with no rows is left out. */
export function grouped(list: Rule[], query: string): [string, Row[]][] {
  const q = query.trim().toLowerCase();
  const rows = list.filter((r) => !q || `${r.name} ${r.description}`.toLowerCase().includes(q)).map((r): Row => ({ ...r, desktop: r.apps.includes("desktop") }));
  return GROUPS.map(([id]): [string, Row[]] => [id, rows.filter((r) => r.group === id)]).filter(([, r]) => r.length > 0);
}
