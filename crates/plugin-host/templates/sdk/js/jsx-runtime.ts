// The JSX types for `"jsxImportSource": "rekindle"`. The build compiles JSX
// with Solid's compiler into calls to `rekindle/jsx`, so this module has no
// code of its own.

import type { IntrinsicElements as Components } from './components';
import type { TreeNode } from './jsx';

export namespace JSX {
  /** What a component returns: nodes, text, nothing, a list of them or a function that returns one. */
  export type Element = TreeNode | string | number | boolean | null | undefined | Element[] | (() => Element);
  export interface IntrinsicElements extends Components {}
  export interface ElementChildrenAttribute {
    children: {};
  }
}
