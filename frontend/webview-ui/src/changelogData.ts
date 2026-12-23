interface ChangelogSection {
  title: string;
  items: string[];
}

interface ChangelogContributor {
  name: string;
  url: string;
  description: string;
}

interface ChangelogEntry {
  version: string;
  sections: ChangelogSection[];
  contributors: ChangelogContributor[];
}

/** Extract "major.minor" from a semver string (e.g. "1.1.1" → "1.1") */
export function toMajorMinor(version: string): string {
  const parts = version.split('.');
  return parts.length >= 2 ? `${parts[0]}.${parts[1]}` : version;
}

export const CHANGELOG_REPO_URL = 'https://github.com/pixel-agents-hq/pixel-agents';

export const DISCORD_INVITE_URL = 'https://discord.gg/Yk7jXebv9H';

export const changelogEntries: ChangelogEntry[] = [
  {
    version: '1.6',
    sections: [
      {
        title: '新功能',
        items: [
          '角色：用衣櫥、配色、像素編輯器和自訂物品打造你的角色陣容',
          '從角色名單選一個角色啟動，並替每個資料夾設定預設角色',
          '最近的對話：從側欄或手機選單繼續過去的 Claude Code 工作階段',
          'Claude Code 方案的用量條，以及每個 agent 的 context 健康條',
          '辦公室收音機：程序產生的 8-bit 音樂，有不同氣氛，還能分享歌曲代碼',
          '更生動的辦公室：角色會眨眼、坐在椅子上休息，還有新的載入畫面',
          '像素風圖示與數字，所有裝置共用同一個 agent 卡片順序',
        ],
      },
      {
        title: '修正',
        items: [
          '繼續、重新啟動、重新連線後，agent 和子 agent 都維持正確',
          '終端機裡跨行折斷的連結和路徑可以完整開啟與複製',
        ],
      },
    ],
    contributors: [
      {
        name: '@pablodelucca',
        url: 'https://github.com/pablodelucca',
        description: '角色、角色名單啟動、最近的對話、用量條、辦公室收音機，以及生命週期修正',
      },
      {
        name: '@florintimbuc',
        url: 'https://github.com/florintimbuc',
        description: '審查整個版本與審查後的修正',
      },
    ],
  },
  {
    version: '1.5',
    sections: [
      {
        title: '新功能',
        items: [
          '瀏覽器內嵌終端機：從 npx pixel-agents 啟動、觀看並操作 agent',
          '手機網頁版：在辦公室與終端機之間滑動切換、觸控輸入，鍵盤上方有按鍵列',
          'VS Code 和瀏覽器中的 agent 卡片，附大頭照與狀態',
          '資料夾：在工作區資料夾或自選資料夾啟動 agent，附路徑建議與區域',
          '格局編輯器：Alt＋拖曳複製、桌子連同上面的物品一起移動、逐筆復原、取色滴管',
        ],
      },
      {
        title: '變更',
        items: [
          '「略過權限確認」改成設定裡的開關，套用到每次啟動（預設關閉）',
          '工作區資料夾與獨立版的啟動目錄，要在設定開啟才會列在抽屜裡',
          '獨立版的存取 token 重新啟動後仍保留；用 --rotate-token 換新',
        ],
      },
    ],
    contributors: [
      {
        name: '@pablodelucca',
        url: 'https://github.com/pablodelucca',
        description: '內嵌終端機、手機網頁版、agent 卡片、資料夾，以及格局編輯器升級',
      },
    ],
  },
  {
    version: '1.4',
    sections: [
      {
        title: '新功能',
        items: [
          'Claude Code Agent Teams 視覺化：隊長徽章、角色標籤、協調的生命週期',
          '支援 Claude Code 2.1.220：具名產生的會成為有座位的隊友，未具名的維持被監看的子 agent',
          '每個 agent 都有 context 量表，依工作階段使用的模型決定上限',
          '會動的寵物：記住擺放位置、可以摸摸，也能載入外部寵物包',
          '自動拼接的地毯：可調顏色、有繪製工具、可復原、會保存',
          '工作區區域：把資料夾對應到辦公室區塊，引導 agent 入座',
          '可選設定：啟動時自動顯示面板並產生一個 agent',
        ],
      },
      {
        title: '獨立版與架構',
        items: [
          '用 npx pixel-agents 執行瀏覽器版辦公室',
          '分層架構：共用 runtime、provider 介面與傳輸轉接層',
          'hook 可分送給多個 server，VS Code 與獨立版能同時執行',
          '發佈 AsyncAPI WebSocket 規格，並產生 TypeScript 綁定',
        ],
      },
      {
        title: '修正',
        items: [
          '終端機移動時持續追蹤 agent，並統一隊友的生命週期行為',
          '遵守獨立版指定的 port，並恢復瀏覽器 mock 的熱重載',
          '改善自訂名稱資料夾的區域入座，並調整編輯器版面',
          '修正 Windows 上重複接管 agent，以及 /clear 後工作階段重新指派的競態',
          '在 VS Code 與獨立版重新連線時，穩定顯示還原的 agent',
          'hook 安裝失敗時明確顯示，不再誤記為成功',
          '修正 Windows 路徑含空白時的建置，並在使用 hooks 時保持 JSONL 偵測',
        ],
      },
      {
        title: '測試與發佈基礎設施',
        items: [
          'VS Code 與獨立版完整的旁白式 Playwright e2e 測試',
          '驗證過的 npm 打包，以及支援來源證明的發佈流程',
        ],
      },
    ],
    contributors: [
      {
        name: '@itsManeka',
        url: 'https://github.com/itsManeka',
        description: '寵物動畫系統、內建寵物圖與寵物互動',
      },
      {
        name: '@NNTin',
        url: 'https://github.com/NNTin',
        description: '地毯系統與 Playwright e2e 測試基礎',
      },
      {
        name: '@balgaly',
        url: 'https://github.com/balgaly',
        description: '自動顯示面板與 agent 啟動設定',
      },
      {
        name: '@elietwd',
        url: 'https://github.com/elietwd',
        description: '跨平台的 Windows 建置腳本與 server 測試隔離',
      },
      {
        name: '@snvtac',
        url: 'https://github.com/snvtac',
        description: '啟用 hooks 時的工作區 JSONL 偵測',
      },
      {
        name: '@bezzborodth-tech',
        url: 'https://github.com/bezzborodth-tech',
        description: '修正獨立版連線時已存在 agent 的顯示',
      },
      {
        name: '@Ralphive',
        url: 'https://github.com/Ralphive',
        description: '修正還原 agent 的顯示',
      },
      {
        name: '@srasantos',
        url: 'https://github.com/srasantos',
        description: '回報 hook 安裝與還原 agent 顯示的問題',
      },
      {
        name: '@ErickGross-19',
        url: 'https://github.com/ErickGross-19',
        description: '早期的 Agent Teams 實作，奠定正式版的設計',
      },
      {
        name: '@ZenidX',
        url: 'https://github.com/ZenidX',
        description: '早期的 Agent Teams 實作，奠定正式版的設計',
      },
      {
        name: '@pablodelucca',
        url: 'https://github.com/pablodelucca',
        description:
          'Claude 2.1.220 子 agent 與隊友、context 量表、工作區區域、格局編輯器調整、旁白式 e2e 審查',
      },
      {
        name: '@florintimbuc',
        url: 'https://github.com/florintimbuc',
        description: '架構、Agent Teams、獨立版、多 server、檔案監看與 CI 強化、e2e 與發佈工作',
      },
    ],
  },
  {
    version: '1.3',
    sections: [
      {
        title: '新功能',
        items: [
          '以 hooks 優先的工作階段管理，雙模式架構（hooks＋推測備援）',
          '用 Claude Code hooks 即時偵測 agent 狀態',
          '支援外部工作階段，並辨識 Agent 工具',
          '多根工作區：偵測所有工作區資料夾的 agent',
          '從外部素材資料夾載入自訂角色',
          'webview 介面遷移到 Tailwind CSS v4',
        ],
      },
      {
        title: '修正',
        items: ['防止重複還原、修正重新連線後的工具狀態、改善 agent 工具偵測'],
      },
      {
        title: '維護',
        items: ['把 shared/ 納入 lint、format 與 lint-staged', 'Dependabot 開發相依套件群組升級'],
      },
    ],
    contributors: [
      {
        name: '@drewf',
        url: 'https://github.com/drewf',
        description: '支援外部工作階段，並辨識 Agent 工具',
      },
      {
        name: '@Commandershadow9',
        url: 'https://github.com/Commandershadow9',
        description: '多根工作區 agent 偵測',
      },
      {
        name: '@mitre88',
        url: 'https://github.com/mitre88',
        description: '修正重複還原、工具狀態重新連線、工具偵測',
      },
      {
        name: '@noam971',
        url: 'https://github.com/noam971',
        description: '修正重複還原、工具狀態重新連線、工具偵測',
      },
      {
        name: '@itsManeka',
        url: 'https://github.com/itsManeka',
        description: '從外部素材資料夾載入自訂角色',
      },
      {
        name: '@pablodelucca',
        url: 'https://github.com/pablodelucca',
        description: 'Claude Code hooks 整合、遷移到 Tailwind v4',
      },
      {
        name: '@NNTin',
        url: 'https://github.com/NNTin',
        description: 'Claude Code hooks 整合、遷移到 Tailwind v4',
      },
      {
        name: '@florintimbuc',
        url: 'https://github.com/florintimbuc',
        description: 'hooks 優先的雙模式架構、審查協調',
      },
    ],
  },
  {
    version: '1.2',
    sections: [
      {
        title: '新功能',
        items: [
          '略過權限模式：在「+ Agent」按右鍵即可略過工具核准',
          '外部素材包：從自訂資料夾載入家具',
          '改善入座、子 agent 產生，並支援背景 agent',
          'agent 名稱「一律顯示」設定',
          'agent 連線診斷，並強化 JSONL 解析',
          '供開發與審查用的瀏覽器預覽模式',
        ],
      },
      {
        title: '修正',
        items: ['修正 Linux Mint／macOS 未開資料夾時 agent 不出現'],
      },
      {
        title: '測試',
        items: ['使用模擬 Claude CLI 的 Playwright e2e 測試'],
      },
      {
        title: '維護',
        items: ['升級 Vite 8.0、ESLint 10 與多個相依套件', '改善 Dependabot 的 CI 與徽章更新'],
      },
    ],
    contributors: [
      {
        name: '@marctebo',
        url: 'https://github.com/marctebo',
        description: '支援外部素材包',
      },
      {
        name: '@dankadr',
        url: 'https://github.com/dankadr',
        description: '略過權限模式',
      },
      {
        name: '@d4rkd0s',
        url: 'https://github.com/d4rkd0s',
        description: '修正 Linux／macOS 未開資料夾的工作區',
      },
      {
        name: '@daniel-dallimore',
        url: 'https://github.com/daniel-dallimore',
        description: '「一律顯示名稱」設定',
      },
      {
        name: '@NNTin',
        url: 'https://github.com/NNTin',
        description: 'Playwright e2e 測試、瀏覽器預覽模式',
      },
      {
        name: '@florintimbuc',
        url: 'https://github.com/florintimbuc',
        description: 'agent 診斷、JSONL 強化、CI 改善',
      },
    ],
  },
];
