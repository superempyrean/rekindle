// Permissions Viewer, after Vencord's PermissionsViewer.
//
// - "View Permissions" in a member's menu, and the Permissions section of
//   their profile, open a dialog with what they can do in the server and
//   which of their roles grants it. Its Roles tab lists their roles, and a
//   role opens that role's own permissions.
// - "View Permissions" in a channel's menu shows what the user can do in
//   it, and the channel's overwrites for roles and members.
//
// Everything comes from the client's own state: `read-client` for roles,
// channels and the user's own permissions, `read-users` for another
// member's. The host gives `null` for a member whose roles the client
// hasn't loaded.

import { definePlugin, log, RekindleError, type UserRef } from 'rekindle';
import { perms, permissionNames } from 'rekindle/consts';
import { createSignal, For, Show } from 'rekindle/jsx';
import * as slots from 'rekindle/slots';
import * as state from 'rekindle/state';
import { modal } from 'rekindle/ui';
import * as users from 'rekindle/users';

const ITEM = 'view-permissions';

type Role = NonNullable<ReturnType<typeof state.role>>;

/** Each permission bit with its name, lowest first. */
const BITS: [bigint, string][] = Object.values(perms)
  .map((b) => [b, permissionNames(b)[0]] as [bigint, string])
  .filter(([, n]) => n !== undefined);

/** A role's name as the client shows it: `@everyone` for the guild's own. */
function roleName(r: Role): string {
  return r.id === r.guild ? '@everyone' : r.name;
}

/** The member's roles, highest first, with `@everyone` last. */
function memberRoles(guild: bigint, user: bigint): Role[] {
  const member = users.member(guild, user);
  const mine = new Set(Array.from(member?.roles ?? [], (r) => String(r)));
  return state.roles(guild).filter((r) => mine.has(String(r.id)) || r.id === guild);
}

/** One permission line: its name and where it comes from. */
interface Line {
  name: string;
  from: string;
}

function grants(guild: bigint, user: bigint, bits: bigint): Line[] {
  const g = state.guild(guild);
  if (g && g.owner === user) return [{ name: 'Every permission', from: 'Server owner' }];
  const roles = memberRoles(guild, user);
  const admins = roles.filter((r) => (r.permissions & perms.ADMINISTRATOR) !== 0n);
  if (admins.length > 0) {
    return [{ name: 'Administrator (every permission)', from: admins.map(roleName).join(', ') }];
  }
  return BITS.filter(([b]) => (bits & b) !== 0n).map(([b, name]) => ({
    name,
    from: roles
      .filter((r) => (r.permissions & b) !== 0n)
      .map(roleName)
      .join(', '),
  }));
}

const [tab, setTab] = createSignal('permissions');
const [picked, setPicked] = createSignal<Role | undefined>(undefined);

function lineRow(line: Line) {
  return (
    <row gap="sm" align="start">
      <icon name="check" size={16} />
      <column gap="xs">
        <text>{line.name}</text>
        <Show when={line.from !== ''}>
          <text variant="muted">{line.from}</text>
        </Show>
      </column>
    </row>
  );
}

function rolePermissions(role: Role) {
  const names = (role.permissions & perms.ADMINISTRATOR) !== 0n
    ? ['Administrator (every permission)']
    : permissionNames(role.permissions);
  return (
    <column gap="sm">
      <row gap="sm" align="center">
        <button id="back" variant="icon" icon="reply" label="Back to roles" onPress={() => setPicked(undefined)} />
        <text variant="subheading">{roleName(role)}</text>
      </row>
      <scroll maxHeight={360}>
        <For each={names.length ? names : ['No permissions']}>{(n) => lineRow({ name: n, from: '' })}</For>
      </scroll>
    </column>
  );
}

function showMember(user: UserRef, guild: bigint): void {
  const where = state.guild(guild)?.name ?? 'this server';
  const name = user.name || state.displayName(user.id) || 'This member';
  setTab('permissions');
  setPicked(undefined);
  modal(
    () => {
      const bits = users.memberPermissions(user.id, guild);
      const roles = memberRoles(guild, user.id);
      return (
        <modal title={`${name}'s permissions`}>
          <row gap="sm" align="center">
            <avatar variant="sm" user={String(user.id)} />
            <text variant="muted">{`In ${where}`}</text>
          </row>
          <tabs id="tab" value={tab()} onChange={(v: string) => { setTab(v); setPicked(undefined); }}>
            <tab value="permissions">Permissions</tab>
            <tab value="roles">{`Roles (${roles.length})`}</tab>
          </tabs>
          <Show when={tab() === 'permissions'}>
            <Show when={bits != null} fallback={<text variant="muted">The client hasn't loaded this member's roles.</text>}>
              <scroll maxHeight={360}>
                <For each={grants(guild, user.id, bits ?? 0n)}>{lineRow}</For>
              </scroll>
            </Show>
          </Show>
          <Show when={tab() === 'roles'}>
            <Show when={picked()} fallback={
              <scroll maxHeight={360}>
                <For each={roles}>{(r) => (
                  <row variant="tile" gap="sm" align="center" justify="between" onPress={() => setPicked(r)}>
                    <text><span color={r.color}>{roleName(r)}</span></text>
                    <text variant="muted">{`${permissionNames(r.permissions).length} permissions`}</text>
                  </row>
                )}</For>
              </scroll>
            }>
              {rolePermissions(picked()!)}
            </Show>
          </Show>
        </modal>
      );
    },
    'permissions',
  );
}

/** Who an overwrite is for. */
function overwriteName(guild: bigint | undefined, id: bigint, member: boolean): string {
  if (member) return state.displayName(id) ?? state.user(id)?.username ?? `User ${id}`;
  if (guild === undefined) return `Role ${id}`;
  const r = state.role(guild, id);
  return r ? roleName(r) : `Role ${id}`;
}

function showChannel(channel: bigint, name: string): void {
  const c = state.channel(channel);
  const guild = c?.guild;
  setTab('you');
  modal(
    () => {
      const mine = state.myPermissions(channel);
      const admin = (mine & perms.ADMINISTRATOR) !== 0n;
      const overwrites = state.permissionOverwrites(channel);
      return (
        <modal title={`Permissions in #${name || 'this channel'}`}>
          <tabs id="tab" value={tab()} onChange={(v: string) => setTab(v)}>
            <tab value="you">You</tab>
            <tab value="overwrites">{`Overwrites (${overwrites.length})`}</tab>
          </tabs>
          <Show when={tab() === 'you'}>
            <scroll maxHeight={360}>
              <For each={admin ? ['Administrator (every permission)'] : permissionNames(mine)}>
                {(n) => lineRow({ name: n, from: '' })}
              </For>
            </scroll>
          </Show>
          <Show when={tab() === 'overwrites'}>
            <Show when={overwrites.length > 0} fallback={<text variant="muted">This channel has no overwrites. It follows the server's roles.</text>}>
              <scroll maxHeight={360}>
                <For each={overwrites}>{(o) => (
                  <column variant="tile" gap="xs">
                    <row gap="sm" align="center">
                      <icon name={o.member ? 'user' : 'shield'} size={16} />
                      <text variant="subheading">{overwriteName(guild, o.id, o.member)}</text>
                    </row>
                    <Show when={o.allow !== 0n}>
                      <text><span token="text-positive">Allowed: </span>{permissionNames(o.allow).join(', ')}</text>
                    </Show>
                    <Show when={o.deny !== 0n}>
                      <text><span token="text-danger">Denied: </span>{permissionNames(o.deny).join(', ')}</text>
                    </Show>
                  </column>
                )}</For>
              </scroll>
            </Show>
          </Show>
        </modal>
      );
    },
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
      slots.userMenuItem(new slots.MenuItem(ITEM, 'View Permissions').icon('shield').when('in-guild'), (user, guild) => {
        const g = guild ?? state.selection().guild;
        if (g !== undefined) showMember(user, g);
      }),
    );
    add('channel menu', () =>
      slots.channelMenuItem(new slots.MenuItem(ITEM, 'View Permissions').icon('shield'), (channel) => {
        showChannel(channel.id, channel.name);
      }),
    );
    add('profile section', () =>
      slots.profileSections.add({
        id: 'permissions',
        title: 'Permissions',
        render: (user) => () => {
          const guild = state.selection().guild;
          if (guild === undefined) return <text variant="muted">Open a server to see this member's permissions in it.</text>;
          const bits = users.memberPermissions(user.id, guild);
          const lines = bits == null ? [] : grants(guild, user.id, bits);
          const summary = bits == null
            ? "The client hasn't loaded this member's roles."
            : lines.length === 1 && (lines[0].name.startsWith('Administrator') || lines[0].name === 'Every permission')
              ? lines[0].name
              : `${lines.length} permissions in ${state.guild(guild)?.name ?? 'this server'}`;
          return (
            <column>
              <row gap="sm" align="center" justify="between">
                <text variant="muted">{summary}</text>
                <Show when={bits != null}>
                  <button id="open" variant="secondary" label="View" onPress={() => showMember(user, guild)} />
                </Show>
              </row>
            </column>
          );
        },
      }),
    );
  },
});
