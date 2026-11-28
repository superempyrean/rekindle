// Permissions Viewer: "View Permissions" in the user and channel menus. For
// a member, it lists what they can do in the server; for a channel, what
// you can do in it. Administrator is shown as such, since it grants all.
//
// Everything comes from the client's own state (`read-client` for roles and
// your permissions, `read-users` for another member's).

import { definePlugin, log, RekindleError } from 'rekindle';
import { permissionNames, perms } from 'rekindle/consts';
import * as slots from 'rekindle/slots';
import * as state from 'rekindle/state';
import { For } from 'rekindle/jsx';
import { modal } from 'rekindle/ui';
import * as users from 'rekindle/users';

const ITEM = 'view-permissions';

/** The lines the dialog lists for `bits`. */
function describe(bits: bigint): string[] {
  if ((bits & perms.ADMINISTRATOR) !== 0n) return ['Administrator (every permission)'];
  const names = permissionNames(bits);
  return names.length ? names : ['No permissions'];
}

/**
 * `user` is the member's id, whose avatar heads the dialog. The host gives
 * `null` for a member whose roles the client hasn't loaded.
 */
function show(title: string, subtitle: string, bits: bigint | null | undefined, user?: string): void {
  const lines = bits == null ? ["The client hasn't loaded this member's roles."] : describe(bits).map((l) => `• ${l}`);
  modal(
    ({ close }) => (
      <modal title={title}>
        {user === undefined ? (
          <text>{subtitle}</text>
        ) : (
          <row gap="sm">
            <avatar variant="sm" user={user} />
            <text>{subtitle}</text>
          </row>
        )}
        <For each={lines}>{(line) => <text>{line}</text>}</For>
        <button id="close" label="Close" onPress={close} />
      </modal>
    ),
    'permissions',
  );
}

function add(what: string, f: () => void): void {
  try {
    f();
  } catch (e) {
    log.warn(`no ${what} on this client build: ${e instanceof RekindleError ? e.code : e}`);
  }
}

export default definePlugin({
  activate() {
    add('user menu', () =>
      slots.userMenuItem(new slots.MenuItem(ITEM, 'View Permissions').icon('shield'), (user, guild) => {
        if (guild === undefined) return;
        const where = state.guild(guild)?.name ?? 'this server';
        const name = user.name || state.displayName(user.id) || 'This member';
        show(`${name}'s permissions`, `In ${where}`, users.memberPermissions(user.id, guild), String(user.id));
      }),
    );
    add('channel menu', () =>
      slots.channelMenuItem(new slots.MenuItem(ITEM, 'View Permissions').icon('shield'), (channel) => {
        show('Your permissions', `In #${channel.name || 'this channel'}`, state.myPermissions(channel.id));
      }),
    );
  },
});
