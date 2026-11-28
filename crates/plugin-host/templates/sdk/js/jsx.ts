// rekindle/jsx: UI written as JSX, drawn through `ui-tree` (needs `ui`).
//
//   import { createSignal } from 'rekindle/jsx';
//   import { modal } from 'rekindle/ui';
//
//   function Counter() {
//     const [n, setN] = createSignal(0);
//     return (
//       <modal title="Counter">
//         <button variant="primary" onPress={() => setN(n() + 1)}>Clicked {n()} times</button>
//       </modal>
//     );
//   }
//   modal(Counter);
//
// `rekindle build` compiles `.tsx` and `.jsx` files with Solid's compiler.
// Each element is a node of the host's tree, and when a signal changes, only
// the props and text that read it are sent again. Solid's rules apply:
// signals are functions (`n()`), and a component runs once, so props are read
// as `props.x` where they are used, not destructured.
//
// Open a view with `page`, `popout`, `modal` or `settingsExtra`
// (`rekindle/ui`), `settings.field`, `decorations.accessory`, or the `render`
// of a picker tab or profile section (`rekindle/slots`). `persisted` values
// and `settings.store` are reactive inside JSX. This module also has Solid's
// reactive primitives and control flow (`createSignal`, `For`, `Show`, ...),
// at the Solid version the SDK is built with.

import * as rawImport from 'rekindle:plugin/ui-tree@0.14.0';
import type { TreeEvent } from 'rekindle:plugin/ui-tree-handler@0.14.0';
// @ts-ignore: the build bundles Solid's client modules; the API is typed below.
import * as solid from 'solid-js';
// @ts-ignore: as above.
import { createRenderer } from 'solid-js/universal';
import { __registry, call, log, type Root, type View, wit } from 'rekindle';

const raw = wit(rawImport);
import { allocNode, apply, closeKind, toProp, type Op, type Prop, type PropValue, type RootKind } from 'rekindle/tree';
import type { JSX } from './jsx-runtime';

export type { JSX };

// ---- Solid's API, typed for the tree ----

export type Accessor<T> = () => T;
export type Setter<T> = (value: T | ((prev: T) => T)) => T;
export interface SignalOptions<T> {
  /** When two values count as the same, so setting one doesn't notify. `false` notifies on every set. */
  equals?: false | ((prev: T, next: T) => boolean);
}

export const createSignal: {
  <T>(): [get: Accessor<T | undefined>, set: Setter<T | undefined>];
  <T>(value: T, options?: SignalOptions<T>): [get: Accessor<T>, set: Setter<T>];
} = solid.createSignal;
export const createMemo: <T>(fn: (prev: T | undefined) => T, value?: T, options?: SignalOptions<T>) => Accessor<T> = solid.createMemo;
export const createEffect: <T>(fn: (prev: T | undefined) => T, value?: T) => void = solid.createEffect;
export const createRenderEffect: <T>(fn: (prev: T | undefined) => T, value?: T) => void = solid.createRenderEffect;
export const onCleanup: (fn: () => void) => void = solid.onCleanup;
export const onMount: (fn: () => void) => void = solid.onMount;
export const batch: <T>(fn: () => T) => T = solid.batch;
export const untrack: <T>(fn: () => T) => T = solid.untrack;

type Each<T> = readonly T[] | undefined | null | false;

/** A list, one child per item. Items are matched by identity, so a moved item keeps its nodes. */
export const For: <T>(props: { each: Each<T>; fallback?: JSX.Element; children: (item: T, index: Accessor<number>) => JSX.Element }) => JSX.Element = solid.For;
/** A list, one child per index. For lists of strings or numbers that change in place. */
export const Index: <T>(props: { each: Each<T>; fallback?: JSX.Element; children: (item: Accessor<T>, index: number) => JSX.Element }) => JSX.Element = solid.Index;
/** Its children while `when` is truthy, else `fallback`. */
export const Show: <T>(props: {
  when: T | undefined | null | false;
  fallback?: JSX.Element;
  children: JSX.Element | ((item: Accessor<NonNullable<T>>) => JSX.Element);
}) => JSX.Element = solid.Show;
/** The first `Match` whose `when` is truthy, else `fallback`. */
export const Switch: (props: { fallback?: JSX.Element; children: JSX.Element }) => JSX.Element = solid.Switch;
export const Match: <T>(props: { when: T | undefined | null | false; children: JSX.Element | ((item: Accessor<NonNullable<T>>) => JSX.Element) }) => JSX.Element =
  solid.Match;

// ---- The renderer ----

/** A node as the renderer keeps it, mirroring the host's. */
export class TreeNode {
  parent: TreeNode | undefined;
  readonly children: TreeNode[] = [];
  readonly listeners = new Map<string, (...args: never[]) => void>();
  /** Whether the plugin gave it an `id`. */
  named = false;

  constructor(
    readonly id: number,
    readonly component: string,
    /** Props and events left out: a popout drawn as a picker tab's column has no title. */
    readonly drop?: ReadonlySet<string>,
  ) {}
}

const nodes = new Map<number, TreeNode>();
const ops: Op[] = [];
/** Where the queued `set` and `listen` ops of a node are, so each node gets one of each per batch. */
const setAt = new Map<number, number>();
const listenAt = new Map<number, number>();
/** Taken out of their parent this call. Unless inserted again, they are removed when the ops go. */
const detached = new Set<TreeNode>();

/** The root components a view may return, and what they are drawn as elsewhere. */
const ROOTS = new Set(['popout', 'modal', 'page']);
const ON_A_COLUMN = new Set(['title', 'dismiss']);
/** The component of the root being opened: the first root component the view creates becomes it. */
let rootTag: string | undefined;

/** `onPress` is `press`; `maxHeight` is `max-height`. */
const kebab = (s: string) => s.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`);

function createNode(component: string): TreeNode {
  const want = rootTag;
  rootTag = undefined;
  let n: TreeNode;
  if (want && ROOTS.has(component) && component !== want) n = new TreeNode(allocNode(), want, want === 'column' ? ON_A_COLUMN : undefined);
  else n = new TreeNode(allocNode(), component);
  nodes.set(n.id, n);
  ops.push({ tag: 'create', val: [n.id, n.component] });
  return n;
}

function setNodeProp(n: TreeNode, name: string, value: unknown): void {
  if (name === 'key' || name === 'ref' || name === 'children') return;
  if (/^on[A-Z]/.test(name)) {
    const kind = kebab(name.slice(2)).slice(1);
    if (n.drop?.has(kind)) return;
    if (typeof value === 'function') n.listeners.set(kind, value as (...args: never[]) => void);
    else n.listeners.delete(kind);
    const at = listenAt.get(n.id);
    const listen: Op = { tag: 'listen', val: [n.id, [...n.listeners.keys()]] };
    if (at === undefined) listenAt.set(n.id, ops.push(listen) - 1);
    else ops[at] = listen;
    return;
  }
  const prop = kebab(name);
  if (n.drop?.has(prop)) return;
  if (prop === 'id') n.named = value !== undefined && value !== null;
  const v: PropValue = value === null ? { tag: 'unset' } : toProp(value as Prop);
  const at = setAt.get(n.id);
  if (at === undefined) {
    setAt.set(n.id, ops.push({ tag: 'set', val: [n.id, [[prop, v]]] }) - 1);
    return;
  }
  const props = (ops[at] as Extract<Op, { tag: 'set' }>).val[1];
  const i = props.findIndex(([k]) => k === prop);
  if (i < 0) props.push([prop, v]);
  else props[i] = [prop, v];
}

function insertChild(parent: TreeNode, n: TreeNode, anchor?: TreeNode): void {
  if (n.parent) n.parent.children.splice(n.parent.children.indexOf(n), 1);
  detached.delete(n);
  n.parent = parent;
  const at = anchor ? parent.children.indexOf(anchor) : -1;
  if (at < 0) parent.children.push(n);
  else parent.children.splice(at, 0, n);
  ops.push({ tag: 'insert', val: [parent.id, n.id, anchor?.id] });
}

function removeChild(parent: TreeNode, n: TreeNode): void {
  const i = parent.children.indexOf(n);
  if (i >= 0) parent.children.splice(i, 1);
  n.parent = undefined;
  detached.add(n);
}

const renderer = createRenderer({
  createElement: createNode,
  createTextNode(value: string): TreeNode {
    rootTag = undefined;
    const n = new TreeNode(allocNode(), '#text');
    nodes.set(n.id, n);
    ops.push({ tag: 'create', val: [n.id, '#text'] }, { tag: 'text', val: [n.id, value] });
    return n;
  },
  replaceText(n: TreeNode, value: string): void {
    ops.push({ tag: 'text', val: [n.id, value] });
  },
  isTextNode: (n: TreeNode) => n.component === '#text',
  setProperty: (n: TreeNode, name: string, value: unknown) => setNodeProp(n, name, value),
  insertNode: insertChild,
  removeNode: removeChild,
  getParentNode: (n: TreeNode) => n.parent,
  getFirstChild: (n: TreeNode) => n.children[0],
  getNextSibling: (n: TreeNode) => (n.parent ? n.parent.children[n.parent.children.indexOf(n) + 1] : undefined),
});

/** @internal What the compiled JSX calls. */
export const { effect, memo, createComponent, createElement, createTextNode, insertNode, insert, spread, setProp, mergeProps, use } = renderer;

/** Forget `n` and everything under it: the host freed them, or is about to. Queued ops on them are dropped. */
function forget(n: TreeNode): void {
  const gone = new Set<number>();
  const walk = (m: TreeNode) => {
    gone.add(m.id);
    nodes.delete(m.id);
    detached.delete(m);
    m.children.forEach(walk);
  };
  walk(n);
  const touches = (op: Op) => {
    switch (op.tag) {
      case 'insert':
        return gone.has(op.val[0]) || gone.has(op.val[1]);
      case 'remove':
        return gone.has(op.val);
      default:
        return gone.has(op.val[0]);
    }
  };
  const kept = ops.filter((op) => !touches(op));
  ops.length = 0;
  ops.push(...kept);
  reindex();
}

function reindex(): void {
  setAt.clear();
  listenAt.clear();
  ops.forEach((op, i) => {
    if (op.tag === 'set') setAt.set(op.val[0], i);
    if (op.tag === 'listen') listenAt.set(op.val[0], i);
  });
}

/** The most ops one `apply` may carry outside a user gesture. */
const CHUNK = 256;

/** Send the queued ops. The entry module calls this after every call into the plugin. */
export function flush(): void {
  for (const n of [...detached]) {
    if (n.parent) continue;
    ops.push({ tag: 'remove', val: n.id });
    forgetQuietly(n);
  }
  detached.clear();
  if (!ops.length) return;
  const batch = ops.splice(0);
  setAt.clear();
  listenAt.clear();
  for (let i = 0; i < batch.length; i += CHUNK) apply(batch.slice(i, i + CHUNK));
}

/** Forget a node the queued `remove` takes away, without dropping that op. */
function forgetQuietly(n: TreeNode): void {
  nodes.delete(n.id);
  n.children.forEach(forgetQuietly);
}

__registry.afterCall.push(flush);

// ---- Events ----

const prevEvents = __registry.treeEvents;
__registry.treeEvents = (batch: TreeEvent[]) => {
  const rest: TreeEvent[] = [];
  const mine: Array<[TreeNode, TreeEvent]> = [];
  for (const ev of batch) {
    const n = nodes.get(ev.node);
    if (n) mine.push([n, ev]);
    else rest.push(ev);
  }
  solid.batch(() => {
    for (const [n, ev] of mine) {
      const f = n.listeners.get(ev.kind) as ((...args: unknown[]) => void) | undefined;
      if (!f) continue;
      const info = { node: ev.node, kind: ev.kind, modifiers: ev.modifiers };
      try {
        if (ev.value.tag === 'none') f(info);
        else f(ev.value.val, info);
      } catch (e) {
        log.error(`the ${ev.kind} handler of a <${n.component}> threw: ${e instanceof Error && e.stack ? `${e}\n${e.stack}` : e}`);
      }
    }
  });
  return prevEvents ? prevEvents(rest) : { ui: [], rest };
};

// ---- Views ----

interface Open {
  root: TreeNode;
  kind: RootKind;
  dispose(): void;
  /** The surface id. A page's kind carries no discriminant, so it is keyed by this. */
  id?: string;
}

const open = new Map<number, Open>();

const prevClosed = __registry.treeClosed;
__registry.treeClosed = (root: number) => {
  const o = open.get(root);
  if (!o) return prevClosed?.(root);
  open.delete(root);
  o.dispose();
  forget(o.root);
};

/** The component of the root node a kind of root needs. */
function rootComponent(kind: RootKind): string {
  return kind.tag === 'popout' || kind.tag === 'modal' || kind.tag === 'page' ? kind.tag : 'column';
}

function close(o: Open): void {
  if (!open.delete(o.root.id)) return;
  o.dispose();
  flush();
  raw.close(o.root.id);
  ops.push({ tag: 'remove', val: o.root.id });
  forgetQuietly(o.root);
}

const big = (_: string, v: unknown) => (typeof v === 'bigint' ? v.toString() : v);
const sameKind = (a: RootKind, b: RootKind) => JSON.stringify(a, big) === JSON.stringify(b, big);

/**
 * Whether `o` holds the surface a new root of `kind`/`id` would take, so
 * opening it replaces `o`. Every kind but `page` carries its surface in the
 * variant (a popout's anchor, a picker tab's id), so `sameKind` tells them
 * apart; a page's is its `id`, and matching by kind alone would close every
 * other page too.
 */
function sameSurface(o: Open, kind: RootKind, id?: string): boolean {
  if (kind.tag === 'page') return o.kind.tag === 'page' && o.id === id;
  return sameKind(o.kind, kind);
}

/**
 * Open `view` as a root of `kind`. `id` is the root's `id`, which names its
 * surface in tests. A view returns the root's own component (`<popout>`,
 * `<modal>`, `<page>`) or its content. A picker tab's root is a column, so a
 * `<popout>` a view returns there is drawn as one, without its title.
 */
export function render(kind: RootKind, view: View, id?: string): Root {
  const tag = rootComponent(kind);
  if (tag === 'modal') {
    closeKind('modal');
    for (const o of [...open.values()]) if (o.kind.tag === 'modal') close(o);
  }
  for (const o of [...open.values()]) if (sameSurface(o, kind, id)) close(o);
  let root!: TreeNode;
  let dispose!: () => void;
  const handle: Root = {
    get node() {
      return root.id;
    },
    get open() {
      return open.has(root.id);
    },
    close() {
      const o = open.get(root.id);
      if (o) close(o);
    },
  };
  solid.createRoot((d: () => void) => {
    dispose = d;
    rootTag = tag;
    // A picker tab stays open: the user leaves it by picking another tab.
    const closeView = kind.tag === 'picker-tab' ? () => {} : () => handle.close();
    const out: unknown = (renderer.createComponent as (c: View, props: { close(): void }) => unknown)(view, { close: closeView });
    rootTag = undefined;
    if (out instanceof TreeNode && out.component === tag && !out.parent) root = out;
    else {
      root = createNode(tag);
      renderer.insert(root, () => out);
    }
  });
  if (id !== undefined && !root.named) setNodeProp(root, 'id', id);
  flush();
  try {
    call('ui-tree.open', () => raw.open(root.id, kind));
  } catch (e) {
    dispose();
    ops.push({ tag: 'remove', val: root.id });
    forgetQuietly(root);
    flush();
    throw e;
  }
  open.set(root.id, { root, kind, dispose, id });
  return handle;
}

__registry.views = {
  open: render,
  close(match) {
    for (const o of [...open.values()]) if (match(o.kind)) close(o);
  },
};

// ---- Reactive storage and settings ----

const signals = new Map<string, [Accessor<undefined>, Setter<undefined>]>();
function signal(key: string): [Accessor<undefined>, Setter<undefined>] {
  let s = signals.get(key);
  if (!s) {
    s = createSignal<undefined>(undefined, { equals: false });
    signals.set(key, s);
  }
  return s;
}
__registry.track = (key) => {
  if (solid.getListener()) signal(key)[0]();
};
__registry.changed = (key) => {
  signals.get(key)?.[1](undefined);
};
