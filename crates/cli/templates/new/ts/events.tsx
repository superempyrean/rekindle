// {{TITLE}}: reacts to client events (`read-client`: where you are and your
// own state, no message content, nothing about other people).

import { definePlugin, log } from 'rekindle';
import * as events from 'rekindle/events';
import { createSignal } from 'rekindle/jsx';
import * as state from 'rekindle/state';
import { page } from 'rekindle/ui';

const [switches, setSwitches] = createSignal(0);
const [current, setCurrent] = createSignal('(none yet)');

export default definePlugin({
  activate() {
    events.on('selection-changed', (sel) => {
      if (sel.channel === undefined) return;
      setSwitches(switches() + 1);
      // Events carry ids; the records come from client state.
      setCurrent(`#${state.channel(sel.channel)?.name ?? sel.channel}`);
    });
    events.on('my-presence', (status) => log.info(`presence is now ${status}`));
    // Only these kinds reach the plugin.
    events.subscribe(['selection-changed', 'my-presence']);
    page('status', () => (
      <page title="{{TITLE}}">
        <text>Channel switches this session: {switches()}</text>
        <text>Current channel: {current()}</text>
      </page>
    ));
  },
});
