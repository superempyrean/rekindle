// rekindle/events: react to client events by kind (no capability to
// register; each kind is delivered only with its capability: client structure
// and your own state with `read-client`, other people with `read-users`,
// message content with `read-messages`, the cursor with `pointer`).
//
//   const stop = events.on('message-created', (message) => { ... message.content ... });
//   events.on('selection-changed', (sel) => { ... sel.channel ... });
//   stop();   // no more message-created
//
// The callback gets the event's value; `onEvent(ev)` still sees every event.
// A plugin without `onEvent` or `onEvents` receives only the kinds its `on`
// callbacks need: the SDK subscribes to them after `activate`, and again
// whenever a callback is added or removed. A plugin with either handler
// receives every kind it's granted, unless it calls `subscribe`, which
// turns the automatic subscription off.

import * as raw from 'rekindle:plugin/host-events@0.12.0';
import type { Event, EventKind } from 'rekindle:plugin/events@0.12.0';
import { __registry, call, log } from 'rekindle';

export type { Event, EventKind };
export type {
  ConnectionState,
  DeletedMessage,
  GuildLeftReason,
  ReactionChange,
  RelationshipChange,
  SelectionChange,
} from 'rekindle:plugin/events@0.12.0';
export type SubscribeError = raw.SubscribeError;

/** An event's tag (`'message-created'`, `'typing'`, ...). */
export type EventTag = Event['tag'];
type Of<K extends EventTag> = Extract<Event, { tag: K }>;
type ValueOf<K extends EventTag> = Of<K> extends { val: infer V } ? V : undefined;

/** The kind each event is subscribed under. `dropped` always arrives. */
export const KIND_OF: Record<EventTag, EventKind | null> = {
  'selection-changed': 'selection-changed',
  connection: 'connection',
  window: 'window',
  'read-state': 'read-state',
  'guild-joined': 'guild',
  'guild-updated': 'guild',
  'guild-left': 'guild',
  'channel-created': 'channel',
  'channel-updated': 'channel',
  'channel-deleted': 'channel',
  'role-updated': 'role',
  'role-deleted': 'role',
  'emoji-updated': 'emoji',
  'my-voice': 'my-voice',
  'my-voice-left': 'my-voice',
  'my-presence': 'my-presence',
  'my-settings': 'my-settings',
  'reply-started': 'composer',
  'edit-started': 'composer',
  hook: 'hook',
  'account-switched': 'account',
  presence: 'presence',
  typing: 'typing',
  'voice-state': 'voice-state',
  'voice-left': 'voice-state',
  speaking: 'speaking',
  'member-joined': 'member',
  'member-updated': 'member',
  'member-left': 'member',
  relationship: 'relationship',
  'message-created': 'message',
  'message-edited': 'message',
  'message-deleted': 'message',
  'messages-bulk-deleted': 'message',
  reaction: 'reaction',
  'reactions-cleared': 'reaction',
  'poll-vote': 'poll-vote',
  pins: 'pins',
  raw: 'raw',
  'pointer-moved': 'pointer',
  dropped: null,
  'presence-sent': 'outgoing',
  'voice-state-sent': 'outgoing',
};

/** Whether the SDK picks the plugin's subscriptions; `undefined` until `activate` returns. */
let auto: boolean | undefined;

__registry.activated.push((listens) => {
  if (auto === undefined) auto = !listens;
  narrow();
});

/**
 * Subscribe to the kinds the `on` callbacks need, and `account` (persisted
 * values reload after a switch). A kind the manifest's capabilities don't
 * cover is logged.
 */
function narrow(): void {
  if (!auto) return;
  const wanted = new Set<EventKind>();
  for (const tag of __registry.event.keys()) {
    const kind = KIND_OF[tag as EventTag];
    if (kind) wanted.add(kind);
  }
  const silent = !wanted.has('account');
  wanted.add('account');
  for (const [kind, r] of raw.subscribe([...wanted])) {
    if (r.tag === 'err' && !(silent && kind === 'account')) {
      log.warn(`events.on: \`${kind}\` events won't arrive (${r.val})`);
    }
  }
}

/**
 * Call `handler` with the value of each event tagged `tag`, before `onEvent`.
 * Replaces an earlier handler for it. Returns a function that removes this
 * handler.
 */
export function on<K extends EventTag>(tag: K, handler: (value: ValueOf<K>, event: Of<K>) => void): () => void {
  const f = handler as (value: unknown, event: Event) => void;
  __registry.event.set(tag, f);
  narrow();
  return () => {
    if (__registry.event.get(tag) !== f) return;
    __registry.event.delete(tag);
    narrow();
  };
}

export function off(tag: EventTag): void {
  __registry.event.delete(tag);
  narrow();
}

/**
 * Receive only these kinds (`'message'`, `'typing'`, `'read-state'`, ...),
 * in place of the kinds the SDK picks from the `on` callbacks. Returns the
 * kinds that were refused, with why (`'not-granted'`, `'unavailable'`).
 */
export function subscribe(kinds: EventKind[]): Array<[EventKind, SubscribeError]> {
  auto = false;
  const refused: Array<[EventKind, SubscribeError]> = [];
  for (const [kind, r] of raw.subscribe(kinds)) if (r.tag === 'err') refused.push([kind, r.val]);
  return refused;
}

/**
 * Have `onIntercept` see these kinds before the client processes them
 * (needs `intercept`, and each kind's own capability). Returns the kinds
 * that were refused: `'not-granted'`, or `'unavailable'` for kinds that
 * don't come from Discord.
 */
export function intercept(kinds: EventKind[]): Array<[EventKind, SubscribeError]> {
  const refused: Array<[EventKind, SubscribeError]> = [];
  for (const [kind, r] of raw.intercept(kinds)) if (r.tag === 'err') refused.push([kind, r.val]);
  return refused;
}

/**
 * Has `onRequest` and `onResponse` see the client's REST requests on routes
 * of these kinds (needs `intercept-http`, and each kind's own capability).
 * Returns the kinds that were refused.
 */
export function interceptHttp(kinds: EventKind[]): Array<[EventKind, SubscribeError]> {
  const refused: Array<[EventKind, SubscribeError]> = [];
  for (const [kind, r] of raw.interceptHttp(kinds)) if (r.tag === 'err') refused.push([kind, r.val]);
  return refused;
}

/**
 * Narrow `onRequest`/`onResponse` to these routes, of the kinds
 * `interceptHttp` registered: `'GET /users/:id/profile'`. A `:name` segment
 * matches any one segment and a trailing `*` the rest; the query is
 * ignored. The host matches them before it calls the plugin. An empty list
 * takes every route of the kinds again. Throws with the index of the first
 * pattern the host refused.
 */
export function interceptHttpRoutes(patterns: string[]): void {
  call('events.interceptHttpRoutes', () => raw.interceptHttpRoutes(patterns));
}
