// {{TITLE}}: fetches from an allowlisted HTTPS host.
//
// Every host you contact must be listed in package.json's `rekindle.network`.
// The install screen lists them, and requests never carry credentials.

import { definePlugin } from 'rekindle';
import * as http from 'rekindle/http';
import { createSignal } from 'rekindle/jsx';
import { page } from 'rekindle/ui';

const URL = 'https://httpbin.org/uuid';
const [last, setLast] = createSignal('(nothing yet)');

function fetchNow(): void {
  try {
    const res = http.get(URL);
    setLast(res.ok ? res.text() : `HTTP ${res.status}`);
  } catch (e) {
    setLast(`error: ${e instanceof Error ? e.message : e}`);
  }
}

export default definePlugin({
  activate() {
    page('main', () => (
      <page title="{{TITLE}}">
        <text>Last response: {last()}</text>
        <button id="fetch" label="Fetch" onPress={fetchNow} />
      </page>
    ));
  },
});
