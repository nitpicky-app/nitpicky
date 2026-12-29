// The boxes turned off in Settings ("Never check this box"). A box is its app plus its AutomationId, else its class plus its name
// (win/src/policy.rs BoxId). Plain functions, so a node test can run them (tests/boxes.test.mjs).

import { appLabel } from "./apps.ts";

export type Box = { app: string; automation_id: string; class: string; name: string };
export type BoxRow = { app: string; what: string; box: Box };

/// How a row names a box: "box Body" (an id) or "Edit box named Subject" (class and name).
export const boxLabel = (b: Box): { app: string; what: string } => ({ app: appLabel(b.app)!, what: b.automation_id ? `box ${b.automation_id}` : `${b.class} box named ${b.name}` });

/// Every box on the list, sorted, whose app or name has `query` (any case).
export function boxRows(list: Box[], query = ""): BoxRow[] {
  const q = query.trim().toLowerCase();
  return list
    .map((box) => ({ ...boxLabel(box), box }))
    .filter((r) => `${r.app} ${r.what}`.toLowerCase().includes(q))
    .sort((a, b) => a.app.localeCompare(b.app) || a.what.localeCompare(b.what));
}

/// The undo: the list without `box` (that box is checked again; its siblings stay off).
export const checkAgain = (list: Box[], box: Box): Box[] => list.filter((b) => !(b.app === box.app && b.automation_id === box.automation_id && b.class === box.class && b.name === box.name));
