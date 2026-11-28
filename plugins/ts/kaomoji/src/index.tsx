// Kaomoji: a picker for text faces, in or beside the client's emoji picker
// (TypeScript port of the Rust plugin, in JSX).
//
// Where the client has room for it, a Kaomoji tab in the emoji picker, which
// stays open after a pick. Elsewhere, a chat-bar button (and a keybind) opens
// it in a popout, which closes on a pick unless Shift is held. The star pins a
// face, and the field at the bottom adds one of the user's own.
// `/kaomoji <search>` with autocomplete puts the chosen face in the composer.

import { definePlugin, log, RekindleError, type PressEvent } from 'rekindle';
import * as commands from 'rekindle/commands';
import { createMemo, createSignal, For, Show } from 'rekindle/jsx';
import { insertText } from 'rekindle/local-actions';
import { persisted } from 'rekindle/storage';
import { modal, popout, registerKeybind, slots, toast } from 'rekindle/ui';
import { all, CATEGORIES, search } from './faces';

const RECENT = 'Recently used';
const PINNED = 'Pinned';
const TABS = [RECENT, PINNED, ...CATEGORIES.map((c) => c.name)];
const MAX_RECENT = 18;
const MAX_RESULTS = 40;

const recent = persisted<string[]>('recent', []);
const pinned = persisted<string[]>('pinned', []);
const custom = persisted<string[]>('custom', []);

function used(face: string): void {
  recent.set([face, ...recent().filter((f) => f !== face)].slice(0, MAX_RECENT));
}

function Picker(props: { close(): void }) {
  const [query, setQuery] = createSignal('');
  const [tab, setTab] = createSignal(recent().length > 0 ? RECENT : CATEGORIES[0].name);
  const [draft, setDraft] = createSignal('');
  const [status, setStatus] = createSignal('');
  const shown = createMemo(() =>
    query().trim() ? search(query(), custom()).slice(0, MAX_RESULTS)
      : tab() === RECENT ? recent()
      : tab() === PINNED ? pinned()
      : (CATEGORIES.find((c) => c.name === tab())?.faces.map(([f]) => f) ?? []),
  );
  const isPinned = (face: string) => pinned().includes(face);
  const togglePin = (face: string) => pinned.set(isPinned(face) ? pinned().filter((f) => f !== face) : [...pinned(), face]);
  const insert = (face: string, ev: PressEvent) => {
    try {
      insertText(face);
    } catch (e) {
      toast(`Couldn't put the kaomoji in the composer: ${e instanceof RekindleError ? e.code : e}`, 'error');
      return;
    }
    used(face);
    if (!ev.modifiers.shift) props.close();
  };
  const addCustom = () => {
    const face = draft().trim();
    if (!face) return;
    custom.set([...custom().filter((f) => f !== face), face]);
    setDraft('');
    setStatus(`Added ${face}`);
  };

  return (
    <popout title="Kaomoji">
      <input variant="search" placeholder="Search kaomoji..." value={query()} onInput={setQuery} autofocus />
      <tabs value={tab()} onChange={setTab}>
        <For each={TABS}>{(t) => <tab value={t}>{t}</tab>}</For>
      </tabs>
      <scroll maxHeight={240} columns={2}>
        <For each={shown()} fallback={<text variant="muted">No kaomoji found</text>}>
          {(face) => (
            <row variant="tile">
              <button variant="ghost" onPress={(ev) => insert(face, ev)}>{face}</button>
              <button variant="icon" icon="star" label={isPinned(face) ? 'Unpin' : 'Pin'}
                active={isPinned(face)} onPress={() => togglePin(face)} />
            </row>
          )}
        </For>
      </scroll>
      <row gap="xs">
        <input placeholder="Add your own..." value={draft()} onInput={setDraft} onSubmit={addCustom} />
        <button variant="icon" icon="check" label="Add kaomoji" onPress={addCustom} />
      </row>
      <Show when={status()}><text variant="muted">{status()}</text></Show>
    </popout>
  );
}

export default definePlugin({
  activate() {
    const tab = slots.expressionPicker.addTab({ id: 'kaomoji', title: 'Kaomoji', render: Picker });
    let button: slots.SlotHandle<slots.ButtonItem> | undefined;
    const open = () => (button?.available ? popout(button, Picker) : modal(Picker, 'kaomoji'));
    if (!tab.available) {
      button = slots.chatBar.add({ id: 'kaomoji', icon: 'smile', tooltip: 'Kaomoji', onClick: open });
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
          autocomplete: (partial) => (partial.trim() ? search(partial, custom()) : recent()).slice(0, 25).map((f) => [f, f]),
        }),
      },
      run: ({ search: s }) => {
        // A face picked from autocomplete arrives as itself.
        const face = [...custom(), ...all().map((f) => f.face)].find((f) => f === s.trim()) ?? search(s, custom())[0];
        if (face === undefined) return commands.local(`No kaomoji match "${s}".`);
        used(face);
        return commands.insert(face);
      },
    });
  },
});
