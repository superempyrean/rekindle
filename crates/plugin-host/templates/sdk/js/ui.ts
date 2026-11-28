// rekindle/ui: pages, modals, popouts, the settings page's extras, palette
// commands, keybinds, toasts, notices, images and navigation (needs `ui`).
//
// A page, modal or popout is a view, a JSX component, so write it in a .tsx
// file. It draws from signals and settings, and the client gets only what
// changed:
//
//   const [count, setCount] = createSignal(0);
//   ui.page('main', () => (
//     <page title="Counter">
//       <text>{count()} clicks</text>
//       <button label="Add one" onPress={() => setCount(count() + 1)} />
//     </page>
//   ));
//
// Slots (menus, buttons) are `rekindle/slots`; badges and accessories
// `rekindle/decorations`; slash commands `rekindle/commands`.

import * as rawImport from 'rekindle:plugin/ui@0.14.0';
import type { Target } from 'rekindle:plugin/types@0.14.0';
import { __registry, call, u64, views, type Id, type Root, type View, wit } from 'rekindle';

const raw = wit(rawImport);
import { on } from 'rekindle/elements';

export { on, uiValue } from 'rekindle/elements';
export { span, token, rgba } from 'rekindle';
export type { Root, View } from 'rekindle';
export * as slots from 'rekindle/slots';
export type ToastKind = rawImport.ToastKind;
export type UiError = rawImport.UiError;

/** The `onUi` surface of your notice's button (element `button`). */
export const NOTICE = 'notice';

/** Where a popout opens beside its anchor. */
export type Placement = 'above' | 'below' | 'start' | 'end';

/**
 * Open your page `id` beside your generated settings, in rekindle's
 * settings. `view` returns a `<page title="...">`. Opening it again with the
 * same id gives it a new view.
 */
export function page(id: string, view: View): Root {
  return views().open({ tag: 'page' }, view, id);
}

/**
 * Open `view` in a popout beside one of your slot items
 * (`slots.chatBar.add(...)` returns one). It opens only during a user
 * gesture, such as the click on that item. Opening it again replaces the
 * one open there. A bar item's `popout` field opens one on every click.
 */
export function popout(anchor: { readonly slot: string; readonly id: string }, view: View, placement: Placement = 'above'): Root {
  return views().open({ tag: 'popout', val: [anchor.slot, anchor.id, placement] }, view, anchor.id);
}

/**
 * Open `view` as a modal dialog. A plugin has one modal open at a time, and
 * it opens only during a user gesture. `id` names its surface in tests.
 */
export function modal(view: View, id?: string): Root {
  return views().open({ tag: 'modal' }, view, id);
}

/**
 * Draw `view` under your generated settings page, for what the schema
 * can't express (a preview, a "test" button).
 */
export function settingsExtra(view: View): Root {
  return views().open({ tag: 'settings-extra' }, view, 'settings-extra');
}

/**
 * Add an entry to the command palette. Choosing it calls `run`, if given,
 * and then `onCommand(id)`.
 */
export function registerCommand(id: string, title: string, run?: () => void): void {
  raw.registerCommand(id, title);
  if (run) __registry.command.set(id, run);
}

export function unregisterCommand(id: string): void {
  raw.unregisterCommand(id);
  __registry.command.delete(id);
}

/**
 * A client keybind (Settings > Keybinds), user-rebindable, active only while
 * the client window has focus. `defaultKeys` like `'Ctrl+Shift+K'`. A press
 * calls `run`, if given, then `onKeybind(id)`.
 */
export function registerKeybind(id: string, label: string, defaultKeys?: string, run?: () => void): void {
  call('ui.registerKeybind', () => raw.registerKeybind(id, label, defaultKeys));
  if (run) __registry.keybind.set(id, run);
}

export function unregisterKeybind(id: string): void {
  raw.unregisterKeybind(id);
  __registry.keybind.delete(id);
}

/**
 * Show another avatar and/or banner for `user` on this client (registered
 * image ids). Nothing is sent: everyone else still sees theirs. Pass
 * `undefined` for both to show theirs again.
 */
export function setProfileArt(user: Id, avatar?: string, banner?: string): void {
  const art = avatar === undefined && banner === undefined ? undefined : { avatar, banner };
  call('ui.setProfileArt', () => raw.setProfileArt(u64(user), art));
}

/** Keep the client window above other windows (until the plugin unloads). */
export function setWindowOnTop(onTop: boolean): void {
  call('ui.setWindowOnTop', () => raw.setWindowOnTop(onTop));
}

/** The client window's opacity, 0.3 to 1 (until the plugin unloads). */
export function setWindowOpacity(opacity: number): void {
  call('ui.setWindowOpacity', () => raw.setWindowOpacity(opacity));
}

/** A transient notice (rate-limited by the client: a few per 10 s). */
export function toast(text: string, kind: ToastKind = 'info'): void {
  raw.showToast(text, kind);
}

/**
 * A banner across the top of the client (one per plugin) with an optional
 * button; a click calls `onClick`, if given, then `onUi` (surface `notice`).
 */
export function notice(text: string, kind: ToastKind = 'info', button?: string, onClick?: () => void): void {
  raw.showNotice({ text, kind, button });
  if (onClick) on(NOTICE, 'button', () => onClick());
}

export function dismissNotice(): void {
  raw.dismissNotice();
}

/** Register a PNG (at most 256 KiB, 256x256) for icons, badges, images and rich-presence assets. */
export function registerImage(id: string, png: Uint8Array): void {
  call('ui.registerImage', () => raw.registerImage(id, png));
}

/** Go to a channel, message, guild or profile, like clicking it. Only during a user gesture. */
export function navigate(to: Target): void {
  call('ui.navigate', () => raw.navigate(to));
}

/** Open an https URL in the browser (through the client's "leaving Discord" confirm). Only during a user gesture. */
export function openUrl(url: string): void {
  call('ui.openUrl', () => raw.openUrl(url));
}

/** Open the client's media viewer on an image it has. Only during a user gesture. */
export function openMedia(url: string): void {
  call('ui.openMedia', () => raw.openMedia(url));
}

