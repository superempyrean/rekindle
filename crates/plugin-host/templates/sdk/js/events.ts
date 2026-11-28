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
//
// `intercept` sees events of a kind before the client processes them, and
// `onRequest` and `onResponse` the client's REST requests on a route and
// their responses:
//
//   events.intercept('message-created', (m) => (m.content.includes('spoiler') ? events.drop() : undefined));
//   events.onResponse('GET /users/:id/profile', (res) => ({ ...res.json(), theme_colors: null }));

import * as rawImport from 'rekindle:plugin/host-events@0.14.0';
import type { Event, EventKind, EventPatch } from 'rekindle:plugin/events@0.14.0';
import type { Verdict } from 'rekindle:plugin/event-filter@0.14.0';
import type { HttpRequest, HttpResponse, RequestVerdict, ResponseVerdict } from 'rekindle:plugin/http-filter@0.14.0';
import { __registry, call, log, RekindleError, wit } from 'rekindle';

const raw = wit(rawImport);

export type { Event, EventKind };
export type {
  ConnectionState,
  DeletedMessage,
  GuildLeftReason,
  ReactionChange,
  RelationshipChange,
  SelectionChange,
} from 'rekindle:plugin/events@0.14.0';
export type SubscribeError = rawImport.SubscribeError;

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

// ---- Intercepts: events before the client processes them (needs `intercept`) ----


export type { EventPatch, Verdict };

/** What an `intercept` callback returns. `undefined` passes the event. */
export type Decision = Verdict | undefined | void;

/** The client processes the event unchanged. */
export const pass = (): Verdict => ({ tag: 'pass' });
/** The client never sees the event. */
export const drop = (): Verdict => ({ tag: 'drop' });
/** The client processes this event instead. It must be of the same kind. */
export const replace = (event: Event): Verdict => ({ tag: 'replace', val: event });
/** The client processes the event with these changes: `patch({ tag: 'content', val: 'hi' }, { tag: 'remove-embeds' })`. */
export const patch = (...patches: EventPatch[]): Verdict => ({ tag: 'patch', val: patches });

const filters = new Map<string, (value: unknown, event: Event) => Decision>();

/**
 * Call `handler` with the value of each event tagged `tag` before the client
 * processes it (needs `intercept`, and the kind's own capability). It
 * returns `pass()`, `drop()`, `replace(event)` or `patch(...)`, and
 * `undefined` passes. It runs on the client's hot path with the render
 * budget, and over the budget the event passes. Replaces an earlier
 * handler for `tag`. Returns a function that removes this handler.
 *
 *   events.intercept('message-created', (m) => (m.content.includes(word) ? events.drop() : undefined));
 */
export function intercept<K extends EventTag>(tag: K, handler: (value: ValueOf<K>, event: Of<K>) => Decision): () => void {
  const f = handler as (value: unknown, event: Event) => Decision;
  const kind = KIND_OF[tag];
  if (!kind) throw new RekindleError('events.intercept', 'unavailable', `\`${tag}\` events can't be intercepted`);
  filters.set(tag, f);
  const refused = registerFilters().find(([k]) => k === kind);
  if (refused) {
    filters.delete(tag);
    registerFilters();
    throw new RekindleError('events.intercept', refused[1], `events.intercept: \`${tag}\`: ${refused[1]}`);
  }
  return () => {
    if (filters.get(tag) !== f) return;
    filters.delete(tag);
    registerFilters();
  };
}

/** Tell the host the kinds the intercept handlers need. The kinds it refused. */
function registerFilters(): Array<[EventKind, SubscribeError]> {
  const kinds = new Set<EventKind>();
  for (const tag of filters.keys()) {
    const k = KIND_OF[tag as EventTag];
    if (k) kinds.add(k);
  }
  const refused: Array<[EventKind, SubscribeError]> = [];
  for (const [kind, r] of raw.intercept([...kinds])) if (r.tag === 'err') refused.push([kind, r.val]);
  return refused;
}

/** A value an intercept callback returned, as the verdict it stands for. */
function verdict(out: Decision): Verdict {
  return out && typeof out === 'object' && 'tag' in out ? out : { tag: 'pass' };
}

__registry.filters.event = (ev) => {
  const f = filters.get(ev.tag);
  if (!f) return undefined;
  return verdict(f('val' in ev ? ev.val : undefined, ev));
};

// ---- REST routes: the client's requests to Discord (needs `intercept-http`) ----

/** A request or response on a route, with what the route's `:name` segments matched. */
export interface Routed {
  /** What each `:name` segment matched, by name. */
  readonly params: Record<string, string>;
  /** The body parsed as JSON. Throws if there is none or it isn't JSON. */
  json<T = any>(): T;
}

/** A request, without its headers. */
export type Request = HttpRequest & Routed;
/** A response, without its headers. */
export type Response = HttpResponse & Routed;

/**
 * What a request callback returns: `undefined` sends the request as it is,
 * `drop()` never sends it (the client sees a failed request), and a string
 * or any other value is the body sent instead, a value as JSON.
 */
export type RequestAnswer = undefined | void | string | object | typeof DROPPED;
/** What a response callback returns: `undefined` passes it, a string or any other value is the body the client reads instead. */
export type ResponseAnswer = undefined | void | string | object;

const DROPPED = Symbol('drop');
/** For a request callback: never send the request. */
export const dropRequest = (): typeof DROPPED => DROPPED;

interface Route {
  pattern: string;
  method?: string;
  segments: string[];
  rest: boolean;
  request?: (req: Request) => RequestAnswer;
  response?: (res: Response) => ResponseAnswer;
}

const routes: Route[] = [];

/** The kinds whose REST routes the host knows. */
const ROUTABLE: EventKind[] = ['message', 'reaction', 'poll-vote', 'pins', 'typing', 'member', 'relationship', 'guild', 'channel', 'role', 'emoji'];

function parse(pattern: string): Route {
  const s = pattern.trim();
  const space = s.indexOf(' ');
  const method = space > 0 ? s.slice(0, space).toUpperCase() : undefined;
  const path = space > 0 ? s.slice(space + 1).trim() : s;
  if (!path.startsWith('/')) throw new RekindleError('events.route', 'invalid', `\`${pattern}\` isn't a route: a route is a path, optionally after a method: 'GET /users/:id/profile'`);
  const segments = path.slice(1).split('/');
  const rest = segments[segments.length - 1] === '*';
  if (rest) segments.pop();
  return { pattern: s, method, segments, rest };
}

function matches(r: Route, method: string, path: string): Record<string, string> | undefined {
  if (r.method && r.method !== method.toUpperCase()) return undefined;
  const got = path.split(/[?#]/)[0].split('/').filter((s) => s !== '');
  if (got.length < r.segments.length || (!r.rest && got.length !== r.segments.length)) return undefined;
  const params: Record<string, string> = {};
  for (let i = 0; i < r.segments.length; i++) {
    const want = r.segments[i];
    if (want.startsWith(':')) params[want.slice(1)] = got[i];
    else if (want !== got[i]) return undefined;
  }
  return params;
}

function route(pattern: string, set: (r: Route) => void): void {
  const parsed = parse(pattern);
  let r = routes.find((x) => x.pattern === parsed.pattern);
  if (!r) {
    r = parsed;
    routes.push(r);
  }
  set(r);
  const refused = raw.interceptHttp(ROUTABLE).filter(([, res]) => res.tag === 'err');
  if (refused.length === ROUTABLE.length) {
    throw new RekindleError('events.route', 'not-granted', `\`${pattern}\`: the manifest needs \`intercept-http\` and the capability of the route's kind`);
  }
  call('events.route', () => raw.interceptHttpRoutes(routes.map((x) => x.pattern)));
}

/**
 * Call `handler` with each REST request the client is about to send on a
 * route that matches `pattern`, such as `'POST /channels/:id/messages'`. A
 * `:name` segment matches any one segment, and `req.params.name` has what
 * it matched. A trailing `*` matches the rest of the path, and the query
 * is ignored. The request carries the method, the path and the body, never
 * the headers. Requests on other routes never reach the plugin. Needs
 * `intercept-http`, and the capability of the route's kind.
 *
 *   events.onRequest('POST /channels/:id/messages', (req) => {
 *     const body = req.json();
 *     return { ...body, content: body.content.replaceAll('teh', 'the') };
 *   });
 */
export function onRequest(pattern: string, handler: (req: Request) => RequestAnswer): void {
  route(pattern, (r) => (r.request = handler));
}

/**
 * Call `handler` with the response to each request on a route that matches
 * `pattern`, before the client reads it. Returning a value replaces the
 * body (an object as JSON), and `undefined` passes it. The status stays.
 * Snowflakes in Discord's JSON are strings: a plugin that turns one into a
 * number loses its last digits.
 *
 *   events.onResponse('GET /users/:id/profile', (res) => {
 *     const p = res.json();
 *     delete p.user_profile?.theme_colors;
 *     return p;
 *   });
 */
export function onResponse(pattern: string, handler: (res: Response) => ResponseAnswer): void {
  route(pattern, (r) => (r.response = handler));
}

function routed<T extends { body?: string }>(x: T, params: Record<string, string>): T & Routed {
  return {
    ...x,
    params,
    json() {
      if (x.body === undefined) throw new Error(`no body to parse`);
      return JSON.parse(x.body);
    },
  };
}

const body = (out: string | object): string => (typeof out === 'string' ? out : JSON.stringify(out));

__registry.filters.request = (r): RequestVerdict | undefined => {
  const req = r as HttpRequest;
  for (const r of routes) {
    const params = r.request && matches(r, req.method, req.path);
    if (!params) continue;
    const out = r.request!(routed(req, params));
    if (out === DROPPED) return { tag: 'drop' };
    return out === undefined || out === null ? { tag: 'pass' } : { tag: 'replace', val: body(out as string | object) };
  }
  return undefined;
};

__registry.filters.response = (r): ResponseVerdict | undefined => {
  const res = r as HttpResponse;
  for (const r of routes) {
    const params = r.response && matches(r, res.method, res.path);
    if (!params) continue;
    const out = r.response!(routed(res, params));
    return out === undefined || out === null ? { tag: 'pass' } : { tag: 'replace', val: body(out) };
  }
  return undefined;
};
