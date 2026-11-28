// rekindle/ui: panels, modals, the settings page's extras, palette commands,
// keybinds, toasts, notices, images and navigation (needs `ui`).
//
//   new Panel('main', 'My Plugin')
//     .text('Shown at the top.')
//     .toggle('enabled', 'Enabled', true)
//     .textInput('name', 'Name', '', 'your name')
//     .button('save', 'Save')
//     .on('save', () => save())
//     .show();
//
// React to an element right where you add it, with `.on(element, value =>
// ...)`, or in an `onUi` handler (`{ surface, element, value }`; `uiValue`
// reads the value). Panels are stateless: the client doesn't remember what
// was typed, so show the panel again with current values after a change.
// A text input reports its whole text after every edit in the client
// (desktop, Android and iOS). The `rekindle dev` preview reports it once,
// on Enter or when the field loses focus.
//
// Slots (menus, buttons) are `rekindle/slots`; badges and accessories
// `rekindle/decorations`; slash commands `rekindle/commands`.

import * as raw from 'rekindle:plugin/ui@0.12.0';
import type { Target, UiEvent } from 'rekindle:plugin/types@0.12.0';
import { __registry, call, u64, views, type Id, type Root, type View } from 'rekindle';
import { Elements, on, toElements, type Element } from 'rekindle/elements';
import { close, closeKind, node, rootOf, showElements } from 'rekindle/tree';
import { pickerTabs } from 'rekindle/slots';

export { element, Elements, on, uiValue } from 'rekindle/elements';
export { span, token, rgba } from 'rekindle';
export type { Root, View } from 'rekindle';
export * as slots from 'rekindle/slots';
export type { Element };
export type ToastKind = raw.ToastKind;
export type UiError = raw.UiError;

/** The `onUi` surface of your settings page's extra elements. */
export const SETTINGS_PAGE = 'settings-page';
/** The `onUi` surface of your notice's button (element `button`). */
export const NOTICE = 'notice';

/** A panel (or, with `showModal`, a dialog). Builder methods chain. */
export class Panel extends Elements {
  /** `id` is unique within your plugin; showing an id again replaces that panel. */
  constructor(
    readonly id: string,
    readonly title: string,
  ) {
    super();
  }

  /**
   * Call `handler` when the user changes `element` of this panel, with the
   * new value (a toggle gives a boolean, a text input a string, ...; a button
   * gives `undefined`). Replaces any earlier callback for that element.
   */
  on(element: string, handler: (value: any, event: UiEvent) => void): this {
    on(this.id, element, handler);
    return this;
  }

  /**
   * Show (or replace) the panel: on your page, or as the body of your
   * emoji-picker tab with this id (`slots.pickerTab`). Showing it again
   * sends only what changed.
   */
  show(): this {
    if (pickerTabs.has(this.id)) showElements(this.id, { tag: 'picker-tab', val: this.id }, node('column', { id: this.id }), this.elements);
    else showElements(this.id, { tag: 'page' }, node('page', { id: this.id, title: this.title }), this.elements);
    return this;
  }
  /**
   * Show it as a modal dialog over the client (one per plugin; the user can
   * always dismiss it). It opens only during a user gesture; once open,
   * showing it again changes it at any time.
   */
  showModal(): this {
    if (rootOf(this.id) === undefined) closeKind('modal');
    showElements(this.id, { tag: 'modal' }, node('modal', { id: this.id, title: this.title }), this.elements);
    return this;
  }
  remove(): void {
    close(this.id);
  }
}

export function removePanel(id: string): void {
  close(id);
}

export function closeModal(): void {
  closeKind('modal');
  __registry.views?.close((k) => k.tag === 'modal');
}

/** Where a popout opens beside its anchor. */
export type Placement = 'above' | 'below' | 'start' | 'end';

/**
 * Open `view`, a JSX component, in a popout beside one of your slot items
 * (`slots.chatBar.add(...)` returns one). It opens only during a user
 * gesture, such as the click on that item. Opening it again replaces the
 * one open there. Hosts that don't draw popouts yet draw it as a modal.
 */
export function popout(anchor: { readonly slot: string; readonly id: string }, view: View, placement: Placement = 'above'): Root {
  return views().open({ tag: 'popout', val: [anchor.slot, anchor.id, placement] }, view, anchor.id);
}

/**
 * Open `view`, a JSX component, as a modal dialog. A plugin has one modal
 * open at a time, and it opens only during a user gesture. `id` names its
 * surface in tests.
 */
export function modal(view: View, id?: string): Root {
  return views().open({ tag: 'modal' }, view, id);
}

/**
 * Extra elements under your generated settings page, for what the schema
 * can't express (a preview, a "test" button). Interactions arrive via `onUi`
 * with surface `settings-page` (or `on(SETTINGS_PAGE, element, ...)`).
 */
export function setSettingsExtra(elements: Elements | Element[]): void {
  const list = toElements(elements);
  if (list.length === 0) close(SETTINGS_PAGE);
  else showElements(SETTINGS_PAGE, { tag: 'settings-extra' }, node('column'), list);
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

