// User Volume: "Set Volume…" in the user menu opens a dialog to set that
// user's voice volume exactly, from 0% to 200%. The client's own slider
// is coarse; this takes a typed number or steps of 5%.
//
// Setting a user's volume is a local action: only on the user's click.

import { definePlugin, log, RekindleError, type UserRef } from 'rekindle';
import { createSignal } from 'rekindle/jsx';
import { setUserVolume } from 'rekindle/local-actions';
import * as slots from 'rekindle/slots';
import { modal, toast } from 'rekindle/ui';

const ITEM = 'set-volume';
const MAX = 200;

/** A typed volume as a percentage in range, or `undefined`. */
function parsePercent(text: string): number | undefined {
  const n = Number(text.trim().replace(/%$/, ''));
  return Number.isFinite(n) && n >= 0 && n <= MAX ? Math.round(n) : undefined;
}

/** The user the dialog is open for. */
let open: UserRef | undefined;
const [percent, setPercent] = createSignal(100);

function show(): void {
  if (!open) return;
  const user = open;
  modal(
    ({ close }) => (
      <modal title={`Volume for ${user.name || 'this user'}`}>
        <slider id="percent" label="Volume (%)" min={0} max={MAX} step={5} value={percent()}
          onChange={(n: number) => setPercent(Math.round(n))} />
        <input id="typed" label="Or type a percentage" placeholder="100" value={String(percent())}
          onInput={(t: string) => {
            const p = parsePercent(t);
            if (p !== undefined) setPercent(p);
          }} />
        <row gap="sm">
          <button id="apply" variant="primary" label="Apply" onPress={apply} />
          <button id="close" label="Close" onPress={() => {
            open = undefined;
            close();
          }} />
        </row>
      </modal>
    ),
    'volume',
  );
}

function apply(): void {
  if (!open) return;
  try {
    setUserVolume(open.id, percent());
    const whose = open.name ? `${open.name}'s` : 'their';
    toast(`Set ${whose} volume to ${percent()}%`, 'success');
  } catch (e) {
    toast(`Couldn't set the volume: ${e instanceof RekindleError ? e.code : e}`, 'error');
  }
}

export default definePlugin({
  activate() {
    try {
      slots.userMenuItem(new slots.MenuItem(ITEM, 'Set Volume…').icon('headphones'), (user) => {
        open = user;
        setPercent(100);
        show();
      });
    } catch (e) {
      log.warn(`no user menu on this client build: ${e instanceof RekindleError ? e.code : e}`);
    }
  },
});
