// {{TITLE}}: "Copy Message ID" in the message menu.

import { definePlugin } from 'rekindle';
import { writeText } from 'rekindle/clipboard';
import * as slots from 'rekindle/slots';
import { toast } from 'rekindle/ui';

export default definePlugin({
  activate() {
    slots.messageMenu.add({
      id: 'copy-id',
      label: 'Copy Message ID',
      icon: 'copy',
      group: 'copy',
      onClick: (message) => {
        writeText(message.id.toString());
        toast('Copied the message ID');
      },
    });
  },
});
