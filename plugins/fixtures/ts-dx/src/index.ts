// The SDK's handles, typed settings, persisted values, named command options
// and event callbacks that pick the plugin's subscriptions.

import { definePlugin, log } from 'rekindle';
import * as commands from 'rekindle/commands';
import * as events from 'rekindle/events';
import * as settings from 'rekindle/settings';
import * as slots from 'rekindle/slots';
import { persisted } from 'rekindle/storage';
import { toast } from 'rekindle/ui';

const count = persisted<number>('count', 0);

export default definePlugin({
  activate() {
    const style: 'plain' | 'fancy' = settings.store.style;
    const words: string[] = settings.store.words;
    log.info(`style ${style}; ${words.join(',')}; loud ${settings.store.loud}`);
    // @ts-expect-error: a select holds one of its options
    if (false) settings.store.style = 'loud';

    const bump = slots.chatBar.add({
      id: 'bump',
      icon: 'star',
      tooltip: 'Bump',
      onClick: () => {
        count.update((n) => n + 1);
        bump.update({ active: count() % 2 === 1 });
        toast(`count ${count()}`);
      },
    });
    const tab = slots.expressionPicker.addTab({ id: 'tab', title: 'Tab', onClick: () => toast('tab') });
    log.info(`bump ${bump.available}; tab ${tab.available}`);

    const stop = events.on('message-created', (m) => {
      log.info(`message ${m.content}`);
      if (m.content === 'stop') stop();
    });
    events.on('pointer-moved', () => {});

    commands.add({
      name: 'pick',
      description: 'Pick a style',
      options: {
        style: commands.option.choice('Style', [['Plain', 'plain'], ['Fancy', 'fancy']], { required: true }),
        times: commands.option.integer('How many'),
        word: commands.option.text('A word', { autocomplete: (p) => [[`${p}1`, `${p}1`]] }),
      },
      run: ({ style, times, word }) => {
        const s: 'plain' | 'fancy' = style;
        const t: bigint | undefined = times;
        settings.store.style = s;
        return commands.insert(`${s} ${t ?? 'none'} ${word ?? ''}`);
      },
    });
  },
});
