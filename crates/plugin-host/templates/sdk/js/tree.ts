// rekindle/tree: UI as a tree of nodes the host keeps (`ui-tree`, needs `ui`).
//
//   import { node, show } from 'rekindle/tree';
//   show('faces', { tag: 'settings-extra' },
//     node('column', {}, [
//       node('text', { variant: 'heading' }, ['Faces']),
//       node('button', { id: 'smile', label: '(^_^)', variant: 'ghost' }, [], ['press']),
//     ]));
//
// `show` opens a root, or brings the one open under the same key in line
// with a new description: it compares the two and sends only the ops that
// change the host's tree. Nodes with a `key` keep their identity when they
// move. Events arrive at the plugin's `onTreeEvents`; `handleOf(node)` says
// which node it was. A view that changes as the plugin's state does is JSX
// (`rekindle/jsx`).

import * as rawImport from 'rekindle:plugin/ui-tree@0.14.0';
import type { TreeEvent } from 'rekindle:plugin/ui-tree-handler@0.14.0';
import { __registry, log, wit } from 'rekindle';

const raw = wit(rawImport);

export type RootKind = rawImport.RootKind;
export type PropValue = rawImport.PropValue;
export type Op = rawImport.Op;
export type { TreeEvent };

/** A prop as the SDK takes it: a plain value, or `undefined` to unset it. */
export type Prop = boolean | number | string | string[] | { r: number; g: number; b: number; a: number } | undefined;

/** A description of a node. */
export interface Node {
  component: string;
  key?: string;
  props: Record<string, Prop>;
  /** The content of a `#text` node. */
  text?: string;
  children: Node[];
  listens: string[];
}

/** A node of `component`. A string child is a `#text` node. */
export function node(component: string, props: Record<string, Prop> & { key?: string } = {}, children: Array<Node | string> = [], listens: string[] = []): Node {
  const { key, ...rest } = props;
  return {
    component,
    key: key === undefined ? undefined : String(key),
    props: rest,
    children: children.map((c) => (typeof c === 'string' ? textNode(c) : c)),
    listens,
  };
}

/** A `#text` node. */
export function textNode(text: string): Node {
  return { component: '#text', props: {}, text, children: [], listens: [] };
}

/** @internal A prop as the contract carries it. */
export function toProp(v: Prop): PropValue {
  if (v === undefined) return { tag: 'unset' };
  if (typeof v === 'boolean') return { tag: 'flag', val: v };
  if (typeof v === 'number') return { tag: 'number', val: v };
  if (typeof v === 'string') return { tag: 'text', val: v };
  if (Array.isArray(v)) return { tag: 'texts', val: v };
  return { tag: 'color', val: v };
}

const same = (a: Prop, b: Prop) => JSON.stringify(a) === JSON.stringify(b);

interface Mounted {
  id: number;
  node: Node;
  children: Mounted[];
}

interface Shown {
  kind: RootKind;
  root: Mounted;
}

let next = 1;

/** @internal A node id no other node of this plugin has. */
export function allocNode(): number {
  return next++;
}
const shown = new Map<string, Shown>();

function mount(n: Node, ops: Op[]): Mounted {
  const id = next++;
  ops.push({ tag: 'create', val: [id, n.component] });
  if (n.component === '#text') ops.push({ tag: 'text', val: [id, n.text ?? ''] });
  const props = Object.entries(n.props).filter(([, v]) => v !== undefined);
  if (props.length) ops.push({ tag: 'set', val: [id, props.map(([k, v]) => [k, toProp(v)])] });
  if (n.listens.length) ops.push({ tag: 'listen', val: [id, n.listens] });
  const children = n.children.map((c) => {
    const m = mount(c, ops);
    ops.push({ tag: 'insert', val: [id, m.id, undefined] });
    return m;
  });
  return { id, node: { ...n, children: [] }, children };
}

function patch(old: Mounted, n: Node, ops: Op[]): Mounted {
  const id = old.id;
  if (n.component === '#text' && old.node.text !== n.text) ops.push({ tag: 'text', val: [id, n.text ?? ''] });
  const set: Array<[string, PropValue]> = [];
  for (const [k, v] of Object.entries(n.props)) if (!same(old.node.props[k], v)) set.push([k, toProp(v)]);
  for (const k of Object.keys(old.node.props)) if (!(k in n.props) && old.node.props[k] !== undefined) set.push([k, { tag: 'unset' }]);
  if (set.length) ops.push({ tag: 'set', val: [id, set] });
  if (old.node.listens.join() !== n.listens.join()) ops.push({ tag: 'listen', val: [id, n.listens] });
  const children = patchChildren(id, old.children, n.children, ops);
  return { id, node: { ...n, children: [] }, children };
}

function patchChildren(parent: number, old: Mounted[], children: Node[], ops: Op[]): Mounted[] {
  const left: Array<Mounted | undefined> = [...old];
  const fits = (m: Mounted | undefined, n: Node) => m !== undefined && m.node.component === n.component && m.node.key === n.key;
  const fresh = new Set<number>();
  const out = children.map((n, i) => {
    const at = n.key !== undefined ? left.findIndex((m) => fits(m, n)) : fits(left[i], n) ? i : -1;
    const m = at >= 0 ? left[at] : undefined;
    if (m) {
      left[at] = undefined;
      return patch(m, n, ops);
    }
    const made = mount(n, ops);
    fresh.add(made.id);
    return made;
  });
  for (const m of left) if (m) ops.push({ tag: 'remove', val: m.id });
  const kept = out.filter((m) => !fresh.has(m.id)).map((m) => m.id);
  const oldKept = old.map((m) => m.id).filter((id) => kept.includes(id));
  const inOrder = kept.every((id, i) => oldKept[i] === id);
  const firstFresh = out.findIndex((m) => fresh.has(m.id));
  const freshLast = firstFresh < 0 || out.slice(firstFresh).every((m) => fresh.has(m.id));
  const append = inOrder && freshLast ? out.filter((m) => fresh.has(m.id)) : out;
  for (const m of append) ops.push({ tag: 'insert', val: [parent, m.id, undefined] });
  return out;
}

/** @internal Send ops to the host in one pply. */
export function apply(ops: Op[]): void {
  if (!ops.length) return;
  try {
    raw.apply(ops);
  } catch (e) {
    const p = (e as { payload?: unknown } | null)?.payload;
    if (Array.isArray(p)) {
      log.warn(`ui-tree refused op ${p[0]} (${p[1]}): ${JSON.stringify(ops[p[0]], (_, v) => (typeof v === 'bigint' ? v.toString() : v))}`);
      throw new Error(`ui-tree.apply: ${p[1]}`);
    }
    throw e;
  }
}

/** Open `root` as a surface of `kind` under `surface`, or bring the one open there in line with it. */
export function show(surface: string, kind: RootKind, root: Node): number {
  const was = shown.get(surface);
  const ops: Op[] = [];
  if (was && JSON.stringify(was.kind, big) === JSON.stringify(kind, big) && was.root.node.component === root.component) {
    const m = patch(was.root, root, ops);
    shown.set(surface, { kind, root: m });
    apply(ops);
    return m.id;
  }
  if (was) {
    shown.delete(surface);
    raw.close(was.root.id);
    ops.push({ tag: 'remove', val: was.root.id });
  }
  const m = mount(root, ops);
  apply(ops);
  try {
    raw.open(m.id, kind);
  } catch (e) {
    apply([{ tag: 'remove', val: m.id }]);
    const p = (e as { payload?: unknown } | null)?.payload;
    throw new Error(`ui-tree.open: ${typeof p === 'string' ? p : e}`);
  }
  shown.set(surface, { kind, root: m });
  return m.id;
}

const big = (_: string, v: unknown) => (typeof v === 'bigint' ? v.toString() : v);

/** Close the root open under `surface` and free its nodes. */
export function close(surface: string): void {
  const s = shown.get(surface);
  if (!s) return;
  shown.delete(surface);
  raw.close(s.root.id);
  apply([{ tag: 'remove', val: s.root.id }]);
}

/** Close every open root of this kind (`'modal'`, ...). */
export function closeKind(tag: RootKind['tag']): void {
  for (const [k, s] of [...shown]) if (s.kind.tag === tag) close(k);
}

/** The root open under `surface`, if any. */
export function rootOf(surface: string): number | undefined {
  return shown.get(surface)?.root.id;
}

/** A node the SDK showed: its root's surface key, its `id`, component and props. */
export interface Handle {
  surface: string;
  id?: string;
  component: string;
  props: Record<string, Prop>;
}

export function handleOf(id: number): Handle | undefined {
  const find = (m: Mounted): Mounted | undefined => (m.id === id ? m : m.children.map(find).find((x) => x));
  for (const [surface, s] of shown) {
    const m = find(s.root);
    if (m) {
      const h = m.node.props.id;
      return { surface, id: typeof h === 'string' ? h : undefined, component: m.node.component, props: m.node.props };
    }
  }
  return undefined;
}

/** The components this host draws, each with the variants it draws. */
export function components(): Array<[string, string[]]> {
  return raw.components();
}

/** The icon names this host draws. */
export function icons(): string[] {
  return raw.icons();
}

__registry.treeClosed = (root: number) => {
  for (const [k, s] of shown) if (s.root.id === root) shown.delete(k);
};
