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
// which node it was. `Panel` (`rekindle/ui`) is built on this module.

import * as raw from 'rekindle:plugin/ui-tree@0.12.0';
import * as ui from 'rekindle:plugin/ui@0.12.0';
import type { MessageRef, Span, Target, UiEvent, UiValue } from 'rekindle:plugin/types@0.12.0';
import type { TreeEvent } from 'rekindle:plugin/ui-tree-handler@0.12.0';
import { __registry, log } from 'rekindle';
import type { Element } from 'rekindle/elements';

export type RootKind = raw.RootKind;
export type PropValue = raw.PropValue;
export type Op = raw.Op;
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
  /** A rich-text span's click target, which the SDK follows when the span is pressed. */
  target?: Target;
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
  /** A rich-text span's click target. */
  target?: Target;
}

export function handleOf(id: number): Handle | undefined {
  const find = (m: Mounted): Mounted | undefined => (m.id === id ? m : m.children.map(find).find((x) => x));
  for (const [surface, s] of shown) {
    const m = find(s.root);
    if (m) {
      const h = m.node.props.id;
      return { surface, id: typeof h === 'string' ? h : undefined, component: m.node.component, props: m.node.props, target: m.node.target };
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

// ---- Element lists drawn as trees (panels, accessories, profile sections) ----

/** The surfaces element lists were shown under. */
const elementRoots = new Set<string>();

function elementNode(e: Element): Node {
  const withId = (id: string, n: Node): Node => ({ ...n, key: id, props: { ...n.props, id } });
  switch (e.tag) {
    case 'heading':
      return node('text', { variant: 'heading' }, [e.val]);
    case 'text':
      return node('text', {}, [e.val]);
    case 'rich-text':
      return node('text', {}, e.val.map(spanNode));
    case 'separator':
      return node('separator');
    case 'toggle':
      return withId(e.val.id, node('switch', { label: e.val.label, on: e.val.value }, [], ['change']));
    case 'slider': {
      const s = e.val;
      return withId(s.id, node('slider', { label: s.label, min: s.min, max: s.max, step: s.step, value: s.value }, [], ['change']));
    }
    case 'color-picker':
      return withId(e.val.id, node('color-picker', { label: e.val.label, value: e.val.value }, [], ['change']));
    case 'text-input': {
      const t = e.val;
      return withId(t.id, node('input', { label: t.label, value: t.value, placeholder: t.placeholder, variant: t.multiline ? 'multiline' : undefined }, [], ['input']));
    }
    case 'button': {
      const b = e.val;
      return withId(b.id, node('button', { label: b.label, icon: b.icon, variant: b.danger ? 'danger' : undefined }, [], ['press']));
    }
    case 'select':
      return withId(e.val.id, node('select', { label: e.val.label, options: e.val.options, selected: e.val.selected }, [], ['change']));
    case 'table':
      return withId(e.val.id, node('table', { label: e.val.label, columns: e.val.columns, rows: e.val.rows.flat() }, [], ['change']));
    case 'string-list':
      return withId(e.val.id, node('string-list', { label: e.val.label, items: e.val.items, placeholder: e.val.placeholder }, [], ['change']));
    case 'image':
      return node('image', { asset: e.val[0], width: e.val[1], height: e.val[2] });
    case 'user':
      return node('avatar', { user: e.val.toString() });
    case 'field':
      return node('field', { label: e.val[0], value: e.val[1] });
  }
}

/** A rich-text span as a `span` node, or a `#text` node if it has no style. A span with a target listens for `press`. */
function spanNode(s: Span): Node {
  const plain = !s.bold && !s.italic && !s.code && !s.color && !s.target;
  if (plain) return textNode(s.text);
  const n = node(
    'span',
    {
      bold: s.bold || undefined,
      italic: s.italic || undefined,
      code: s.code || undefined,
      token: s.color?.tag === 'token' ? s.color.val : undefined,
      color: s.color?.tag === 'rgba' ? s.color.val : undefined,
    },
    [s.text],
    s.target ? ['press'] : [],
  );
  return { ...n, target: s.target };
}

/** Do what pressing a span with a target does: open the link, or go to what it names. */
function follow(target: Target): void {
  if (target.tag === 'none' || target.tag === 'selection') return;
  if (target.tag === 'link') ui.openUrl(target.val);
  else ui.navigate(target);
}

/** @internal Show `elements` under a root at `surface`. */
export function showElements(surface: string, kind: RootKind, root: Node, elements: Element[]): void {
  elementRoots.add(surface);
  show(surface, kind, { ...root, children: elements.map(elementNode) });
}

/** The panel event a tree event on an element list's node stands for. */
function uiEventOf(ev: TreeEvent): UiEvent | 'ignored' | undefined {
  const h = handleOf(ev.node);
  if (!h || !elementRoots.has(h.surface)) return undefined;
  if (h.target && ev.kind === 'press') {
    try {
      follow(h.target);
    } catch (e) {
      log.warn(`couldn't follow a span's target: ${e}`);
    }
    return 'ignored';
  }
  if (h.id === undefined) return 'ignored';
  const v = ev.value;
  let value: UiValue | undefined;
  if (ev.kind === 'press') value = { tag: 'clicked' };
  else if (ev.kind === 'input' && v.tag === 'text' && h.component === 'input') value = { tag: 'text', val: v.val };
  else if (ev.kind === 'change') {
    if (v.tag === 'flag') value = { tag: 'toggled', val: v.val };
    else if (v.tag === 'number') value = { tag: 'number', val: v.val };
    else if (v.tag === 'color') value = { tag: 'color', val: v.val };
    else if (v.tag === 'index') value = { tag: 'selected', val: v.val };
    else if (v.tag === 'texts' && h.component === 'table') {
      const cols = h.props.columns;
      const width = Array.isArray(cols) && cols.length > 0 ? cols.length : 1;
      const rows: string[][] = [];
      for (let i = 0; i < v.val.length; i += width) rows.push(v.val.slice(i, i + width));
      value = { tag: 'rows', val: rows };
    } else if (v.tag === 'texts') value = { tag: 'items', val: v.val };
  }
  return value ? { surface: h.surface, element: h.id, value } : 'ignored';
}

__registry.treeEvents = (batch: TreeEvent[]) => {
  const ui: UiEvent[] = [];
  const rest: TreeEvent[] = [];
  for (const ev of batch) {
    const u = uiEventOf(ev);
    if (u === undefined) rest.push(ev);
    else if (u !== 'ignored') ui.push(u);
  }
  return { ui, rest };
};

__registry.treeClosed = (root: number) => {
  for (const [k, s] of shown) if (s.root.id === root) shown.delete(k);
};

/** @internal The accessory root kind of a message. */
export const accessory = (message: MessageRef): RootKind => ({ tag: 'accessory', val: message });
