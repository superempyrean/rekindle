// rekindle/tweaks: client tweaks rekindle maintains against each build
// (silent typing, always animate, no mosaic, ...; needs `tweaks`). A plugin
// can bundle a preset; a value the user set by hand wins ('user-locked').

import * as rawImport from 'rekindle:plugin/tweaks@0.14.0';
import { call, wit } from 'rekindle';

const raw = wit(rawImport);

export type TweakInfo = rawImport.TweakInfo;

export function all(): TweakInfo[] {
  return raw.all();
}

/** Set while your plugin is enabled (`'true'`, a choice, a number). */
export function set(id: string, value: string | boolean | number): void {
  call('tweaks.set', () => raw.set(id, String(value)));
}

export function reset(id: string): void {
  raw.reset(id);
}
