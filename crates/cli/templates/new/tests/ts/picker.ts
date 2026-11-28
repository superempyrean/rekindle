// Run with `rekindle test`, which starts the simulated client first.
import { test, assert, preview } from '#rekindle/test';

/** Open the picker from the chat bar, on the channel the preview shows, and pick the face on button `i`. */
async function pick(i: number): Promise<void> {
  const slot = 'chat-bar.button';
  const target = JSON.parse((await preview.state()).slots.targets[slot].target);
  await preview.click('picker', { slot, target });
  assert.equal((await preview.tree('picker'))?.component, 'popout');
  await preview.press(`#face-${i}`);
}

test('picking a face puts it in the composer', async () => {
  await preview.reset();
  await pick(0);
  assert.equal((await preview.state()).client.composer, '(^_^)');
});

test('the face picked last comes first', async () => {
  await preview.reset();
  await pick(1);
  assert.equal((await preview.storage()).recent, '["(T_T)"]');
  // It survives a restart.
  await preview.reload();
  await pick(0);
  assert.equal((await preview.storage()).recent, '["(T_T)"]');
});
