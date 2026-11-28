// rekindle/commands: local slash commands (needs `ui`), listed next to the
// client's own and marked with your plugin's name. Options arrive typed,
// by name.
//
//   commands.add({
//     name: 'shrug',
//     description: 'Append a shrug',
//     options: { message: commands.option.text('What to say') },
//     run: ({ message }) => commands.insert(`${message ?? ''} ¯\\_(ツ)_/¯`),
//   });
//
// `register` with a `SlashCommand` does the same, with the values read by
// name from the invocation: `commands.text(inv, 'message')`.
//
// Replies: `local` (an "only you can see this" message), `insert` (into the
// composer), `send` (as your message; needs `compose`, and still passes every
// compose hook), or nothing.

import * as rawImport from 'rekindle:plugin/ui@0.14.0';
import type { CommandOption, CommandReply, Invocation, OptionKind, OptionValue } from 'rekindle:plugin/command-types@0.14.0';
import type { Span } from 'rekindle:plugin/types@0.14.0';
import { __registry, call, span, wit } from 'rekindle';

const raw = wit(rawImport);

export type { CommandReply, Invocation, OptionKind, OptionValue };

/** A slash command, built up. */
export class SlashCommand {
  readonly options: CommandOption[] = [];
  inGuilds = true;
  inDms = true;

  /** `name`: lower-case, 1-32 characters. */
  constructor(
    readonly name: string,
    readonly description: string,
  ) {}

  option(name: string, description: string, kind: OptionKind, required = false): this {
    this.options.push({ name, description, kind, required, choices: [], min: undefined, max: undefined, autocomplete: false });
    return this;
  }
  text(name: string, description: string, required = false): this {
    return this.option(name, description, 'text', required);
  }
  boolean(name: string, description: string, required = false): this {
    return this.option(name, description, 'boolean', required);
  }
  integer(name: string, description: string, required = false): this {
    return this.option(name, description, 'integer', required);
  }
  number(name: string, description: string, required = false): this {
    return this.option(name, description, 'number', required);
  }
  user(name: string, description: string, required = false): this {
    return this.option(name, description, 'user', required);
  }
  channel(name: string, description: string, required = false): this {
    return this.option(name, description, 'channel', required);
  }
  /** One of `choices`, as `[label, value]` pairs. */
  choice(name: string, description: string, choices: Array<[string, string]>, required = false): this {
    this.option(name, description, 'choice', required);
    this.options[this.options.length - 1].choices = choices;
    return this;
  }
  /** Ask for suggestions on the last option as the user types (`register`'s `complete`, or `onAutocomplete`). */
  autocomplete(): this {
    const last = this.options[this.options.length - 1];
    if (last) last.autocomplete = true;
    return this;
  }
  guildsOnly(): this {
    this.inDms = false;
    return this;
  }
  dmsOnly(): this {
    this.inGuilds = false;
    return this;
  }
}

/**
 * Register a slash command. `run`, if given, answers it (instead of
 * `onSlashCommand`); `complete`, if given, answers autocomplete for it
 * (instead of `onAutocomplete`).
 */
export function register(
  command: SlashCommand,
  run?: (inv: Invocation) => CommandReply | undefined | void,
  complete?: (option: string, partial: string) => Array<[string, string]> | undefined | void,
): void {
  const { name, description, options, inGuilds, inDms } = command;
  call('commands.register', () => raw.registerSlashCommand({ name, description, options, inGuilds, inDms }));
  if (run) __registry.slash.set(name, run);
  if (complete) __registry.autocomplete.set(name, complete);
}

export function unregister(name: string): void {
  raw.unregisterSlashCommand(name);
  __registry.slash.delete(name);
  __registry.autocomplete.delete(name);
}

function opt(inv: Invocation, name: string): OptionValue | undefined {
  return inv.options.find(([n]) => n === name)?.[1];
}

/** A text (or choice) option's value. */
export function text(inv: Invocation, name: string): string | undefined {
  const v = opt(inv, name);
  return v?.tag === 'text' || v?.tag === 'choice' ? v.val : undefined;
}

export function boolean(inv: Invocation, name: string): boolean | undefined {
  const v = opt(inv, name);
  return v?.tag === 'boolean' ? v.val : undefined;
}

/** An integer option (a bigint: options are 64-bit). */
export function integer(inv: Invocation, name: string): bigint | undefined {
  const v = opt(inv, name);
  return v?.tag === 'integer' ? v.val : undefined;
}

export function number(inv: Invocation, name: string): number | undefined {
  const v = opt(inv, name);
  return v?.tag === 'number' ? v.val : undefined;
}

/** A user, channel or role option's id. */
export function id(inv: Invocation, name: string): bigint | undefined {
  const v = opt(inv, name);
  return v?.tag === 'user' || v?.tag === 'channel' || v?.tag === 'role' ? v.val : undefined;
}

/**
 * An option of a command for `add`, made with `text`, `boolean`, `integer`,
 * `number`, `user`, `channel`, `role` or `choice`. `T` is its value's type,
 * `R` whether it's required.
 */
export interface Option<T, R extends boolean> {
  readonly kind: OptionKind;
  readonly description: string;
  readonly required: R;
  readonly choices?: Array<[string, string]>;
  readonly min?: number;
  readonly max?: number;
  readonly autocomplete?: (partial: string) => Array<[string, string]> | undefined | void;
  /** Never set: carries `T` for the types. */
  readonly __value?: T;
}

export interface OptionSettings {
  /** The user has to fill it in. */
  required?: boolean;
  /** Suggestions as the user types, as `[label, value]` pairs. Answer fast. */
  autocomplete?: (partial: string) => Array<[string, string]> | undefined | void;
  /** An `integer` or `number` option's bounds. */
  min?: number;
  max?: number;
}

type RequiredSettings = OptionSettings & { required: true };

/** An option builder: `{ required: true }` makes the value non-optional in `run`. */
export interface OptionBuilder<T> {
  (description: string, settings: RequiredSettings): Option<T, true>;
  (description: string, settings?: OptionSettings): Option<T, false>;
}

/** The values `run` receives: a required option's value, or an optional one's or `undefined`. */
export type Values<O extends Record<string, Option<unknown, boolean>>> = {
  [K in keyof O]: O[K] extends Option<infer T, true> ? T : O[K] extends Option<infer T, boolean> ? T | undefined : never;
};

/** A command for `add`. */
export interface Command<O extends Record<string, Option<unknown, boolean>>> {
  /** Lower-case, 1-32 characters. */
  name: string;
  description: string;
  /** In the order the client shows them. */
  options?: O;
  /** Offered only in servers, or only in DMs. */
  only?: 'guilds' | 'dms';
  run(values: Values<O>, inv: Invocation): CommandReply | undefined | void;
}

function builder<T>(kind: OptionKind): OptionBuilder<T> {
  return ((description: string, s: OptionSettings = {}) => ({
    kind,
    description,
    required: s.required ?? false,
    autocomplete: s.autocomplete,
    min: s.min,
    max: s.max,
  })) as OptionBuilder<T>;
}

/** One of `choices`, as `[label, value]` pairs; the value arrives. */
function choice<const C extends ReadonlyArray<readonly [string, string]>>(description: string, choices: C, settings: RequiredSettings): Option<C[number][1], true>;
function choice<const C extends ReadonlyArray<readonly [string, string]>>(description: string, choices: C, settings?: OptionSettings): Option<C[number][1], false>;
function choice(description: string, choices: ReadonlyArray<readonly [string, string]>, settings?: OptionSettings): Option<string, boolean> {
  return { ...builder<string>('choice')(description, settings), choices: choices.map(([l, v]) => [l, v] as [string, string]) };
}

/** Option builders for `add`, by kind: `commands.option.text('What to say', { required: true })`. */
export const option = {
  text: builder<string>('text'),
  boolean: builder<boolean>('boolean'),
  /** A 64-bit integer, as a bigint. */
  integer: builder<bigint>('integer'),
  number: builder<number>('number'),
  /** A user's id. */
  user: builder<bigint>('user'),
  /** A channel's id. */
  channel: builder<bigint>('channel'),
  /** A role's id. */
  role: builder<bigint>('role'),
  choice,
};

/** One option's value, as `add` passes it. */
function valueOf(v: OptionValue): unknown {
  return 'val' in v ? v.val : undefined;
}

/**
 * Register a slash command with named options. `run` receives their values
 * by name, typed from the options. Returns a function that unregisters it.
 */
export function add<O extends Record<string, Option<unknown, boolean>> = Record<never, never>>(command: Command<O>): () => void {
  const entries = Object.entries(command.options ?? {}) as Array<[string, Option<unknown, boolean>]>;
  const options: CommandOption[] = entries.map(([name, o]) => ({
    name,
    description: o.description,
    kind: o.kind,
    required: o.required,
    choices: o.choices ?? [],
    min: o.min,
    max: o.max,
    autocomplete: o.autocomplete !== undefined,
  }));
  const { name, description } = command;
  call('commands.add', () =>
    raw.registerSlashCommand({ name, description, options, inGuilds: command.only !== 'dms', inDms: command.only !== 'guilds' }),
  );
  __registry.slash.set(name, (inv) => {
    const values: Record<string, unknown> = {};
    for (const [n, v] of inv.options) values[n] = valueOf(v);
    return command.run(values as Values<O>, inv);
  });
  const completers = new Map(entries.filter(([, o]) => o.autocomplete).map(([n, o]) => [n, o.autocomplete!]));
  if (completers.size > 0) __registry.autocomplete.set(name, (opt, partial) => completers.get(opt)?.(partial));
  else __registry.autocomplete.delete(name);
  return () => unregister(name);
}

/** An "only you can see this" reply: plain text or spans. */
export function local(content: string | Span[]): CommandReply {
  return { tag: 'local', val: typeof content === 'string' ? [span(content)] : content };
}

/** Put `text` in the composer for the user to edit and send. */
export function insert(text: string): CommandReply {
  return { tag: 'insert', val: text };
}

/** Send `text` as the user's message (needs `compose`). */
export function send(text: string): CommandReply {
  return { tag: 'send', val: text };
}

export function none(): CommandReply {
  return { tag: 'none' };
}
