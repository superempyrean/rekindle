// {{TITLE}}: a chat-bar button opens a popout of text faces. Picking one
// puts it in the composer, and the faces picked last come first next time.

import { definePlugin, log } from 'rekindle';
import { createMemo, createSignal, For } from 'rekindle/jsx';
import { insertText } from 'rekindle/local-actions';
import { persisted } from 'rekindle/storage';
import { popout, slots, toast } from 'rekindle/ui';

/** Each face, and the words a search matches. */
const FACES: Array<[string, string]> = [
  ['(^_^)', 'happy smile'],
  ['(T_T)', 'sad cry'],
  ['(>_<)', 'annoyed ugh'],
  ['(o_O)', 'surprised what'],
  ['¯\_(ツ)_/¯', 'shrug dunno'],
  ['(╯°□°)╯︵ ┻━┻', 'table flip angry'],
];

const recent = persisted<string[]>('recent', []);

function Picker(props: { close(): void }) {
  const [query, setQuery] = createSignal('');
  const faces = createMemo(() => {
    const q = query().trim().toLowerCase();
    const rest = FACES.filter(([f, words]) => !recent().includes(f) && words.includes(q)).map(([f]) => f);
    return q ? rest : [...recent(), ...rest];
  });
  const pick = (face: string) => {
    try {
      insertText(face);
    } catch (e) {
      toast(`Couldn't insert it: ${e}`, 'error');
      return;
    }
    recent.set([face, ...recent().filter((f) => f !== face)].slice(0, 3));
    props.close();
  };

  return (
    <popout title="{{TITLE}}">
      <input variant="search" placeholder="happy, shrug, ..." value={query()} onInput={setQuery} autofocus />
      <scroll maxHeight={240} columns={2}>
        <For each={faces()}>
          {(face, i) => <button id={`face-${i()}`} variant="ghost" onPress={() => pick(face)}>{face}</button>}
        </For>
      </scroll>
    </popout>
  );
}

export default definePlugin({
  activate() {
    const button = slots.chatBar.add({ id: 'picker', icon: 'smile', tooltip: '{{TITLE}}', onClick: () => popout(button, Picker) });
    if (!button.available) log.warn('no chat-bar button on this client yet');
  },
});
