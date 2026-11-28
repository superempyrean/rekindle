<!-- Generated from crates/plugin-api/components.toml by the plugin host's `components` test. Do not edit. -->

# Components

The components of `ui-tree`, version 1. Every component also takes `id`, a handle for tests and for hosts that draw the tree as a panel. A variant a platform doesn't draw yet is drawn as the component's first variant, and `ui-tree.components` lists what the host draws.

## `text`

A paragraph of text, from its `#text` and `span` children.

Variants: `body` (the default), `muted`, `heading`, `subheading`, `code`, `danger`.
Children: `#text` and `span`.

| Prop | Type | |
|---|---|---|
| `lines` | number | At most this many lines, then an ellipsis. |

Desktop: A `Div` in the client's token for the variant, such as `text-muted`.

Phones: The guest's text cell.

## `span`

A run of styled text inside `text`, from its `#text` children.

Children: `#text` only.
Events: `press`.

| Prop | Type | |
|---|---|---|
| `bold` | flag | Bold. |
| `code` | flag | In the code font. |
| `color` | color | A plugin colour. |
| `italic` | flag | Italic. |
| `token` | text | A theme token for the colour, such as `text-muted`. It wins over `color`. |

Desktop: A span of the text's rich text.

Phones: A span of the guest's text cell.

## `button`

A button. Its label is `label`, or its `#text` children.

Variants: `secondary` (the default), `primary`, `danger`, `ghost`, `pill`, `icon`.
Children: `#text` only.
Events: `press`.

| Prop | Type | |
|---|---|---|
| `active` | flag | Highlighted, as a toggle that is on. |
| `disabled` | flag | Drawn dimmed. Presses don't arrive. |
| `icon` | icon | One of `icons()`. |
| `label` | text | The text, and the tooltip of an `icon` button. |
| `tooltip` | text | Shown on hover. |

Desktop: The client's `Button` for `primary`, `secondary` and `danger`. `ghost`, `pill` and `icon` are `Div`s in the client's tokens.

Phones: The guest's button and chevron rows. `icon` copies the chat bar's button.

## `input`

A text field. `input` fires per keystroke, coalesced to the latest value per host tick, and `submit` on Enter.

Variants: `default` (the default), `search`, `multiline`.
Children: none.
Events: `input`, `submit`.

| Prop | Type | |
|---|---|---|
| `autofocus` | flag | Takes the keyboard focus when its root opens. |
| `label` | text | A label above the field. |
| `max-length` | number | At most this many characters. |
| `placeholder` | text | Shown while it is empty. |
| `value` | text | The text. A value equal to the last one the host reported is ignored, so a controlled field never fights the user's typing. |

Desktop: The client's `TextInput` and `FieldState`.

Phones: The guest's `input` kind (`changeText`, `submit`).

## `switch`

An on/off switch with a label.

Children: none.
Events: `change`. `change` carries flag.

| Prop | Type | |
|---|---|---|
| `description` | text | A second line under the label. |
| `label` | text | What it turns on. |
| `on` | flag | Its state. |

Desktop: The client's `Switch`.

Phones: The guest's switch row.

## `select`

A drop-down. `change` carries the index picked.

Children: none.
Events: `change`. `change` carries index.

| Prop | Type | |
|---|---|---|
| `label` | text | A label beside it. |
| `options` | texts | The choices. |
| `selected` | number | The index of the chosen one. |

Desktop: A row of pills, the selected one filled.

Phones: A value row and a sheet.

## `slider`

A slider. `change` carries the value.

Children: none.
Events: `change`. `change` carries number.

| Prop | Type | |
|---|---|---|
| `label` | text | A label above it. |
| `markers` | texts | Labels spread evenly under it. |
| `max` | number | The highest value. |
| `min` | number | The lowest value. |
| `step` | number | The step between values. |
| `value` | number | The value. |

Desktop: Its value with a step down and a step up.

Phones: To find. Drawn as a panel's slider for now.

## `color-picker`

A colour swatch that opens a picker. `change` carries the colour.

Children: none.
Events: `change`. `change` carries color.

| Prop | Type | |
|---|---|---|
| `label` | text | A label beside it. |
| `value` | color | The colour. |

Desktop: A panel's colour picker.

Phones: Read-only on Android for now.

## `tabs`

A row of `tab` children with one selected. `change` carries the `value` of the tab picked.

Variants: `underline` (the default), `pill`.
Children: any.
Events: `change`. `change` carries text.

| Prop | Type | |
|---|---|---|
| `value` | text | The `value` of the selected tab. |

Desktop: A row of tabs in the client's tokens, underlined or as pills.

Phones: Chips, as the iOS picker tab draws them.

## `tab`

One tab of `tabs`. Its label is its `#text` children.

Children: `#text` only.

| Prop | Type | |
|---|---|---|
| `value` | text | What `change` reports when this tab is picked. |

Desktop: Part of `tabs`.

Phones: Part of `tabs`.

## `row`

Lays its children out left to right.

Variants: `plain` (the default), `tile`, `card`.
Children: any.
Events: `press`.

| Prop | Type | |
|---|---|---|
| `align` | `start`, `center`, `end`, `stretch` | Across the row. |
| `gap` | `xs`, `sm`, `md`, `lg`, `xl` | Space between the children. |
| `justify` | `start`, `center`, `end`, `between` | Along the row. |
| `wrap` | flag | Wraps onto more lines. |

Desktop: A flex `Div`.

Phones: A `view`.

## `column`

Lays its children out top to bottom.

Variants: `plain` (the default), `tile`, `card`.
Children: any.
Events: `press`.

| Prop | Type | |
|---|---|---|
| `align` | `start`, `center`, `end`, `stretch` | Across the column. |
| `gap` | `xs`, `sm`, `md`, `lg`, `xl` | Space between the children. |
| `justify` | `start`, `center`, `end`, `between` | Along the column. |
| `wrap` | flag | Wraps into more columns. |

Desktop: A flex `Div`.

Phones: A `view`.

## `scroll`

Scrolls its children when they are taller than `max-height`.

Children: any.

| Prop | Type | |
|---|---|---|
| `columns` | number | Lays the children out in this many columns. |
| `max-height` | number | In logical pixels. |

Desktop: A `Div` that scrolls past `max-height`, with its children in rows of `columns`.

Phones: A scroll view. `columns` lets the host virtualize.

## `separator`

A horizontal rule.

Children: none.

Desktop: The client's `Divider`.

Phones: The guest's divider row.

## `avatar`

A user's avatar, drawn the client's way.

Variants: `md` (the default), `sm`, `lg`.
Children: none.
Events: `press`.

| Prop | Type | |
|---|---|---|
| `user` | text | The user's id. |

Desktop: Not drawn yet. The client's `Avatar` is seen in its element tree.

Phones: The guest's avatar.

## `icon`

One of the client's icons.

Children: none.

| Prop | Type | |
|---|---|---|
| `color` | color | Its colour. |
| `name` | icon | One of `icons()`. |
| `size` | number | In logical pixels. |

Desktop: The client's svg by asset path.

Phones: `res://ic_mana_*`.

## `image`

One of the plugin's images, registered with `ui.register-image`.

Children: none.

| Prop | Type | |
|---|---|---|
| `asset` | text | The image's id. |
| `height` | number | In logical pixels. |
| `width` | number | In logical pixels. |

Desktop: The plugin's image.

Phones: The plugin's image.

## `badge`

A small count or label, from its `#text` children.

Variants: `mention` (the default), `new`.
Children: `#text` only.

Desktop: A `Div` in the client's badge tokens.

Phones: To find.

## `field`

A key/value row, such as ("Created", "3 years ago").

Children: none.

| Prop | Type | |
|---|---|---|
| `label` | text | The key. |
| `value` | text | The value. |

Desktop: A panel's field row.

Phones: A value row.

## `table`

An editable table. `change` carries the rows, row after row, `columns` cells each.

Children: none.
Events: `change`. `change` carries texts.

| Prop | Type | |
|---|---|---|
| `columns` | texts | The column headings. |
| `label` | text | A label above it. |
| `rows` | texts | The cells, row after row. |

Desktop: A panel's table.

Phones: A panel's table.

## `string-list`

An editable list of strings. `change` carries the items.

Children: none.
Events: `change`. `change` carries texts.

| Prop | Type | |
|---|---|---|
| `items` | texts | The strings. |
| `label` | text | A label above it. |
| `placeholder` | text | Shown in the field that adds one. |

Desktop: A panel's string list.

Phones: A panel's string list.

## `popout`

The root of a `popout` surface, beside one of the plugin's slot items.

Children: any.
Events: `dismiss`.

| Prop | Type | |
|---|---|---|
| `title` | text | Its title. |

Desktop: A card beside the chat-bar button the user clicked, over a layer whose click dismisses it.

Phones: A bottom sheet; drawn as a modal for now.

## `modal`

The root of a `modal` surface. A plugin has one modal open at a time.

Children: any.
Events: `dismiss`.

| Prop | Type | |
|---|---|---|
| `title` | text | Its title. |

Desktop: The client's `Modal` over a scrim.

Phones: A layer over the navigator.

## `page`

The root of a `page` surface: the plugin's page beside its generated settings.

Children: any.
Events: `dismiss`.

| Prop | Type | |
|---|---|---|
| `title` | text | Its title. |

Desktop: A plugin panel in rekindle's page.

Phones: A plugin panel in rekindle's page.

## Icons

`star`, `bookmark`, `note`, `palette`, `bolt`, `heart`, `bell`, `gear`, `link`, `search`, `sparkle`, `eye`, `eye-off`, `clock`, `pin`, `puzzle`, `translate`, `microphone`, `headphones`, `camera`, `shield`, `lock`, `user`, `users`, `chat`, `reply`, `copy`, `trash`, `edit`, `check`, `cross`, `info`, `warning`, `download`, `upload`, `globe`, `code`, `hash`, `at`, `smile`, `image`, `music`, `play`, `pause`.
