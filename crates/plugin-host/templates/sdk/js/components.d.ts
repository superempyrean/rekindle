// Generated from crates/plugin-api/components.toml by the plugin host's `components` test. Do not edit.
//
// The `ui-tree` components as JSX elements: `<button variant="ghost" onPress={...}>`.
// A prop with a hyphen in the schema is camelCase here: `max-height` is `maxHeight`.

import type { Color, Modifiers } from 'rekindle:plugin/types@0.14.0';

/** An icon name the schema lists. A host may draw fewer: see `icons()`. */
export type IconName =
  | 'star'
  | 'bookmark'
  | 'note'
  | 'palette'
  | 'bolt'
  | 'heart'
  | 'bell'
  | 'gear'
  | 'link'
  | 'search'
  | 'sparkle'
  | 'eye'
  | 'eye-off'
  | 'clock'
  | 'pin'
  | 'puzzle'
  | 'translate'
  | 'microphone'
  | 'headphones'
  | 'camera'
  | 'shield'
  | 'lock'
  | 'user'
  | 'users'
  | 'chat'
  | 'reply'
  | 'copy'
  | 'trash'
  | 'edit'
  | 'check'
  | 'cross'
  | 'info'
  | 'warning'
  | 'download'
  | 'upload'
  | 'globe'
  | 'code'
  | 'hash'
  | 'at'
  | 'smile'
  | 'image'
  | 'music'
  | 'play'
  | 'pause'
  | 'screen'
  | 'mobile'
  | 'browser'
  | 'controller'
;

/** What every event handler receives besides its value. */
export interface TreeEventInfo {
  node: number;
  kind: string;
  modifiers: Modifiers;
}

/** The props every component takes. */
export interface CommonProps {
  /** A handle for tests and for hosts that draw the tree as a panel. */
  id?: string;
  /** Matches the node with the one with the same key shown before. */
  key?: string | number;
}

/** A paragraph of text, from its `#text` and `span` children. */
export interface TextProps extends CommonProps {
  variant?: 'body' | 'muted' | 'heading' | 'subheading' | 'code' | 'danger';
  /** At most this many lines, then an ellipsis. */
  lines?: number;
  children?: unknown;
}

/** A run of styled text inside `text`, from its `#text` children. */
export interface SpanProps extends CommonProps {
  /** Bold. */
  bold?: boolean;
  /** In the code font. */
  code?: boolean;
  /** A plugin colour. */
  color?: Color;
  /** Italic. */
  italic?: boolean;
  /** A theme token for the colour, such as `text-muted`. It wins over `color`. */
  token?: string;
  children?: string | number | (string | number)[];
  onPress?: (event: TreeEventInfo) => void;
}

/** A button. Its label is `label`, or its `#text` children. */
export interface ButtonProps extends CommonProps {
  variant?: 'secondary' | 'primary' | 'danger' | 'ghost' | 'pill' | 'icon';
  /** Highlighted, as a toggle that is on. */
  active?: boolean;
  /** Drawn dimmed. Presses don't arrive. */
  disabled?: boolean;
  /** One of `icons()`. */
  icon?: IconName;
  /** The text, and the tooltip of an `icon` button. */
  label?: string;
  /** Shown on hover. */
  tooltip?: string;
  children?: string | number | (string | number)[];
  onPress?: (event: TreeEventInfo) => void;
}

/** A text field. `input` fires per keystroke, coalesced to the latest value per host tick, and `submit` on Enter. */
export interface InputProps extends CommonProps {
  variant?: 'default' | 'search' | 'multiline';
  /** Takes the keyboard focus when its root opens. */
  autofocus?: boolean;
  /** A label above the field. */
  label?: string;
  /** At most this many characters. */
  maxLength?: number;
  /** Shown while it is empty. */
  placeholder?: string;
  /** The text. A value equal to the last one the host reported is ignored, so a controlled field never fights the user's typing. */
  value?: string;
  onInput?: (value: string, event: TreeEventInfo) => void;
  onSubmit?: (value: string, event: TreeEventInfo) => void;
}

/** An on/off switch with a label. */
export interface SwitchProps extends CommonProps {
  /** A second line under the label. */
  description?: string;
  /** What it turns on. */
  label?: string;
  /** Its state. */
  on?: boolean;
  onChange?: (value: boolean, event: TreeEventInfo) => void;
}

/** A drop-down. `change` carries the index picked. */
export interface SelectProps extends CommonProps {
  /** A label beside it. */
  label?: string;
  /** The choices. */
  options?: string[];
  /** The index of the chosen one. */
  selected?: number;
  onChange?: (value: number, event: TreeEventInfo) => void;
}

/** A slider. `change` carries the value. */
export interface SliderProps extends CommonProps {
  /** A label above it. */
  label?: string;
  /** Labels spread evenly under it. */
  markers?: string[];
  /** The highest value. */
  max?: number;
  /** The lowest value. */
  min?: number;
  /** The step between values. */
  step?: number;
  /** The value. */
  value?: number;
  onChange?: (value: number, event: TreeEventInfo) => void;
}

/** A colour swatch that opens a picker. `change` carries the colour. */
export interface ColorPickerProps extends CommonProps {
  /** A label beside it. */
  label?: string;
  /** The colour. */
  value?: Color;
  onChange?: (value: Color, event: TreeEventInfo) => void;
}

/** A row of `tab` children with one selected. `change` carries the `value` of the tab picked. */
export interface TabsProps extends CommonProps {
  variant?: 'underline' | 'pill';
  /** The `value` of the selected tab. */
  value?: string;
  children?: unknown;
  onChange?: (value: string, event: TreeEventInfo) => void;
}

/** One tab of `tabs`. Its label is its `#text` children. */
export interface TabProps extends CommonProps {
  /** What `change` reports when this tab is picked. */
  value?: string;
  children?: string | number | (string | number)[];
}

/** Lays its children out left to right. */
export interface RowProps extends CommonProps {
  variant?: 'plain' | 'tile' | 'card';
  /** Across the row. */
  align?: 'start' | 'center' | 'end' | 'stretch';
  /** Space between the children. */
  gap?: 'xs' | 'sm' | 'md' | 'lg' | 'xl';
  /** Along the row. */
  justify?: 'start' | 'center' | 'end' | 'between';
  /** Wraps onto more lines. */
  wrap?: boolean;
  children?: unknown;
  onPress?: (event: TreeEventInfo) => void;
}

/** Lays its children out top to bottom. */
export interface ColumnProps extends CommonProps {
  variant?: 'plain' | 'tile' | 'card';
  /** Across the column. */
  align?: 'start' | 'center' | 'end' | 'stretch';
  /** Space between the children. */
  gap?: 'xs' | 'sm' | 'md' | 'lg' | 'xl';
  /** Along the column. */
  justify?: 'start' | 'center' | 'end' | 'between';
  /** Wraps into more columns. */
  wrap?: boolean;
  children?: unknown;
  onPress?: (event: TreeEventInfo) => void;
}

/** Scrolls its children when they are taller than `max-height`. */
export interface ScrollProps extends CommonProps {
  /** Lays the children out in this many columns. */
  columns?: number;
  /** In logical pixels. */
  maxHeight?: number;
  children?: unknown;
}

/** A horizontal rule. */
export interface SeparatorProps extends CommonProps {
}

/** A user's avatar, drawn the client's way. */
export interface AvatarProps extends CommonProps {
  variant?: 'md' | 'sm' | 'lg';
  /** The user's id. */
  user?: string;
  onPress?: (event: TreeEventInfo) => void;
}

/** One of the client's icons. */
export interface IconProps extends CommonProps {
  /** Its colour. */
  color?: Color;
  /** One of `icons()`. */
  name?: IconName;
  /** In logical pixels. */
  size?: number;
}

/** One of the plugin's images, registered with `ui.register-image`. */
export interface ImageProps extends CommonProps {
  /** The image's id. */
  asset?: string;
  /** In logical pixels. */
  height?: number;
  /** In logical pixels. */
  width?: number;
}

/** A small count or label, from its `#text` children. */
export interface BadgeProps extends CommonProps {
  variant?: 'mention' | 'new';
  children?: string | number | (string | number)[];
}

/** A key/value row, such as ("Created", "3 years ago"). */
export interface FieldProps extends CommonProps {
  /** The key. */
  label?: string;
  /** The value. */
  value?: string;
}

/** An editable table. `change` carries the rows, row after row, `columns` cells each. */
export interface TableProps extends CommonProps {
  /** The column headings. */
  columns?: string[];
  /** A label above it. */
  label?: string;
  /** The cells, row after row. */
  rows?: string[];
  onChange?: (value: string[], event: TreeEventInfo) => void;
}

/** An editable list of strings. `change` carries the items. */
export interface StringListProps extends CommonProps {
  /** The strings. */
  items?: string[];
  /** A label above it. */
  label?: string;
  /** Shown in the field that adds one. */
  placeholder?: string;
  onChange?: (value: string[], event: TreeEventInfo) => void;
}

/** The root of a `popout` surface, beside one of the plugin's slot items. */
export interface PopoutProps extends CommonProps {
  /** Its title. */
  title?: string;
  children?: unknown;
  onDismiss?: (event: TreeEventInfo) => void;
}

/** The root of a `modal` surface. A plugin has one modal open at a time. */
export interface ModalProps extends CommonProps {
  /** Its title. */
  title?: string;
  children?: unknown;
  onDismiss?: (event: TreeEventInfo) => void;
}

/** The root of a `page` surface: the plugin's page beside its generated settings. */
export interface PageProps extends CommonProps {
  /** Its title. */
  title?: string;
  children?: unknown;
  onDismiss?: (event: TreeEventInfo) => void;
}

/** The intrinsic elements, by component name. */
export interface IntrinsicElements {
  text: TextProps;
  span: SpanProps;
  button: ButtonProps;
  input: InputProps;
  switch: SwitchProps;
  select: SelectProps;
  slider: SliderProps;
  'color-picker': ColorPickerProps;
  tabs: TabsProps;
  tab: TabProps;
  row: RowProps;
  column: ColumnProps;
  scroll: ScrollProps;
  separator: SeparatorProps;
  avatar: AvatarProps;
  icon: IconProps;
  image: ImageProps;
  badge: BadgeProps;
  field: FieldProps;
  table: TableProps;
  'string-list': StringListProps;
  popout: PopoutProps;
  modal: ModalProps;
  page: PageProps;
}
