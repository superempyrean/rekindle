// Kaomoji: a picker for text faces, in or beside the client's emoji picker
// (TypeScript port of the Rust plugin).
//
// Where the client has room for it, a Kaomoji tab in the emoji picker, with
// the recently used faces first. Picking a face puts it in the composer and
// the picker stays open. Elsewhere, a chat-bar button (and a keybind) opens
// a modal with a search field as well, which closes on a pick.
// `/kaomoji <search>` with autocomplete puts the chosen face in the
// composer.

import { definePlugin, log, RekindleError } from 'rekindle';
import * as commands from 'rekindle/commands';
import { insertText } from 'rekindle/local-actions';
import * as slots from 'rekindle/slots';
import { persisted } from 'rekindle/storage';
import { closeModal, Panel, registerKeybind, toast } from 'rekindle/ui';
import { all, CATEGORIES, search } from './faces';

/** The modal's id, and the picker tab's and its panel's. */
const MODAL = 'kaomoji';
const MAX_RECENT = 18;
const MAX_RESULTS = 40;
const OPTIONS = ['Recently used', ...CATEGORIES.map((c) => c.name)];

const recent = persisted<string[]>('recent', []);
let query = '';
/** Index into `OPTIONS`: 0 is recently used, then the categories. */
let category = 1;
/** The faces are in a tab of the client's emoji picker, not a modal. */
let inPicker = false;

function used(face: string): void {
  recent.set([face, ...recent().filter((f) => f !== face)].slice(0, MAX_RECENT));
}

function open(): void {
  query = '';
  category = recent().length === 0 ? 1 : 0;
  show();
}

function shown(): string[] {
  if (query.trim()) return search(query).slice(0, MAX_RESULTS);
  return category === 0 ? recent() : (CATEGORIES[category - 1]?.faces.map(([f]) => f) ?? []);
}

function show(): void {
  const p = new Panel(MODAL, 'Kaomoji')
    .textInput('search', 'Search', query, 'happy, shrug, cat, table…')
    .on('search', (q: string) => {
      query = q;
      show();
    });
  if (!query.trim()) {
    p.select('category', 'Category', OPTIONS, category).on('category', (i: number) => {
      category = i;
      show();
    });
  }
  const faces = shown();
  if (faces.length === 0) p.text(query.trim() ? 'No kaomoji match that search.' : 'Faces you pick show up here.');
  faces.forEach((face, i) => p.button(`face-${i}`, face).on(`face-${i}`, () => pick(face)));
  if (inPicker) p.show();
  else p.showModal();
}

function pick(face: string): void {
  try {
    insertText(face);
  } catch (e) {
    toast(`Couldn't put the kaomoji in the composer: ${e instanceof RekindleError ? e.code : e}`, 'error');
    return;
  }
  used(face);
  // In the picker tab, the picker stays open with the face first in
  // Recently used.
  if (inPicker) show();
  else closeModal();
}

export default definePlugin({
  activate() {
    inPicker = slots.expressionPicker.addTab({ id: MODAL, title: 'Kaomoji', onClick: open }).available;
    if (!inPicker) {
      const button = slots.chatBar.add({ id: 'open', icon: 'smile', tooltip: 'Kaomoji', onClick: open });
      if (!button.available) log.warn('no chat-bar button on this client build; use /kaomoji or the keybind');
    }
    try {
      registerKeybind('open', 'Open the kaomoji picker', 'Ctrl+Shift+K', open);
    } catch (e) {
      log.warn(`no keybind: ${e instanceof RekindleError ? e.code : e}`);
    }
    commands.add({
      name: 'kaomoji',
      description: 'Put a kaomoji in the composer',
      options: {
        search: commands.option.text('A mood or a name: happy, shrug, cat…', {
          required: true,
          autocomplete: (partial) => (partial.trim() ? search(partial) : recent()).slice(0, 25).map((f) => [f, f]),
        }),
      },
      run: ({ search: s }) => {
        // A face picked from autocomplete arrives as itself.
        const face = all().find((f) => f.face === s.trim())?.face ?? search(s)[0];
        if (face === undefined) return commands.local(`No kaomoji match "${s}".`);
        used(face);
        return commands.insert(face);
      },
    });
    // The tab's body is there before the user first picks it.
    if (inPicker) open();
  },
});
