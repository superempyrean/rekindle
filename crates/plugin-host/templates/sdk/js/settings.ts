// rekindle/settings: your plugin's settings, declared as a schema in
// package.json and kept by the client, which renders the settings page and
// validates every value (no capability; works in the render isolate too).
//
//   "rekindle": {
//     "settings": [
//       { "key": "keywords", "type": "string-list", "label": "Keywords", "default": ["rekindle"] },
//       { "key": "tint", "type": "toggle", "label": "Tint the row", "default": false }
//     ]
//   }
//
//   const words = settings.store.keywords;   // string[]
//   settings.store.tint = true;
//   settings.onChange('tint', () => refresh());
//
// `store` holds each setting by key. `rekindle build` types it from the
// schema in `.rekindle/settings.d.ts`, which the tsconfig's `include` has to
// list: a toggle is a boolean, a select the union of its options, a
// string-list a `string[]`, and so on. Assigning to it calls `set`. Inside
// JSX, a binding that reads `store.tint` updates when the user changes it.
//
// Types: toggle, select, slider, number, text, secret, color, keybind,
// string-list, table, users, channels, guilds, custom. A secret is text the
// settings page masks, such as an API key; read it with `text`. A custom
// setting has no value: it is a place in the page that `field(key, view)`
// draws (needs `ui`). Changes arrive in `onSettingsChanged(key)`
// (and `onChange` callbacks); renders re-run by themselves.

import * as rawImport from 'rekindle:plugin/settings@0.14.0';
import type { Color } from 'rekindle:plugin/types@0.14.0';
import { __registry, call, RekindleError, views, type Root, type View, wit } from 'rekindle';

const raw = wit(rawImport);

export type SettingValue = rawImport.SettingValue;

/**
 * The plugin's settings by key. Empty here: the build's
 * `.rekindle/settings.d.ts` adds a property per setting in the schema.
 */
export interface Settings {}

/** The value `store` gives for `v`: a select's option, the rest as they are. */
function fromValue(key: string, v: SettingValue | undefined): unknown {
  if (v === undefined) return undefined;
  if (v.tag === 'selected') return __registry.schema.find((s) => s.key === key)?.options?.[v.val] ?? v.val;
  if (v.tag === 'ids') return [...v.val];
  return v.val;
}

/** `value` as the setting `key`'s kind of value, from the schema. */
function toValue(key: string, value: unknown): SettingValue | boolean | number | string | string[] {
  const spec = __registry.schema.find((s) => s.key === key);
  switch (spec?.type) {
    case 'select': {
      const i = spec.options?.indexOf(value as string) ?? -1;
      if (i < 0) throw new RekindleError('settings.store', 'invalid', `\`${key}\` has no option ${JSON.stringify(value)}`);
      return { tag: 'selected', val: i };
    }
    case 'keybind':
      return { tag: 'keybind', val: value as string };
    case 'color':
      return { tag: 'color', val: value as Color };
    case 'table':
      return { tag: 'rows', val: value as string[][] };
    case 'users':
    case 'channels':
    case 'guilds':
      return { tag: 'ids', val: BigUint64Array.from(value as Array<bigint | number>, (n) => BigInt(n)) };
    default:
      return value as boolean | number | string | string[];
  }
}

/** Each setting's value by key; assigning one sets it (validated, as `set` is). */
export const store: Settings = new Proxy({} as Record<string, unknown>, {
  get: (_, key) => {
    if (typeof key !== 'string') return undefined;
    __registry.track?.(`setting\u0000${key}`);
    return fromValue(key, raw.get(key));
  },
  set: (_, key, value) => {
    if (typeof key !== 'string') return false;
    set(key, toValue(key, value));
    return true;
  },
  has: (_, key) => typeof key === 'string' && raw.keys().includes(key),
  ownKeys: () => raw.keys(),
  getOwnPropertyDescriptor: (_, key) =>
    typeof key === 'string' && raw.keys().includes(key)
      ? { enumerable: true, configurable: true, writable: true, value: fromValue(key, raw.get(key)) }
      : undefined,
}) as unknown as Settings;

/**
 * Draw the custom setting `key` in your generated settings page, under its
 * label and description, with `view`, a JSX component.
 *
 *   { "key": "preview", "type": "custom", "label": "Preview" }
 *   settings.field('preview', () => <text>{settings.store.greeting}, world</text>);
 */
export function field(key: string, view: View): Root {
  return views().open({ tag: 'settings-field', val: key }, view);
}

/** The current value (the schema default if the user never changed it). */
export function get(key: string): SettingValue | undefined {
  return raw.get(key);
}

/**
 * Set from code (validated against the schema; fires `onSettingsChanged`
 * once the current call returns). Booleans, numbers, strings and string
 * arrays convert to the matching value; pass a `SettingValue` for the rest.
 */
export function set(key: string, value: SettingValue | boolean | number | string | string[]): void {
  const v: SettingValue =
    typeof value === 'boolean'
      ? { tag: 'boolean', val: value }
      : typeof value === 'number'
        ? { tag: 'number', val: value }
        : typeof value === 'string'
          ? { tag: 'text', val: value }
          : Array.isArray(value)
            ? { tag: 'items', val: value }
            : value;
  call('settings.set', () => raw.set(key, v));
}

/** All keys in the schema. */
export function keys(): string[] {
  return raw.keys();
}

/** Call `handler(key)` when `key` changes, before `onSettingsChanged`. */
export function onChange(key: string, handler: (key: string) => void): void {
  __registry.settings.set(key, handler);
}

/** A toggle (`false` if unset or not a toggle). */
export function bool(key: string): boolean {
  const v = raw.get(key);
  return v?.tag === 'boolean' ? v.val : false;
}

export function number(key: string): number | undefined {
  const v = raw.get(key);
  return v?.tag === 'number' ? v.val : undefined;
}

/** A text or keybind setting (`''` if unset). */
export function text(key: string): string {
  const v = raw.get(key);
  return v?.tag === 'text' || v?.tag === 'keybind' ? v.val : '';
}

/** A select's chosen index. */
export function selected(key: string): number {
  const v = raw.get(key);
  return v?.tag === 'selected' ? v.val : 0;
}

export function color(key: string): Color | undefined {
  const v = raw.get(key);
  return v?.tag === 'color' ? v.val : undefined;
}

/** A string-list. */
export function items(key: string): string[] {
  const v = raw.get(key);
  return v?.tag === 'items' ? v.val : [];
}

/** A table's rows. */
export function rows(key: string): string[][] {
  const v = raw.get(key);
  return v?.tag === 'rows' ? v.val : [];
}

/** A users / channels / guilds picker's ids. */
export function ids(key: string): bigint[] {
  const v = raw.get(key);
  return v?.tag === 'ids' ? [...v.val] : [];
}
