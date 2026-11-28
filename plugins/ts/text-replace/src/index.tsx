// Text Replace, in TypeScript: the same plugin as `plugins/rust/text-replace`
// (Rust), held to the same tests.
//
// You keep a list of find/replace rules in its settings panel. Each rule is a
// plain string or a regex (`$1`-style capture references in the replacement).
// Rules run in order on every message *you* send, just before it goes out: the
// client hands this plugin your draft through `onCompose` and sends whatever
// comes back. It never sees anyone else's messages, and it can't send
// anything on its own.

import { definePlugin, RekindleError } from 'rekindle';
import { createSignal, For, Show } from 'rekindle/jsx';
import * as storage from 'rekindle/storage';
import { page, toast } from 'rekindle/ui';

import { compile, decode, encode, MAX_RULES, type Compiled, type Rule } from './rules';

const PANEL = 'settings';
const KEY = 'rules';

const [rules, setRules] = createSignal<Compiled[]>([]);

function save(next: Compiled[]): void {
  setRules(next);
  try {
    storage.set(KEY, encode(next.map((c) => c.rule)));
  } catch (e) {
    toast(`Couldn't save rules: ${e instanceof RekindleError ? e.code : e}`, 'error');
  }
}

/** Rule `i`, changed by `f`. */
function edit(i: number, f: (r: Rule) => Rule): void {
  const next = [...rules()];
  if (i >= next.length) return;
  next[i] = compile(f({ ...next[i].rule }));
  save(next);
}

/** Strip the storage separators so a typed value can't corrupt storage. */
const clean = (s: string) => s.replace(/[\u001e\u001f]/g, '');

function Page() {
  return (
    <page title="Text Replace">
      <text>Rules run top to bottom on messages you send. Regex rules use $1, $2, ... for capture groups.</text>
      <For each={rules()}>
        {(c, i) => (
          <column>
            <text variant="heading">Rule {i() + 1}</text>
            <input id={`find-${i()}`} label="Find" placeholder="text or pattern" value={c.rule.find}
              onInput={(t: string) => edit(i(), (r) => ({ ...r, find: clean(t) }))} />
            <input id={`replace-${i()}`} label="Replace" placeholder="replacement" value={c.rule.replace}
              onInput={(t: string) => edit(i(), (r) => ({ ...r, replace: clean(t) }))} />
            <switch id={`regex-${i()}`} label="Regex" on={c.rule.regex}
              onChange={(on: boolean) => edit(i(), (r) => ({ ...r, regex: on }))} />
            <Show when={c.error}>
              <text variant="danger">Invalid regex, rule skipped: {c.error}</text>
            </Show>
            <button id={`delete-${i()}`} label="Delete rule" onPress={() => save(rules().filter((_, j) => j !== i()))} />
          </column>
        )}
      </For>
      <Show when={rules().length < MAX_RULES}>
        <separator />
        <button id="add" label="Add rule" onPress={() => save([...rules(), compile({ find: '', replace: '', regex: false })])} />
      </Show>
    </page>
  );
}

export default definePlugin({
  activate() {
    setRules(decode(storage.get(KEY) ?? '').map(compile));
    page(PANEL, Page);
  },

  onCompose(draft) {
    const out = rules().reduce((text, c) => c.apply(text), draft.text);
    return out !== draft.text ? out : undefined;
  },
});
