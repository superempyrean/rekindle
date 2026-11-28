// {{TITLE}}: a page driving the theme, saved in storage.
//
// The page is JSX. Storage reads inside it re-run when the value changes, so
// the client always shows the current values. Read storage in `activate`
// or in the page, not at the top level (which runs at build time).

import { definePlugin, hex, toHex, type Color } from 'rekindle';
import * as storage from 'rekindle/storage';
import * as theme from 'rekindle/theme';
import { page } from 'rekindle/ui';

const accent = (): Color => hex(storage.get('accent') ?? '#eb459e');
const enabled = (): boolean => storage.getOr('enabled', true);

function apply(): void {
  if (enabled()) theme.set('background-brand', accent());
  else theme.reset('background-brand');
}

function Settings() {
  return (
    <page title="{{TITLE}}">
      <text>Pick an accent color for the client.</text>
      <switch id="enabled" label="Enabled" on={enabled()} onChange={(on: boolean) => {
        storage.set('enabled', on);
        apply();
      }} />
      <color-picker id="accent" label="Accent" value={accent()} onChange={(c: Color) => {
        storage.set('accent', toHex(c));
        apply();
      }} />
    </page>
  );
}

export default definePlugin({
  activate() {
    apply();
    page('settings', Settings);
  },
});
