// {{TITLE}}: a chat-bar button opens a picker of text faces. Picking one
// puts it in the composer, and the faces picked last come first next time.

import { definePlugin, log } from 'rekindle';
import { insertText } from 'rekindle/local-actions';
import * as slots from 'rekindle/slots';
import { persisted } from 'rekindle/storage';
import { closeModal, Panel, toast } from 'rekindle/ui';

/** Each face, and the words a search matches. */
const FACES: Array<[string, string]> = [
  ['(^_^)', 'happy smile'],
  ['(T_T)', 'sad cry'],
  ['(>_<)', 'annoyed ugh'],
  ['(o_O)', 'surprised what'],
  ['¯\\_(ツ)_/¯', 'shrug dunno'],
  ['(╯°□°)╯︵ ┻━┻', 'table flip angry'],
];

const recent = persisted<string[]>('recent', []);
let query = '';

function pick(face: string): void {
  try {
    insertText(face);
  } catch (e) {
    toast(`Couldn't insert it: ${e}`, 'error');
    return;
  }
  recent.set([face, ...recent().filter((f) => f !== face)].slice(0, 3));
  closeModal();
}

function show(): void {
  const q = query.trim().toLowerCase();
  const rest = FACES.filter(([f, words]) => !recent().includes(f) && words.includes(q)).map(([f]) => f);
  const faces = q ? rest : [...recent(), ...rest];
  const p = new Panel('picker', '{{TITLE}}')
    .textInput('search', 'Search', query, 'happy, shrug, ...')
    .on('search', (text: string) => {
      query = text;
      show();
    });
  faces.forEach((face, i) => p.button(`face-${i}`, face).on(`face-${i}`, () => pick(face)));
  p.showModal();
}

export default definePlugin({
  activate() {
    const open = slots.chatBar.add({
      id: 'open',
      icon: 'smile',
      tooltip: '{{TITLE}}',
      onClick: () => {
        query = '';
        show();
      },
    });
    if (!open.available) log.warn('no chat-bar button on this client yet');
  },
});
