// 連上 /ws 送 webviewReady 後 server 一口氣送來的開場訊息：順序與內容（素材記雜湊）。
import { handshake, openOffice } from '../lib/office.mjs';

export default {
  name: 'ws-initial-burst',
  description:
    '全新家目錄下，有權限的連線送 webviewReady 後收到的完整開場訊息（順序、內容；素材圖記雜湊），第二個分頁再連一次是否相同，唯讀連線收到的開場訊息',
  async run(ctx) {
    const dirs = ctx.home();
    const server = await ctx.start(dirs);

    const first = await openOffice({ server });
    const privilegedBurst = await handshake(first);

    const second = await openOffice({ server });
    const secondBurst = await handshake(second);

    const readOnly = await openOffice({ server, withToken: false });
    const readOnlyBurst = await handshake(readOnly, { privileged: false });

    for (const conn of [first, second, readOnly]) conn.close();
    return {
      privilegedBurst,
      secondTabBurstIdentical: JSON.stringify(secondBurst) === JSON.stringify(privilegedBurst),
      readOnlyBurst,
    };
  },
};
