// rekindle/slots: put things in the client's own UI (needs `ui`).
//
// The client has a fixed set of named places; you fill them with small, typed
// items it draws natively: menu items in menus, icon buttons in bars, list
// items in lists.
//
//   const eye = slots.chatBar.add({ id: 'toggle', icon: 'eye', tooltip: 'Toggle', onClick: () => flip() });
//   eye.update({ active: true });
//   slots.messageMenu.add({ id: 'bookmark', label: 'Bookmark', icon: 'bookmark', onClick: (m) => save(m.id) });
//
// Each slot is an object (`chatBar`, `messageMenu`, `expressionPicker`,
// ...) whose `add` takes the kind of item the slot draws and returns a
// handle. A slot can be missing on a client build. `add` then returns a
// handle whose `available` is false, and the SDK adds the item again when
// the client's features change. The older calls (`button`, `add`,
// `messageMenuItem`, ...) throw a RekindleError with code 'unavailable'
// instead.
//
// Or handle clicks in `onSlot`: `slots.clicked(ev)` is the click (`item`,
// `target`, `modifiers`). Message click bindings (`bindClick`) are gestures
// on messages themselves: double-click to edit, and so on.

import * as raw from 'rekindle:plugin/ui@0.12.0';
import type { ChannelRef, Icon, MessageRef, Modifiers, Target, UserRef } from 'rekindle:plugin/types@0.12.0';
import type { SlotClick, SlotEvent } from 'rekindle:plugin/ui-handler@0.12.0';
import { __registry, call, log, optU64, RekindleError, u64, views, type Id, type Root, type View } from 'rekindle';
import { toElements, type Element, type Elements } from 'rekindle/elements';
import { close, node, showElements } from 'rekindle/tree';

/** @internal Your emoji-picker tabs, by item id: a panel with one of these ids is the tab's body. */
export const pickerTabs = new Set<string>();

export { closeModal, toast } from 'rekindle/ui';
export type { Icon, SlotClick, SlotEvent };
export type MenuPredicate = raw.MenuPredicate;
export type ClickArea = raw.ClickArea;

// Menus (item: MenuItem; target in brackets).
/** [message] Right-click a message. */
export const MESSAGE_MENU = 'message.context-menu';
/** [user] User, member and DM user menus. */
export const USER_MENU = 'user.context-menu';
/** [channel] Channel and DM rows. */
export const CHANNEL_MENU = 'channel.context-menu';
export const THREAD_MENU = 'thread.context-menu';
/** [guild] The server icon menu and header popout. */
export const GUILD_MENU = 'guild.context-menu';
export const ROLE_MENU = 'role.context-menu';
/** [media] Images, videos, avatars. */
export const MEDIA_MENU = 'media.context-menu';
/** [media] The full-size image and video viewer's "More" menu. */
export const MEDIA_VIEWER_MENU = 'media-viewer.menu';
export const LINK_MENU = 'link.context-menu';
/** [selection] The composer/text menu. */
export const SELECTION_MENU = 'selection.context-menu';
/** [channel] The composer's "+" upload menu. */
export const ATTACH_MENU = 'composer.attach-menu';
/** [none] Right-click the settings cog. */
export const SETTINGS_COG_MENU = 'settings.cog-menu';
// Bars and buttons (item: icon button).
/** [message] The message hover action bar. */
export const MESSAGE_HOVER_BAR = 'message.hover-bar';
/** [channel] Next to the composer's emoji/GIF buttons. */
export const CHAT_BAR = 'chat-bar.button';
/** [channel] The channel header. */
export const CHANNEL_TOOLBAR = 'channel.toolbar';
/** [none] The bottom-left mute/deafen/settings row. */
export const USER_AREA = 'user-area.button';
/** [channel] The voice connection panel. */
export const VOICE_PANEL = 'voice-panel.button';
/** [none] The top of the server list. */
export const GUILD_LIST = 'guild-list.button';
/** [none] Above the DM list. */
export const DM_LIST = 'dm-list.button';
// Lists (item: list item).
export const VOICE_PANEL_STATUS = 'voice-panel.status';
export const PROFILE_SECTION = 'profile.section';
/** [none] A tab in the emoji picker, beside Emoji, GIFs and Stickers. */
export const EXPRESSION_PICKER_TAB = 'expression-picker.tab';

/** Slot names that work on this client build. */
export function available(): string[] {
  return raw.availableSlots();
}

export function isAvailable(slot: string): boolean {
  return available().includes(slot);
}

/** A menu item, built up: `new MenuItem('id', 'Label').icon('copy').group('copy')`. */
export class MenuItem {
  private readonly item: raw.MenuItem;

  constructor(id: string, label: string) {
    this.item = { id, label, icon: undefined, danger: false, group: undefined, checked: undefined, when: [] };
  }
  get id(): string {
    return this.item.id;
  }
  icon(icon: Icon): this {
    this.item.icon = icon;
    return this;
  }
  /** Destructive style. */
  danger(): this {
    this.item.danger = true;
    return this;
  }
  /** Join one of the menu's groups (`'copy'`, `'reply'`, `'moderation'`, `'developer'`, ...) instead of the plugin group at the end. */
  group(group: string): this {
    this.item.group = group;
    return this;
  }
  /** A check mark (a toggle item). */
  checked(on: boolean): this {
    this.item.checked = on;
    return this;
  }
  /** Only show when every predicate holds (the client evaluates them, so the menu opens without calling you). */
  when(...predicates: MenuPredicate[]): this {
    this.item.when.push(...predicates);
    return this;
  }
  toRaw(): raw.MenuItem {
    return { ...this.item, when: [...this.item.when] };
  }
}

/** Where an item's click handler is kept: the same id in two slots has two. */
export const slotKey = (slot: string, id: string): string => `${slot}\n${id}`;

/**
 * Add (or replace, by id) a menu item in a menu slot. `onClick`, if given,
 * runs on a click with what was clicked, before `onSlot`.
 */
export function add(slot: string, item: MenuItem, onClick?: (target: Target, click: SlotClick) => void): void {
  call('slots.add', () => raw.addItem(slot, { tag: 'menu-item', val: item.toRaw() }));
  if (onClick) __registry.slot.set(slotKey(slot, item.id), onClick);
}

/** A message menu item; `onClick` gets the message's ids (not its content). */
export function messageMenuItem(item: MenuItem, onClick?: (message: MessageRef, click: SlotClick) => void): void {
  add(MESSAGE_MENU, item, onClick && ((t, c) => (t.tag === 'message' ? onClick(t.val, c) : undefined)));
}

/** A user menu item; `onClick` gets the user and the guild the menu was opened in, if any. */
export function userMenuItem(item: MenuItem, onClick?: (user: UserRef, guild: bigint | undefined, click: SlotClick) => void): void {
  add(USER_MENU, item, onClick && ((t, c) => (t.tag === 'user' ? onClick(t.val[0], t.val[1], c) : undefined)));
}

/** A channel menu item; `onClick` gets the channel. */
export function channelMenuItem(item: MenuItem, onClick?: (channel: ChannelRef, click: SlotClick) => void): void {
  add(CHANNEL_MENU, item, onClick && ((t, c) => (t.tag === 'channel' ? onClick(t.val, c) : undefined)));
}

export interface ButtonOptions {
  /** Highlighted (a toggle that's on). */
  active?: boolean;
  /** One of your registered images instead of the icon. */
  image?: string;
  /** Runs on a click, before `onSlot`. */
  onClick?: (target: Target, click: SlotClick) => void;
}

/** An icon button in a bar slot (`CHAT_BAR`, `MESSAGE_HOVER_BAR`, `GUILD_LIST`, ...). Re-adding an id replaces it. */
export function button(slot: string, id: string, icon: Icon, tooltip: string, opts: ButtonOptions = {}): void {
  call('slots.button', () =>
    raw.addItem(slot, { tag: 'icon-button', val: { id, icon, image: opts.image, tooltip, active: opts.active ?? false } }),
  );
  if (opts.onClick) __registry.slot.set(slotKey(slot, id), opts.onClick);
}

/** Flip a button's `active` state without re-adding it. */
export function setActive(slot: string, id: string, active: boolean): void {
  call('slots.setActive', () => raw.setActive(slot, id, active));
}

/**
 * A section in user profiles. `onOpen` runs when someone's profile opens
 * (before `onSlot`): answer with `setProfileSection(id, user.id, elements)`.
 */
export function profileSection(id: string, title: string, onOpen?: (user: UserRef) => void): void {
  call('slots.profileSection', () => raw.addItem(PROFILE_SECTION, { tag: 'list-item', val: { id, title } }));
  if (onOpen) __registry.profile.set(id, (user) => onOpen(user));
}

/**
 * A tab in the client's emoji picker. Its body is your panel with the same
 * id: keep it current with `ui.showPanel`. `onClick` runs when the user
 * picks the tab, before `onSlot`.
 */
export function pickerTab(id: string, title: string, onClick?: (target: Target, click: SlotClick) => void): void {
  call('slots.pickerTab', () => raw.addItem(EXPRESSION_PICKER_TAB, { tag: 'list-item', val: { id, title } }));
  pickerTabs.add(id);
  if (onClick) __registry.slot.set(slotKey(EXPRESSION_PICKER_TAB, id), onClick);
}

/** Your profile section's content for one user. */
export function setProfileSection(sectionId: string, user: Id, elements: Elements | Element[]): void {
  const surface = `profile:${sectionId}:${u64(user)}`;
  const list = toElements(elements);
  if (list.length === 0) close(surface);
  else showElements(surface, { tag: 'profile-section', val: [sectionId, u64(user)] }, node('column'), list);
}

/**
 * One line in the voice panel ("Call 1:02:33"). With `sinceMs`, the client
 * renders a live elapsed time after `text` (no timer needed). An empty `text`
 * removes it.
 */
export function setVoiceStatus(id: string, text: string, sinceMs?: Id): void {
  call('slots.setVoiceStatus', () => raw.setVoiceStatus(id, text, optU64(sinceMs)));
}

/** Remove an item you added. */
export function remove(slot: string, id: string): void {
  raw.removeItem(slot, id);
  __registry.slot.delete(slotKey(slot, id));
  if (slot === EXPRESSION_PICKER_TAB) pickerTabs.delete(id);
}

/** No modifier keys. */
export const NO_MODS: Modifiers = { shift: false, ctrl: false, alt: false, meta: false };

/** Modifier keys, by name: `mods('shift')`, `mods('ctrl', 'alt')`. */
export function mods(...keys: Array<keyof Modifiers>): Modifiers {
  const m = { ...NO_MODS };
  for (const k of keys) m[k] = true;
  return m;
}

export interface ClickBinding {
  /** Shown in rekindle's Message clicks settings ("Edit on double-click"). */
  label: string;
  area?: ClickArea;
  /** 1 or 2 (single clicks need a modifier). */
  clicks?: number;
  modifiers?: Modifiers;
  /** Only on messages where every predicate holds (own message, in a guild, ...). */
  when?: MenuPredicate[];
}

/**
 * A message click binding: `clicks` (1 or 2) with `modifiers` on an `area`
 * of a message (default: a plain double-click on the content). Each fired
 * binding is a user gesture: it calls `onClick`, if given, then `onSlot` with
 * `message-clicked`. If two plugins claim the same click, the user picks the
 * owner in rekindle's settings. Throws 'unavailable' if the client itself
 * uses that click.
 */
export function bindClick(id: string, binding: ClickBinding, onClick?: (message: MessageRef) => void): void {
  call('slots.bindClick', () =>
    raw.registerClick({
      id,
      label: binding.label,
      area: binding.area ?? 'content',
      clicks: binding.clicks ?? 2,
      modifiers: binding.modifiers ?? NO_MODS,
      when: binding.when ?? [],
    }),
  );
  if (onClick) __registry.click.set(id, (m) => onClick(m));
}

export function unbindClick(id: string): void {
  raw.unregisterClick(id);
  __registry.click.delete(id);
}

/** If `ev` is a click on one of your items: the click (`slot`, `item`, `target`, `modifiers`). */
export function clicked(ev: SlotEvent): SlotClick | undefined {
  return ev.tag === 'clicked' ? ev.val : undefined;
}

/** If `ev` is a fired click binding: its id and the message. */
export function messageClicked(ev: SlotEvent): { binding: string; message: MessageRef } | undefined {
  return ev.tag === 'message-clicked' ? { binding: ev.val[0], message: ev.val[1] } : undefined;
}

/** If `ev` is a profile with your section opening: the section id and whose profile. */
export function profileOpened(ev: SlotEvent): { section: string; user: UserRef } | undefined {
  return ev.tag === 'profile-opened' ? { section: ev.val[0], user: ev.val[1] } : undefined;
}

/** An item added through a slot object (`slots.chatBar.add(...)`). */
export interface SlotHandle<T> {
  /** The slot's name. */
  readonly slot: string;
  /** The item's id. */
  readonly id: string;
  /** Whether the item is in the client now. False while the slot is missing on this client build. */
  readonly available: boolean;
  /** Change some of the item's fields. The id stays. */
  update(changes: Partial<Omit<T, 'id'>>): void;
  /** Take the item out of the slot. The SDK stops adding it again. */
  remove(): void;
}

/** An icon button, for a bar slot. */
export interface ButtonItem {
  id: string;
  icon: Icon;
  tooltip: string;
  /** Highlighted (a toggle that's on). */
  active?: boolean;
  /** One of your registered images instead of the icon. */
  image?: string;
  /** Runs on a click, before `onSlot`. */
  onClick?: (click: SlotClick) => void;
}

/** A menu item, for a menu slot. `A` is what `onClick` receives from the menu's target. */
export interface MenuEntry<A extends unknown[]> {
  id: string;
  label: string;
  icon?: Icon;
  /** Destructive style. */
  danger?: boolean;
  /** One of the menu's groups (`'copy'`, `'reply'`, `'moderation'`, `'developer'`, ...) instead of the plugin group at the end. */
  group?: string;
  /** A check mark (a toggle item). */
  checked?: boolean;
  /** Only show when every predicate holds. The client evaluates them. */
  when?: MenuPredicate[];
  /** Runs on a click, before `onSlot`. */
  onClick?: (...args: A) => void;
}

/** A tab in the client's emoji picker. Its body is `render`, or your panel with the same id. */
export interface TabItem {
  id: string;
  title: string;
  /** The tab's body, a JSX component. It is drawn when the tab is added, so it is there before the user first picks the tab. Its `close` does nothing. */
  render?: View;
  /** Runs when the user picks the tab, before `onSlot`. */
  onClick?: (click: SlotClick) => void;
}

type Click = (target: Target, click: SlotClick) => void;

/** Every handle not removed, added again when the client's features change. */
const tracked = new Set<{ add(): void }>();

__registry.featuresChanged.push(() => {
  for (const t of tracked) {
    try {
      t.add();
    } catch (e) {
      log.warn(`couldn't add a slot item again: ${e instanceof RekindleError ? e.message : e}`);
    }
  }
});

function track<T extends { id: string }>(
  slot: string,
  item: T,
  toRaw: (item: T) => raw.SlotItem,
  click: (item: T) => Click | undefined,
  added?: (item: T) => void,
  removed?: () => void,
): SlotHandle<T> {
  let current = { ...item };
  const key = slotKey(slot, item.id);
  const entry = {
    available: false,
    add(): void {
      const cb = click(current);
      if (cb) __registry.slot.set(key, cb);
      else __registry.slot.delete(key);
      try {
        call('slots.add', () => raw.addItem(slot, toRaw(current)));
        entry.available = true;
        if (slot === EXPRESSION_PICKER_TAB) pickerTabs.add(current.id);
      } catch (e) {
        if (!(e instanceof RekindleError && e.code === 'unavailable')) throw e;
        entry.available = false;
      }
      if (entry.available) added?.(current);
    },
  };
  entry.add();
  tracked.add(entry);
  return {
    slot,
    id: item.id,
    get available() {
      return entry.available;
    },
    update(changes) {
      current = { ...current, ...changes, id: current.id };
      entry.add();
    },
    remove() {
      tracked.delete(entry);
      removed?.();
      remove(slot, current.id);
    },
  };
}

/** A bar slot, which draws icon buttons. */
export interface BarSlot {
  readonly name: string;
  add(item: ButtonItem): SlotHandle<ButtonItem>;
}

function bar(name: string): BarSlot {
  return {
    name,
    add: (item) =>
      track(
        name,
        item,
        (b) => ({ tag: 'icon-button', val: { id: b.id, icon: b.icon, image: b.image, tooltip: b.tooltip, active: b.active ?? false } }),
        (b) => b.onClick && ((_t, c) => b.onClick!(c)),
      ),
  };
}

/** A menu slot, which draws menu items. */
export interface MenuSlot<A extends unknown[]> {
  readonly name: string;
  add(item: MenuEntry<A>): SlotHandle<MenuEntry<A>>;
}

function menu<A extends unknown[]>(name: string, args: (target: Target, click: SlotClick) => A | undefined): MenuSlot<A> {
  return {
    name,
    add: (item) =>
      track(
        name,
        item,
        (m) => ({
          tag: 'menu-item',
          val: { id: m.id, label: m.label, icon: m.icon, danger: m.danger ?? false, group: m.group, checked: m.checked, when: [...(m.when ?? [])] },
        }),
        (m) =>
          m.onClick &&
          ((t, c) => {
            const a = args(t, c);
            if (a) m.onClick!(...a);
          }),
      ),
  };
}

type TargetOf<T extends Target['tag']> = Extract<Target, { tag: T }> extends { val: infer V } ? V : never;
const target =
  <T extends Target['tag']>(tag: T) =>
  (t: Target, c: SlotClick): [TargetOf<T>, SlotClick] | undefined =>
    t.tag === tag && 'val' in t ? [t.val as TargetOf<T>, c] : undefined;

/** Right-click a message. `onClick(message, click)`. */
export const messageMenu = menu(MESSAGE_MENU, target('message'));
/** User, member and DM user menus. `onClick(user, guild, click)`: the guild the menu was opened in, if any. */
export const userMenu = menu(USER_MENU, (t, c): [UserRef, bigint | undefined, SlotClick] | undefined =>
  t.tag === 'user' ? [t.val[0], t.val[1], c] : undefined,
);
/** Channel and DM rows. `onClick(channel, click)`. */
export const channelMenu = menu(CHANNEL_MENU, target('channel'));
/** `onClick(channel, click)`, the thread's channel. */
export const threadMenu = menu(THREAD_MENU, target('channel'));
/** The server icon menu and header popout. `onClick(guild, click)`. */
export const guildMenu = menu(GUILD_MENU, target('guild'));
/** `onClick(role, click)`. */
export const roleMenu = menu(ROLE_MENU, target('role'));
/** Images, videos, avatars. `onClick(media, click)`. */
export const mediaMenu = menu(MEDIA_MENU, target('media'));
/** The full-size image and video viewer's "More" menu. `onClick(media, click)`. */
export const mediaViewerMenu = menu(MEDIA_VIEWER_MENU, target('media'));
/** `onClick(url, click)`. */
export const linkMenu = menu(LINK_MENU, target('link'));
/** The composer's text menu. `onClick(selectedText, click)`. */
export const selectionMenu = menu(SELECTION_MENU, target('selection'));
/** The composer's "+" upload menu. `onClick(channel, click)`. */
export const attachMenu = menu(ATTACH_MENU, target('channel'));
/** Right-click the settings cog. `onClick(click)`. */
export const settingsCogMenu = menu(SETTINGS_COG_MENU, (_t, c): [SlotClick] => [c]);

/** The message hover action bar. The click's target is the message. */
export const messageHoverBar = bar(MESSAGE_HOVER_BAR);
/** Next to the composer's emoji and GIF buttons. The click's target is the channel. */
export const chatBar = bar(CHAT_BAR);
/** The channel header. The click's target is the channel. */
export const channelToolbar = bar(CHANNEL_TOOLBAR);
/** The bottom-left mute, deafen and settings row. */
export const userArea = bar(USER_AREA);
/** The voice connection panel. The click's target is the voice channel. */
export const voicePanel = bar(VOICE_PANEL);
/** The top of the server list. */
export const guildList = bar(GUILD_LIST);
/** Above the DM list. */
export const dmList = bar(DM_LIST);

/** The client's emoji picker, beside Emoji, GIFs and Stickers. */
export const expressionPicker = {
  name: EXPRESSION_PICKER_TAB,
  /** A tab whose body is `render`, or your `Panel` with the same id: keep it current with its `show()`. */
  addTab: (item: TabItem): SlotHandle<TabItem> => {
    let body: Root | undefined;
    return track(
      EXPRESSION_PICKER_TAB,
      item,
      (t) => ({ tag: 'list-item', val: { id: t.id, title: t.title } }),
      (t) => t.onClick && ((_t, c) => t.onClick!(c)),
      (t) => {
        if (t.render && !body?.open) body = views().open({ tag: 'picker-tab', val: t.id }, t.render, t.id);
      },
      () => body?.close(),
    );
  },
};
