// Run with `rekindle test`, which starts the simulated client first.
import { test, assert, preview } from '#rekindle/test';

test('the item is in the message menu', async () => {
  await preview.reset();
  assert.match(JSON.stringify((await preview.state()).slots), /copy-id/);
});
