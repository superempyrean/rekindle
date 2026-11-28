<!-- Generated from crates/plugin-api/components.toml by the plugin host's `components` test. Do not edit. -->

# Components

The components of `ui-tree`, version 1. Every component also takes `id`. On a `popout`, `modal` or `page` root it names the surface, and opening another root with the same `id` closes the first. On any node it is a handle for tests and for the `rekindle dev` preview.

`ui-tree.components` returns what the host draws. A variant it doesn't draw is drawn as the nearest one it does, such as an `icon` button as `ghost` and then `secondary`, else as the component's first variant.

On desktop, trees are drawn for roots of every kind.
On phones, trees are drawn for `popout`, `modal`, `picker-tab`, `page`, `settings-extra` and `settings-field` roots. A root of another kind is lowered to a list of rows, which is how the `rekindle dev` preview draws every root.

## `text`

A paragraph of text, from its `#text` and `span` children.

Variants: `body` (the default), `muted`, `heading`, `subheading`, `code`, `danger`.
Children: `#text` and `span`.

| Prop | Type | |
|---|---|---|
| `lines` | number | At most this many lines, then an ellipsis. |

Desktop: A `Div` in the client's token for the variant, such as `text-muted`.

Phones: The guest's `text`, in the styles of the client's row title, subtitle and header.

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

Phones: A `text` of its own in a `flow`, so a span with `press` takes the press.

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

Phones: A `view` in the client's row and brand fills around a `text`. `icon` copies the chat bar's button, and `pill` is rounded at its ends.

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

Phones: The guest's `input` kind: `changeText` is `input` and the return key `submit`. A `multiline` field grows to several lines, and its return key starts a new one.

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

Desktop: A box with the chosen option that shows the options under it when clicked, as `Div`s in the client's tokens. Drawing it as the client's own `SelectView`, an entity the client makes per select, isn't built yet.

Phones: A row of chips, as `tabs` draws them.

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

Desktop: A track filled up to the value with a thumb, in the client's tokens. A click on the track picks the step under it. Drawing it as the client's own slider, which keeps a `SliderState` entity, isn't built yet.

Phones: The guest's `slider`, in the brand colour, its label and value above it and its markers under it.

## `color-picker`

A colour swatch that opens a picker. `change` carries the colour.

Children: none.
Events: `change`. `change` carries color.

| Prop | Type | |
|---|---|---|
| `label` | text | A label beside it. |
| `value` | color | The colour. |

Desktop: A swatch, the colour's hex in the client's `TextInput`, and ten swatches to pick from.

Phones: Its colour beside the label, then swatches of the client's accents and greys to pick from.

## `tabs`

A row of `tab` children with one selected. `change` carries the `value` of the tab picked.

Variants: `underline` (the default), `pill`.
Children: any.
Events: `change`. `change` carries text.

| Prop | Type | |
|---|---|---|
| `value` | text | The `value` of the selected tab. |

Desktop: A row of tabs in the client's tokens, underlined or as pills.

Phones: A row that scrolls sideways: `underline` labels over a bar, the selected one's in the brand colour, and `pill` chips, the selected one filled.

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

Phones: A `view`, or a `flow` with `wrap`. `tile` and `card` take the client's row fill and card.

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

Phones: A `view`, or a `flow` with `wrap`. `tile` and `card` take the client's row fill and card.

## `scroll`

Scrolls its children when they are taller than `max-height`.

Children: any.

| Prop | Type | |
|---|---|---|
| `columns` | number | Lays the children out in this many columns. |
| `max-height` | number | In logical pixels. |

Desktop: A `Div` that scrolls past `max-height`, with its children in rows of `columns`.

Phones: A `scroll` no taller than `max-height`, its children in rows of `columns`.

## `separator`

A horizontal rule.

Children: none.

Desktop: The client's `Divider`.

Phones: The guest's divider row.

## `avatar`

A user's avatar, by the user's id.

Variants: `md` (the default), `sm`, `lg`.
Children: none.
Events: `press`.

| Prop | Type | |
|---|---|---|
| `user` | text | The user's id. |

Desktop: A circle in `background-brand` with the client's user icon. The client's `Avatar` takes its user models, which rekindle doesn't hold.

Phones: The image the guest shows for the user, round, else the CDN's default avatar for the id.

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

Desktop: The plugin's image as runs of one colour, sampled down to 64 cells a side.

Phones: An `image` with the plugin's bytes as a `data:` URI.

## `badge`

A small count or label, from its `#text` children.

Variants: `mention` (the default), `new`.
Children: `#text` only.

Desktop: A `Div` in the client's badge tokens.

Phones: A `view` in the client's danger fill (`mention`) or brand fill (`new`).

## `field`

A key/value row, such as ("Created", "3 years ago").

Children: none.

| Prop | Type | |
|---|---|---|
| `label` | text | The key. |
| `value` | text | The value. |

Desktop: The label in `text-muted` and the value, at either end of a row.

Phones: The label and the value in a row.

## `table`

An editable table. `change` carries the rows, row after row, `columns` cells each.

Children: none.
Events: `change`. `change` carries texts.

| Prop | Type | |
|---|---|---|
| `columns` | texts | The column headings. |
| `label` | text | A label above it. |
| `rows` | texts | The cells, row after row. |

Desktop: The column headings over a row of the client's `TextInput`s per row, each row with a button that takes it out, and a button that adds one.

Phones: A field for each cell, row by row, a button that removes a row and one that adds one.

## `string-list`

An editable list of strings. `change` carries the items.

Children: none.
Events: `change`. `change` carries texts.

| Prop | Type | |
|---|---|---|
| `items` | texts | The strings. |
| `label` | text | A label above it. |
| `placeholder` | text | Shown in the field that adds one. |

Desktop: Each string with a button that takes it out, over the client's `TextInput`, which adds one on Enter.

Phones: Each item with a button that removes it, then a field whose return key adds one.

## `popout`

The root of a `popout` surface, beside one of the plugin's slot items.

Children: any.
Events: `dismiss`.

| Prop | Type | |
|---|---|---|
| `title` | text | Its title. |

Desktop: A card beside the chat-bar button the user clicked, over a layer whose click dismisses it.

Phones: The guest's own `sheet`, which slides up from the bottom of the screen and above the keyboard, and drags down to dismiss.

## `modal`

The root of a `modal` surface. A plugin has one modal open at a time.

Children: any.
Events: `dismiss`.

| Prop | Type | |
|---|---|---|
| `title` | text | Its title. |

Desktop: The client's `Modal` over a scrim.

Phones: A card over a scrim on a layer over the navigator, centred above the keyboard.

## `page`

The root of a `page` surface: the plugin's page beside its generated settings.

Children: any.
Events: `dismiss`.

| Prop | Type | |
|---|---|---|
| `title` | text | Its title. |

Desktop: Under the plugin's settings on its page in rekindle's settings page, below the client's divider, with its title as the client's `Heading`.

Phones: On the plugin's page in rekindle's settings, after its generated settings and settings extras, under its title.

## Icons

`star`, `bookmark`, `note`, `palette`, `bolt`, `heart`, `bell`, `gear`, `link`, `search`, `sparkle`, `eye`, `eye-off`, `clock`, `pin`, `puzzle`, `translate`, `microphone`, `headphones`, `camera`, `shield`, `lock`, `user`, `users`, `chat`, `reply`, `copy`, `trash`, `edit`, `check`, `cross`, `info`, `warning`, `download`, `upload`, `globe`, `code`, `hash`, `at`, `smile`, `image`, `music`, `play`, `pause`, `screen`, `mobile`, `browser`, `controller`.
