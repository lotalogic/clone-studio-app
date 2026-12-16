/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

/**
 * The scene as data: the current tree, its rev, and the patch operations.
 * Pure (no DOM), so it runs under Node in the checks. Applying ops copies
 * only the path to each changed node, so untouched subtrees keep their
 * identity and the renderer can skip them.
 */
import type {Op, PatchMsg, SceneMsg, StageNode} from './protocol';

export type ApplyResult = {ok: true; root: StageNode | null} | {ok: false; error: string};

/** Rewrites the node `id` with `f` (null removes it). Returns undefined when `id` is not in the tree. */
function rewrite(
  node: StageNode,
  id: string,
  f: (n: StageNode) => StageNode | null,
): StageNode | null | undefined {
  if (node.id === id) return f(node);
  const kids = node.children;
  if (!kids) return undefined;
  for (let i = 0; i < kids.length; i++) {
    const r = rewrite(kids[i], id, f);
    if (r === undefined) continue;
    const next = kids.slice();
    if (r === null) next.splice(i, 1);
    else next[i] = r;
    return {...node, children: next} as StageNode;
  }
  return undefined;
}

export function applyOp(root: StageNode | null, op: Op): ApplyResult {
  if (!root) return {ok: false, error: `no scene for ${op.op}`};
  let out: StageNode | null | undefined;
  switch (op.op) {
    case 'set':
      out = rewrite(root, op.id, (n) => {
        const props: Record<string, unknown> = {...(n.props ?? {}), ...op.props};
        for (const [k, v] of Object.entries(op.props)) if (v === null) delete props[k];
        return {...n, props} as StageNode;
      });
      break;
    case 'replace':
      out = rewrite(root, op.id, () => op.node);
      break;
    case 'remove':
      out = rewrite(root, op.id, () => null);
      break;
    case 'append': {
      let missingBefore = false;
      out = rewrite(root, op.parent, (n) => {
        const kids = (n.children ?? []).slice();
        // An id already present is moved, not duplicated.
        const old = kids.findIndex((k) => k.id === op.node.id);
        if (old >= 0) kids.splice(old, 1);
        if (op.before === undefined) kids.push(op.node);
        else {
          const at = kids.findIndex((k) => k.id === op.before);
          if (at < 0) missingBefore = true;
          else kids.splice(at, 0, op.node);
        }
        return {...n, children: kids} as StageNode;
      });
      if (missingBefore) return {ok: false, error: `append: no child ${op.before} in ${op.parent}`};
      break;
    }
    default:
      return {ok: false, error: 'unknown op'};
  }
  if (out === undefined) {
    const id = op.op === 'append' ? op.parent : op.id;
    return {ok: false, error: `${op.op}: no node ${id}`};
  }
  return {ok: true, root: out};
}

export function applyOps(root: StageNode | null, ops: Op[]): ApplyResult {
  let cur = root;
  for (const op of ops) {
    const r = applyOp(cur, op);
    if (!r.ok) return r;
    cur = r.root;
  }
  return {ok: true, root: cur};
}

/** What the page does with a `patch`: apply it, or ask for the scene again. */
export type PatchOutcome = {kind: 'applied'} | {kind: 'stale'} | {kind: 'resync'; why: string};

/**
 * The page's copy of the session's scene. `rev` is -1 before the first
 * `scene`; a patch is applied only when its rev is exactly the next one.
 */
export class SceneStore {
  rev = -1;
  root: StageNode | null = null;
  title: string | undefined;

  onScene(m: SceneMsg) {
    this.rev = m.rev;
    this.root = m.root;
    this.title = m.title;
  }

  onPatch(m: PatchMsg): PatchOutcome {
    // An old patch arriving after a resynced scene is harmless: dropped.
    if (m.rev <= this.rev) return {kind: 'stale'};
    if (this.rev < 0 || m.rev !== this.rev + 1) return {kind: 'resync', why: `rev ${m.rev} after ${this.rev}`};
    const r = applyOps(this.root, m.ops);
    if (!r.ok) return {kind: 'resync', why: r.error};
    this.root = r.root;
    this.rev = m.rev;
    return {kind: 'applied'};
  }
}

/** Every node, depth first (for lookups and checks). */
export function* walk(node: StageNode | null): Generator<StageNode> {
  if (!node) return;
  yield node;
  for (const k of node.children ?? []) yield* walk(k);
}

export const findNode = (root: StageNode | null, id: string): StageNode | null => {
  for (const n of walk(root)) if (n.id === id) return n;
  return null;
};
