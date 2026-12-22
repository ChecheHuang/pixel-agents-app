// pixel-agents 介面繁中化：官方（1.6）沒有語系機制，這裡在 WebView 載入時注入，
// 用對照表把畫面上的英文換成中文。官方改字時只會變回英文，不會壞；補進 EXACT 就好。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const EXACT = {
    // 主畫面
    Layout: '格局',
    Settings: '設定',
    'Edit office layout': '編輯辦公室格局',
    'Zoom in (Ctrl+Scroll)': '放大（Ctrl+滾輪）',
    'Zoom out (Ctrl+Scroll)': '縮小（Ctrl+滾輪）',
    'Launch agent': '啟動 agent',
    'Launch an agent as one of your characters, or edit them': '選一個角色啟動 agent，或編輯角色',
    'Hide roster': '收起角色名單',
    'Close agent': '關閉 agent',
    'Instant Detection Active': '即時偵測已啟用',
    'Your agents now respond in real-time.': '你的 agent 現在會即時反應。',
    'View more': '查看更多',
    'Terminal disabled with --no-terminal.': '已用 --no-terminal 停用終端機。',
    'Connecting...': '連線中…',
    'Reconnecting…': '重新連線中…',
    'Loading the office': '辦公室載入中',
    'Powered by Claude Code': '由 Claude Code 驅動',
    working: '工作中',
    attention: '需要處理',
    Idle: '閒置',
    'Needs approval': '等待核准',
    'Waiting for input': '等待輸入',
    'Subtask:': '子任務：',

    // 設定
    'Watch All Sessions': '監看所有工作階段',
    'Instant Detection (Hooks)': '即時偵測 agent 狀態',
    'Always Show Labels': '一律顯示名稱',
    'Show Areas': '顯示區域',
    'Show Start Directory': '顯示啟動目錄',
    'Show Workspace Folders': '顯示工作區資料夾',
    'Skip Permissions': '略過權限確認',
    'Sound Notifications': '音效通知',
    'Usage Bars': '用量條',
    'Debug View': '除錯檢視',
    'Export Layout': '匯出格局',
    'Import Layout': '匯入格局',
    'Absolute asset directory path': '素材資料夾的絕對路徑',
    Add: '新增',
    Close: '關閉',
    Copy: '複製',

    // 啟動 agent／資料夾／對話
    '+ Directory': '+ 資料夾',
    'Add Directory': '新增資料夾',
    'Add folder…': '新增資料夾…',
    'Map a folder…': '對應資料夾…',
    'No Directories yet.': '還沒有資料夾。',
    'By Directory': '依資料夾',
    Recent: '最近',
    'Recent conversations': '最近的對話',
    'Search conversations': '搜尋對話',
    'Search every Directory': '搜尋所有資料夾',
    'No conversations yet.': '還沒有對話。',
    'Hide conversations': '隱藏對話',
    'Show conversations': '顯示對話',
    'See all': '查看全部',
    'New agent': '新 agent',
    'Recent working directories': '最近的工作目錄',
    'Project name': '專案名稱',
    Roster: '角色名單',
    New: '新增',
    'Add a new character': '新增角色',
    'Edit character': '編輯角色',

    // 格局編輯
    Floor: '地板',
    Walls: '牆壁',
    Furniture: '家具',
    Pets: '寵物',
    Erase: '清除',
    Areas: '區域',
    'Paint floor tiles': '鋪地板',
    'Paint walls (click to toggle)': '畫牆壁（點擊切換）',
    'Paint carpets': '鋪地毯',
    'Place furniture': '擺放家具',
    'Place pets': '擺放寵物',
    'Erase tiles to void': '把地磚清成空白',
    'Save layout': '儲存格局',
    'Reset to last saved layout': '還原到上次儲存的格局',
    'Reset to default': '恢復預設',
    'Undo (Ctrl+Z)': '復原（Ctrl+Z）',
    'Redo (Ctrl+Y)': '重做（Ctrl+Y）',
    'Rotate (R)': '旋轉（R）',
    'No unsaved changes': '沒有未儲存的變更',
    'Replace the current layout? Unsaved edits will be lost.': '要取代目前的格局嗎？未儲存的編輯會遺失。',
    "Define folder-bound areas — agents spawn in their folder's area":
      '定義對應資料夾的區域：agent 會出現在所屬資料夾的區域',
    'Adjust floor color': '調整地板顏色',
    'Adjust wall color': '調整牆壁顏色',
    'Adjust color for new furniture': '調整新家具的顏色',
    'Adjust carpet main + accent colors': '調整地毯主色與輔色',
    'Copy furniture type from placed item': '從已擺放的家具複製種類',
    'Copy floor pattern + color from existing tile': '從現有地磚複製花樣與顏色',
    'Copy carpet variant + colors from existing tile (P)': '從現有地毯複製款式與顏色（P）',
    'Copy color from another item — click one in the office': '從其他物件複製顏色：在辦公室點一個',
    'Drag to resize': '拖曳調整大小',
    'Failed to read or parse layout file.': '讀取或解析格局檔失敗。',
    'Invalid layout file.': '格局檔格式錯誤。',
    'Reset?': '要重設嗎？',
    'Click again to confirm': '再按一次確認',
    'Click again to delete it everywhere': '再按一次就全部刪除',

    // 音樂
    'Music Player': '音樂播放器',
    'Music settings': '音樂設定',
    'Mood and song code': '氣氛與歌曲代碼',
    Mood: '氣氛',
    'Song code': '歌曲代碼',
    'Song code to play': '要播放的歌曲代碼',
    'Paste a song code': '貼上歌曲代碼',
    Play: '播放',
    'Play music': '播放音樂',
    'Pause music': '暫停音樂',
    'Next tune': '下一首',
    Mute: '靜音',
    'Mute music': '音樂靜音',
    'Unmute music': '取消靜音',
    'Hide player': '隱藏播放器',
    Auto: '自動',
    Dawn: '清晨',
    Night: '夜晚',
    Rain: '雨天',
    Town: '城鎮',
    Orbit: '軌道',
    Arcade: '街機',
    Route: '旅途',
    "The office radio's player, bottom of the office": '辦公室收音機的播放器，在辦公室下方',
    'Bring it back from Settings.': '可以從設定再叫出來。',

    // 用量
    "Your Claude Code plan's weekly and 5-hour usage, top-left": '左上角顯示 Claude Code 方案的每週與 5 小時用量',
    'Show Usage': '顯示用量',
    'Show usage bars?': '要顯示用量條嗎？',
    // 用量條、hooks 的同意說明（server 送來，前端依空行拆成段落）
    'To show your remaining weekly and 5-hour usage in the top-left corner, Pixel Agents wraps your status line in ~/.claude/settings.json. It keeps working and looks the same (with no status line, Claude Code hides some footer hints). A one-time backup is saved as settings.json.pixel-agents.backup.':
      '為了在左上角顯示每週與 5 小時的剩餘用量，Pixel Agents 會在 ~/.claude/settings.json 把你的狀態列包一層。狀態列照常運作、外觀不變（沒有狀態列時，Claude Code 會隱藏部分底部提示）。會先備份一次，存成 settings.json.pixel-agents.backup。',
    "Only your usage percentages and reset times, and each session's context percentage, are sent, to the Pixel Agents server on this machine.":
      '只會傳送你的用量百分比、重置時間，以及每個工作階段的 context 百分比，而且只傳給這台電腦上的 Pixel Agents server。',
    'You can turn this off at any time from Settings → Usage Bars.': '隨時可以在「設定 → 用量條」關閉。',
    'Claude Code will send those events - including tool names and tool inputs - to a Pixel Agents server on this machine. Everything stays local - the server listens only on 127.0.0.1 - unless you explicitly start it with --host to expose it on your network.':
      'Claude Code 會把這些事件（包含工具名稱與工具輸入）傳給這台電腦上的 Pixel Agents server。資料都留在本機：server 只監聽 127.0.0.1，除非你特地用 --host 啟動、開放到網路上。',
    'You can remove the hooks at any time from Settings → Instant Detection (Hooks).': '隨時可以在「設定 → 即時偵測 agent 狀態」移除這些 hooks。',
    'For more info, visit': '詳細資訊請見',
    'Track your usage': '追蹤你的用量',

    // 首次使用／hooks
    'Welcome to Pixel Agents!': '歡迎使用 Pixel Agents！',
    'One more thing: hooks!': '還有一件事：hooks！',
    'Install Hooks': '安裝 Hooks',
    'Installing...': '安裝中…',
    'Not Now': '稍後再說',
    "You're all set!": '都設定好了！',
    "Hooks couldn't be installed": 'Hooks 安裝失敗',
    'Instant Detection is ON': '即時偵測已開啟',

    // 終端機
    'Show terminal': '顯示終端機',
    'Show office': '顯示辦公室',
    'Terminal unavailable': '終端機無法使用',
    'Terminal input': '終端機輸入',
    'Copy as text': '複製為文字',
    'More actions': '更多動作',
    'Close menu': '關閉選單',
    'Close characters': '關閉角色編輯',
    'Tap again': '再點一次',

    // 角色編輯
    'Save your changes to the roster (⌘S)': '把變更存進角色名單（⌘S）',
    'Custom colour': '自訂顏色',
    'Clear piece': '清除這個部件',
    'Clear frame': '清除影格',
    'Clear this frame': '清除這個影格',
    'Click a frame to edit it': '點一個影格來編輯',
    'Animated preview': '動畫預覽',
    'Fade other pieces': '淡化其他部件',
    'Show this piece in front': '把這個部件放到最前面',
    'The roster holds at most 500 characters.': '角色名單最多 500 個角色。',
    'The wardrobe holds at most 200 items of your own.': '衣櫥最多放 200 件自訂物品。',

    // 全螢幕切換排版（layout.js 強制使用的手機版介面）
    'No agent terminals yet': '還沒有 agent 終端機',
    'Tap + in the bar below to launch one': '按下方的「+」啟動一個',
    'Swipe up for music': '往上滑開啟音樂',
    Menu: '選單',
    'Open menu': '開啟選單',

    // agent 狀態
    running: '執行中',
    'Hide terminal': '隱藏終端機',
    'Searching…': '搜尋中…',
    'Searching files': '搜尋檔案',
    'Searching code': '搜尋程式碼',
    'Searching the web': '搜尋網路',
    'Searching web': '搜尋網路',
    'Fetching web content': '讀取網頁',
    Planning: '規劃中',
    'Waiting for your answer': '等你回答',
    'Editing notebook': '編輯 notebook',
    Subtask: '子任務',
    Task: '任務',
    Tool: '工具',
    Main: '主要',
    Closed: '已關閉',
    'JSONL connected': 'JSONL 已連線',
    'JSONL not found': '找不到 JSONL',
    'Lines: ': '行數：',
    'Last data: ': '最後資料：',
    'Terminal unavailable on this server.': '這個 server 無法使用終端機。',

    // 通用按鈕
    Back: '返回',
    Cancel: '取消',
    Continue: '繼續',
    Connect: '連線',
    Copied: '已複製',
    Delete: '刪除',
    Discard: '捨棄',
    Done: '完成',
    Duplicate: '複製一份',
    'Got it': '知道了',
    'Keep editing': '繼續編輯',
    More: '更多',
    Name: '名稱',
    No: '否',
    None: '無',
    Preview: '預覽',
    Redo: '重做',
    Remove: '移除',
    Reset: '重設',
    Restore: '還原',
    Save: '儲存',
    Skip: '略過',
    Undo: '復原',
    Yes: '是',
    'Show all': '顯示全部',
    'Show 5 more': '再顯示 5 筆',
    'Loading more…': '載入更多中…',
    'Tap to confirm': '點一下確認',
    "Don't Ask Again": '不要再問',
    'Unsaved changes': '有未儲存的變更',
    'View only': '僅檢視',

    // 設定
    'Open Sessions Folder': '開啟工作階段資料夾',
    'Add Asset Directory': '新增素材資料夾',
    'Display Headless as Ghosts': '把無終端機的 agent 顯示成幽靈',
    'Show music player': '顯示音樂播放器',
    'Music volume': '音樂音量',
    'Bypass permissions mode': '略過權限模式',
    'Permission prompts appear instantly': '權限確認即時出現',
    'Turn completions detected the moment they happen': '回合結束時立刻偵測到',
    'Sound notifications play immediately': '音效通知立即播放',
    'Your Pixel Agents office now reacts in real-time:': '你的 Pixel Agents 辦公室現在會即時反應：',
    'Your usage now shows in the top-left corner.': '用量現在顯示在左上角。',

    // 啟動 agent／資料夾／對話
    Conversations: '對話',
    'No conversations': '沒有對話',
    'No folders mapped': '還沒有對應的資料夾',
    'Edit Directory': '編輯資料夾',
    'Edit directory': '編輯資料夾',
    'Unmap folder': '取消對應資料夾',
    Characters: '角色',
    'Loading characters…': '角色載入中…',
    '+ New character': '+ 新增角色',
    'Add a default character': '新增預設角色',
    Priority: '依優先順序',
    Random: '隨機',

    // 格局編輯：區域
    'Add Area': '新增區域',
    'Add a new Area': '新增一個區域',
    'Area name…': '區域名稱…',
    'Area color': '區域顏色',
    'Remove area': '移除區域',
    'No areas yet — add one above': '還沒有區域，從上方新增一個',
    "Paint areas on the map, then assign workspace folders. Agents will sit in their folder's area.":
      '在地圖上畫出區域，再指定工作區資料夾。agent 會坐在所屬資料夾的區域。',

    // 格局編輯：家具分類與物品
    Storage: '收納',
    'Undo (⌘Z)': '復原（⌘Z）',
    'Redo (⇧⌘Z)': '重做（⇧⌘Z）',
    'Arrow keys': '方向鍵',
    Lab: '實驗室',
    History: '歷史',
    Maintenance: '維護',
    'Heart bubble: shown when a pet is petted (11x13)': '愛心泡泡：摸寵物時出現（11x13）',
    "Permission bubble: white square with '...' in amber, and a tail pointer (11x13)":
      '權限泡泡：白色方塊內有琥珀色「...」，附尾巴指標（11x13）',
    'Waiting bubble: white square with green checkmark, and a tail pointer (11x13)':
      '等待泡泡：白色方塊內有綠色勾勾，附尾巴指標（11x13）',
    Desks: '桌子',
    Chairs: '椅子',
    Tech: '電子設備',
    Decor: '裝飾',
    Wall: '牆面',
    Misc: '雜項',
    Carpet: '地毯',
    Color: '顏色',
    Item: '物品',
    'Item name': '物品名稱',
    'New item name': '新物品名稱',
    'Save as new item': '另存成新物品',
    Bin: '垃圾桶',
    Bookshelf: '書架',
    'Double Bookshelf': '雙層書架',
    Cactus: '仙人掌',
    Clock: '時鐘',
    Coffee: '咖啡機',
    'Coffee Table': '茶几',
    'Cushioned Bench': '軟墊長椅',
    'Cushioned Chair': '軟墊椅',
    Desk: '書桌',
    'Hanging Plant': '吊掛盆栽',
    'Large Painting': '大幅畫作',
    'Large Plant': '大型盆栽',
    PC: '電腦',
    Plant: '盆栽',
    Pot: '花盆',
    'Small Painting': '小幅畫作',
    'Small Table': '小桌子',
    Sofa: '沙發',
    Table: '桌子',
    Whiteboard: '白板',
    'Wooden Bench': '木長椅',
    'Wooden Chair': '木椅',

    // 角色編輯
    Wardrobe: '衣櫥',
    'Character actions': '角色動作',
    'Edit this character\'s sheet frame by frame': '逐格編輯這個角色的精靈圖',
    'Click a frame to edit it pixel by pixel': '點一個影格逐像素編輯',
    'Tap a frame to edit it pixel by pixel': '點一個影格逐像素編輯',
    'Frame being edited': '正在編輯的影格',
    'Piece to edit': '要編輯的部件',
    'Back to the sheet': '回到精靈圖',
    'Sprite sheet that will be exported. Click a frame to edit it.': '會匯出的精靈圖。點一個影格來編輯。',
    'Edits apply to this character only and to this one frame. Walking, typing and reading frames are separate, and the left-facing frames reuse the right-facing ones mirrored.':
      '編輯只套用到這個角色的這一格。走路、打字、閱讀的影格各自獨立，朝左的影格是朝右的鏡像。',
    'New random': '隨機產生',
    Randomize: '隨機',
    'Re-roll the character you are editing': '重新隨機產生正在編輯的角色',
    'Add a new character with random clothes, hair and colours': '新增一個隨機服裝、髮型和顏色的角色',
    'Add characters from saved .json config files': '從存好的 .json 設定檔加入角色',
    'Load config': '載入設定',
    'Save config': '儲存設定',
    "Save this character's settings (parts, colours, pixel edits) as a .json file you can load back later":
      '把這個角色的設定（部件、顏色、像素編輯）存成 .json，之後可以再載入',
    'Save roster .zip': '儲存角色名單 .zip',
    "Save every character's sheet and config in one .zip": '把每個角色的精靈圖和設定存成一個 .zip',
    'Save the character you are editing as a single sprite sheet': '把正在編輯的角色存成一張精靈圖',
    'Export PNG': '匯出 PNG',
    'Import PNG': '匯入 PNG',
    'Save PNG': '儲存 PNG',
    "Your changes to the characters aren't saved. Save them before closing?": '角色的變更還沒儲存，要先儲存再關閉嗎？',
    Animation: '動畫',
    Facing: '朝向',
    Pencil: '鉛筆',
    Eraser: '橡皮擦',
    'Pick colour': '取色',
    Accent: '輔色',
    Brightness: '亮度',
    Saturation: '飽和度',
    Hue: '色相',
    Contrast: '對比',
    Colorize: '上色',
    'Toggle colorize mode': '切換上色模式',
    'Colorize sets an absolute hue and saturation instead of shifting the original colours':
      '上色會直接指定色相和飽和度，而不是在原本的顏色上偏移',
    Colour: '顏色',
    'Colour on': '顏色套用於',
    'As drawn': '原圖顏色',
    "This piece’s colours": '這個部件的顏色',
    'These are the piece’s own colours. Everything you paint follows the piece’s colour sliders, so recolouring later still works.':
      '這些是部件本身的顏色。你畫的內容都會跟著部件的顏色滑桿變化，之後改色仍然有效。',
    "That pixel isn’t part of this piece. Pick one of its own pixels.": '那個像素不屬於這個部件，請選它自己的像素。',
    'Clear all edits to this piece': '清除這個部件的所有編輯',
    // 部件
    Body: '身體',
    Skin: '膚色',
    Hair: '頭髮',
    Eyes: '眼睛',
    Iris: '虹膜',
    Lashes: '睫毛',
    Beard: '鬍子',
    Outfit: '服裝',
    Top: '上衣',
    Pants: '褲子',
    Shoes: '鞋子',
    Hat: '帽子',
    Glasses: '眼鏡',
    Accessories: '配件',
    Underwear: '內衣',
    'Underwear colour': '內衣顏色',
    'Under top': '內搭上衣',
    'Under bottom': '內搭下身',
    Jacket: '外套',
    Tie: '領帶',
    Lanyard: '識別證掛繩',
    Necklace: '項鍊',
    Earrings: '耳環',
    Wristband: '護腕',
    Wrist: '手腕',
    Shape: '形狀',
    Style: '樣式',
    Plain: '素面',
    Stern: '嚴肅',
    Lidded: '半閉',
    'Brows drawn low over the eyes': '眉毛壓低在眼睛上方',
    'Heavy lids half over the eyes': '厚眼皮半蓋住眼睛',
    'Eyes shut, a lid line in the lashes colour': '閉眼，用睫毛顏色畫一條眼線',
    'Eyes without the lash flick': '沒有睫毛翹尾的眼睛',
    'A lash flick at the outer corner of each eye': '每隻眼睛外角有一撇睫毛',
    'whole eye': '整個眼睛',
    'Shades on hair': '墨鏡架在頭上',
    'Sunglasses on hair': '太陽眼鏡架在頭上',
    Sunglasses: '太陽眼鏡',
    // 髮型、鬍子、服裝
    Short: '短髮',
    Long: '長髮',
    Spiky: '刺蝟頭',
    'Bowl cut': '西瓜頭',
    'Slicked back': '油頭',
    'High ponytail': '高馬尾',
    'Low ponytail': '低馬尾',
    'Long waves': '長捲髮',
    'Long with bangs': '長髮有瀏海',
    Stubble: '鬍渣',
    Goatee: '山羊鬍',
    Moustache: '八字鬍',
    'Full beard': '落腮鬍',
    'Long beard': '長鬍子',
    'Plain cap': '素面鴨舌帽',
    'Flap cap': '護耳帽',
    'Business suit': '西裝',
    'Suit and tie': '西裝打領帶',
    Blazer: '西裝外套',
    'Bomber jacket': '飛行外套',
    'Long coat': '長大衣',
    Vest: '背心',
    'Tank top': '無袖背心',
    'Long tank top': '長版無袖背心',
    'Long-sleeved shirt': '長袖襯衫',
    'Open shirt': '敞開襯衫',
    Turtleneck: '高領毛衣',
    'Fitted dress': '合身洋裝',
    Jeans: '牛仔褲',
    'Low-cut Jeans': '低腰牛仔褲',
    Shorts: '短褲',
    'Loose shorts': '寬鬆短褲',
    Skirt: '裙子',
    'Short Skirt': '短裙',
    'Long Skirt': '長裙',
    Boots: '靴子',
    // 顏色
    Black: '黑色',
    White: '白色',
    Gray: '灰色',
    Silver: '銀色',
    Gold: '金色',
    'Rose gold': '玫瑰金',
    Blonde: '金髮',
    Ginger: '薑紅色',
    Red: '紅色',
    Orange: '橘色',
    Yellow: '黃色',
    Green: '綠色',
    Lime: '萊姆綠',
    Teal: '藍綠色',
    Blue: '藍色',
    Navy: '海軍藍',
    Indigo: '靛色',
    Purple: '紫色',
    Pink: '粉紅色',
    Tan: '棕褐色',
    Pale: '白皙',
    Pastel: '粉彩',
    Dark: '深色',
    Light: '淺色',
    Original: '原色',

    // 首次使用／更新說明
    'See what\'s new': '查看新功能',
    "See what's new!": '查看新功能！',
    Features: '新功能',
    Fixes: '修正',
    Changes: '變更',
    Testing: '測試',
    Contributors: '貢獻者',
    "Let's Go": '開始吧',
    'Stay tuned, and thanks for using Pixel Agents!': '敬請期待，感謝使用 Pixel Agents！',
    'In this office, your AI agents become tiny pixel characters: they type at their desks while they work, wander off when they\'re done, and speak up when they need you.':
      '在這個辦公室裡，你的 AI agent 會變成像素小人：工作時在桌前打字，做完會四處走走，需要你時會出聲。',
    'The office watches your Claude Code sessions and brings them to life in here. New to Claude Code? Download it first:':
      '辦公室會監看你的 Claude Code 工作階段，讓它們在這裡活起來。還沒用過 Claude Code？先下載：',
    'This works through Claude Code Hooks, small event listeners that notify Pixel Agents whenever something happens in your Claude sessions.':
      '這是透過 Claude Code Hooks 運作：一些小型的事件監聽器，Claude 工作階段有動靜時就通知 Pixel Agents。',
    'Enjoy your new office! Questions, ideas, or pixel art to show off? Come hang out in our Discord.':
      '好好享受新辦公室！有問題、點子或想炫耀像素畫？歡迎來我們的 Discord。',
    'We owe you an apology!': '我們欠你一個道歉！',
    "We're really sorry about that.": '真的很抱歉。',
    "We've just migrated to fully open-source assets, all built from scratch with love. Unfortunately, this means your previous layout had to be reset.":
      '我們剛改用完全開源、從頭打造的素材。可惜這代表你之前的格局必須重設。',
    'The good news? This was a one-time thing, and it paves the way for some genuinely exciting updates ahead.':
      '好消息是：這只會發生一次，也為接下來真正令人期待的更新鋪路。',
    'Not a song code. They look like TOWN-5-8F3A21C0.': '這不是歌曲代碼，代碼長得像 TOWN-5-8F3A21C0。',

    // 更新說明（What's New）條目
    'Characters: design your cast with a wardrobe, colours, a pixel editor and custom items':
      '角色：用衣櫥、配色、像素編輯器和自訂物品打造你的角色陣容',
    'Launch as a character from the roster, and give each Directory its default characters':
      '從角色名單選一個角色啟動，並替每個資料夾設定預設角色',
    'Recent conversations: resume past Claude Code sessions from the sidebar or the phone menu':
      '最近的對話：從側欄或手機選單繼續過去的 Claude Code 工作階段',
    'Usage bars for your Claude Code plan, and a context health bar on every agent':
      'Claude Code 方案的用量條，以及每個 agent 的 context 健康條',
    'Office radio: procedural 8-bit music with moods and shareable song codes':
      '辦公室收音機：程序產生的 8-bit 音樂，有不同氣氛，還能分享歌曲代碼',
    'A livelier office: characters blink and rest in their chairs, and a new loading screen':
      '更生動的辦公室：角色會眨眼、坐在椅子上休息，還有新的載入畫面',
    'Pixel icons and numbers, and one agent card order shared by every device':
      '像素風圖示與數字，所有裝置共用同一個 agent 卡片順序',
    'Agents and their sub-agents stay correct across resume, restart and reconnect':
      '繼續、重新啟動、重新連線後，agent 和子 agent 都維持正確',
    'Links and paths wrapped across terminal rows open and copy whole':
      '終端機裡跨行折斷的連結和路徑可以完整開啟與複製',
    'Characters, roster launch, recent conversations, usage bars, the office radio, and the lifecycle fixes':
      '角色、角色名單啟動、最近的對話、用量條、辦公室收音機，以及生命週期修正',
    'Review of the whole release and its review fixes': '審查整個版本與審查後的修正',
    'Embedded terminal in the browser: launch, watch and drive agents from npx pixel-agents':
      '瀏覽器內嵌終端機：從 npx pixel-agents 啟動、觀看並操作 agent',
    'Mobile web app: swipe between office and terminal, touch input, and a key bar above the keyboard':
      '手機網頁版：在辦公室與終端機之間滑動切換、觸控輸入，鍵盤上方有按鍵列',
    'Agent cards with mug shots and status, in VS Code and the browser': 'VS Code 和瀏覽器中的 agent 卡片，附大頭照與狀態',
    'Directories: launch agents into workspace folders or your own, with path suggestions and Areas':
      '資料夾：在工作區資料夾或自選資料夾啟動 agent，附路徑建議與區域',
    'Layout editor: Alt+drag copies, desks carry their items, stroke undo, and a colour eyedropper':
      '格局編輯器：Alt＋拖曳複製、桌子連同上面的物品一起移動、逐筆復原、取色滴管',
    'Skip permissions is now a Settings toggle applied to every launch (off by default)':
      '「略過權限確認」改成設定裡的開關，套用到每次啟動（預設關閉）',
    'Workspace folders and the standalone start directory are listed in the drawer only when turned on in Settings':
      '工作區資料夾與獨立版的啟動目錄，要在設定開啟才會列在抽屜裡',
    'The standalone access token survives restarts; --rotate-token replaces it':
      '獨立版的存取 token 重新啟動後仍保留；用 --rotate-token 換新',
    'Embedded terminal, mobile web app, agent cards, Directories, and layout editor upgrades':
      '內嵌終端機、手機網頁版、agent 卡片、資料夾，以及格局編輯器升級',
    'Claude Code Agent Teams visualization with lead badges, role labels, and coordinated lifecycle':
      'Claude Code Agent Teams 視覺化：隊長徽章、角色標籤、協調的生命週期',
    'Claude Code 2.1.220 support: named spawns become seated teammates, unnamed spawns stay watched sub-agents':
      '支援 Claude Code 2.1.220：具名產生的會成為有座位的隊友，未具名的維持被監看的子 agent',
    'Context gauge on every agent, sized to the model its session runs': '每個 agent 都有 context 量表，依工作階段使用的模型決定上限',
    'Animated pets with saved placement, petting interactions, and external pet packs':
      '會動的寵物：記住擺放位置、可以摸摸，也能載入外部寵物包',
    'Auto-tiling carpets with color controls, painting tools, undo, and persistence':
      '自動拼接的地毯：可調顏色、有繪製工具、可復原、會保存',
    'Workspace Areas that map folders to office zones and guide agent seating':
      '工作區區域：把資料夾對應到辦公室區塊，引導 agent 入座',
    'Optional settings to show the panel and spawn an agent automatically at startup':
      '可選設定：啟動時自動顯示面板並產生一個 agent',
    'Standalone and Architecture': '獨立版與架構',
    'Run the browser office with npx pixel-agents': '用 npx pixel-agents 執行瀏覽器版辦公室',
    'Layered architecture with a shared runtime, provider contracts, and transport adapters':
      '分層架構：共用 runtime、provider 介面與傳輸轉接層',
    'Multi-server hook fan-out lets VS Code and standalone run together': 'hook 可分送給多個 server，VS Code 與獨立版能同時執行',
    'Published AsyncAPI WebSocket contract with generated TypeScript bindings':
      '發佈 AsyncAPI WebSocket 規格，並產生 TypeScript 綁定',
    'Preserve agent tracking across terminal moves and align teammate lifecycle behavior':
      '終端機移動時持續追蹤 agent，並統一隊友的生命週期行為',
    'Honor explicit standalone ports and restore browser-mock hot reload': '遵守獨立版指定的 port，並恢復瀏覽器 mock 的熱重載',
    'Improve Areas seating for custom-named folders and polish editor layouts': '改善自訂名稱資料夾的區域入座，並調整編輯器版面',
    'Fix duplicate agent adoption on Windows and a /clear session reassignment race':
      '修正 Windows 上重複接管 agent，以及 /clear 後工作階段重新指派的競態',
    'Render restored agents reliably, in VS Code and on standalone reconnect': '在 VS Code 與獨立版重新連線時，穩定顯示還原的 agent',
    'Surface hook install failures instead of logging false success': 'hook 安裝失敗時明確顯示，不再誤記為成功',
    'Fix the Windows build for paths with spaces and keep JSONL discovery active with hooks':
      '修正 Windows 路徑含空白時的建置，並在使用 hooks 時保持 JSONL 偵測',
    'Testing and Release Infrastructure': '測試與發佈基礎設施',
    'Comprehensive narrated Playwright e2e coverage for VS Code and standalone':
      'VS Code 與獨立版完整的旁白式 Playwright e2e 測試',
    'Verified npm packaging and provenance-ready publishing pipeline': '驗證過的 npm 打包，以及支援來源證明的發佈流程',
    'Animated pet system, bundled pet sprites, and pet interactions': '寵物動畫系統、內建寵物圖與寵物互動',
    'Carpet system and foundational Playwright e2e infrastructure': '地毯系統與 Playwright e2e 測試基礎',
    'Automatic panel display and agent startup settings': '自動顯示面板與 agent 啟動設定',
    'Cross-platform Windows build script and server test isolation': '跨平台的 Windows 建置腳本與 server 測試隔離',
    'Workspace JSONL discovery with hooks enabled': '啟用 hooks 時的工作區 JSONL 偵測',
    'Standalone rendering fix for agents that already exist on connect': '修正獨立版連線時已存在 agent 的顯示',
    'Restored-agent rendering fix': '修正還原 agent 的顯示',
    'Reported the hook-install and restored-agent rendering bugs': '回報 hook 安裝與還原 agent 顯示的問題',
    'Early Agent Teams implementation that informed the shipped design': '早期的 Agent Teams 實作，奠定正式版的設計',
    'Claude 2.1.220 sub-agents and teammates, context gauge, Workspace Areas, layout-editor polish, narrated e2e review':
      'Claude 2.1.220 子 agent 與隊友、context 量表、工作區區域、格局編輯器調整、旁白式 e2e 審查',
    'Architecture, Agent Teams, standalone, multi-server, file-watcher and CI hardening, e2e, and release work':
      '架構、Agent Teams、獨立版、多 server、檔案監看與 CI 強化、e2e 與發佈工作',
    'Hooks-first session management with dual-mode architecture (hooks + heuristic fallback)':
      '以 hooks 優先的工作階段管理，雙模式架構（hooks＋推測備援）',
    'Claude Code hooks for instant agent status detection': '用 Claude Code hooks 即時偵測 agent 狀態',
    'External session support and Agent tool recognition': '支援外部工作階段，並辨識 Agent 工具',
    'Multi-root workspace agent detection across all workspace folders': '多根工作區：偵測所有工作區資料夾的 agent',
    'Load custom characters from external asset directories': '從外部素材資料夾載入自訂角色',
    'Tailwind CSS v4 migration for the webview UI': 'webview 介面遷移到 Tailwind CSS v4',
    'Prevent duplicate restores, fix tool status reconnect, improve agent tool detection':
      '防止重複還原、修正重新連線後的工具狀態、改善 agent 工具偵測',
    'Add shared/ to lint, format, and lint-staged': '把 shared/ 納入 lint、format 與 lint-staged',
    'Dependabot dev-dependency group bumps': 'Dependabot 開發相依套件群組升級',
    'Multi-root workspace agent detection': '多根工作區 agent 偵測',
    'Duplicate restore, tool status reconnect, tool detection fixes': '修正重複還原、工具狀態重新連線、工具偵測',
    'Custom characters from external asset directories': '從外部素材資料夾載入自訂角色',
    'Claude Code hooks integration, Tailwind v4 migration': 'Claude Code hooks 整合、遷移到 Tailwind v4',
    'Hooks-first dual-mode architecture, review coordination': 'hooks 優先的雙模式架構、審查協調',
    'Bypass permissions mode — right-click "+ Agent" to skip tool approvals': '略過權限模式：在「+ Agent」按右鍵即可略過工具核准',
    'External asset packs — load furniture from user-defined directories': '外部素材包：從自訂資料夾載入家具',
    'Improved seating, sub-agent spawning, and background agent support': '改善入座、子 agent 產生，並支援背景 agent',
    'Always show overlay setting for agent labels': 'agent 名稱「一律顯示」設定',
    'Agent connection diagnostics and JSONL parser resilience': 'agent 連線診斷，並強化 JSONL 解析',
    'Browser preview mode for development and review': '供開發與審查用的瀏覽器預覽模式',
    'Agents not appearing on Linux Mint/macOS when no folder is open': '修正 Linux Mint／macOS 未開資料夾時 agent 不出現',
    'Playwright e2e tests with mock Claude CLI': '使用模擬 Claude CLI 的 Playwright e2e 測試',
    'Bump Vite 8.0, ESLint 10, and various dependency updates': '升級 Vite 8.0、ESLint 10 與多個相依套件',
    'CI improvements for Dependabot and badge updates': '改善 Dependabot 的 CI 與徽章更新',
    'External asset packs support': '支援外部素材包',
    'Linux/macOS fix for no-folder workspaces': '修正 Linux／macOS 未開資料夾的工作區',
    'Always show overlay setting': '「一律顯示名稱」設定',
    'Playwright e2e tests, browser preview mode': 'Playwright e2e 測試、瀏覽器預覽模式',
    'Agent diagnostics, JSONL resilience, CI improvements': 'agent 診斷、JSONL 強化、CI 改善',
  };

  // 變數部分本身也可能是對照表裡的詞（例如「Hair colour」的 Hair）
  const word = (text) => EXACT[text] ?? text;
  const DURATION_UNITS = { d: '天', h: '小時', m: '分' };
  const duration = (text) =>
    text === '<1m'
      ? '不到 1 分鐘'
      : text.replace(/(\d+)([dhm])/g, (_, n, unit) => `${n} ${DURATION_UNITS[unit]}`).replace(/分$/, '分鐘');

  // 帶變數的文字：比 EXACT 晚比對，避免「Edit office layout」被 Edit (.+) 吃掉；同一句有長短兩種寫法的，長的排前面
  const PATTERNS = [
    [
      /^To bring your agents to life in real time, Pixel Agents adds hooks for (\d+) Claude Code events to ~\/\.claude\/settings\.json\. Note that your existing settings are kept, and a one-time backup is saved as settings\.json\.pixel-agents\.backup\.$/,
      (_, n) =>
        `為了讓 agent 即時動起來，Pixel Agents 會在 ~/.claude/settings.json 加上 ${n} 個 Claude Code 事件的 hooks。原本的設定都會保留，並先備份一次，存成 settings.json.pixel-agents.backup。`,
    ],
    [
      /^(\d+)% context left \((\d+)k of (\d+)k tokens used\)$/,
      (_, n, used, max) => `context 剩 ${n}%（已用 ${used}k／${max}k tokens）`,
    ],
    [/^(\d+)% context left$/, (_, n) => `context 剩 ${n}%`],
    // 用量條的滑鼠提示；時間是「2d 3h」「5h 12m」「<1m」這種縮寫
    [/^Updated just now$/, () => '剛剛更新'],
    [/^Updated (.+) ago$/, (_, ago) => `${duration(ago)}前更新`],
    [/^Updates once a (.+) session replies$/, (_, name) => `${name} 的對話有回覆後就會更新`],
    [/^Launch as (.+) in (.+)$/, (_, name, dir) => `在 ${dir} 以 ${name} 啟動`],
    [/^Launch as (.+)$/, (_, name) => `以 ${name} 啟動`],
    [/^Launch (.+) in$/, (_, name) => `啟動 ${name}，位置：`],
    [/^Edit (.+)$/, (_, name) => `編輯 ${name}`],
    [/^Resume "(.+)"$/, (_, title) => `繼續「${title}」`],
    [/^Go to "(.+)"$/, (_, title) => `前往「${title}」`],
    [/^Show all (\d+) characters of (.+)$/, (_, n, dir) => `顯示 ${dir} 的全部 ${n} 個角色`],
    [/^Step (\d+) of (\d+)$/, (_, n, total) => `第 ${n}／${total} 步`],
    [/^What's New in v(.+)$/, (_, v) => `v${v} 新功能`],
    [/^Name for (.+)$/, (_, name) => `${name} 的名稱`],
    [/^Paint with (.+)$/, (_, tool) => `用${word(tool)}繪製`],
    [/^Search (.+)$/, (_, dir) => `搜尋 ${dir}`],
    [/^Add (.+)$/, (_, item) => `新增${word(item)}`],
    [/^Remove (.+)$/, (_, item) => `移除 ${word(item)}`],
    [/^Delete (.+)$/, (_, item) => `刪除 ${word(item)}`],
    // 格局編輯器的預設名稱
    [/^Floor (\d+)$/, (_, n) => `地板 ${n}`],
    [/^Wall (\d+)$/, (_, n) => `牆壁 ${n}`],
    [/^Carpet (\d+)$/, (_, n) => `地毯 ${n}`],
    // 角色編輯器的顏色欄位
    [/^(.+) — double-click to rename$/, (_, name) => `${name}（按兩下重新命名）`],
    [/^(.+): custom colour$/, (_, piece) => `${word(piece)}：自訂顏色`],
    [/^(.+) saturation and brightness$/, (_, piece) => `${word(piece)}飽和度與亮度`],
    [/^(.+) hue$/, (_, piece) => `${word(piece)}色相`],
    [/^(.+) hex$/, (_, piece) => `${word(piece)}色碼`],
    [/^(.+) colour$/, (_, piece) => `${word(piece)}顏色`],
    // agent 頭上的工具狀態（server 端產生）
    [/^Using (.+)$/, (_, tool) => `使用 ${tool}`],
    [/^Reading (.+)$/, (_, file) => `讀取 ${file}`],
    [/^Editing (.+)$/, (_, file) => `編輯 ${file}`],
    [/^Writing (.+)$/, (_, file) => `寫入 ${file}`],
    [/^Running: (.+)$/, (_, cmd) => `執行：${cmd}`],
    [/^Subtask: (.+)$/, (_, task) => `子任務：${task}`],
  ];

  const translate = (text) => {
    const key = text.trim();
    if (!key) return null;
    const exact = EXACT[key];
    const translated =
      exact ??
      PATTERNS.reduce((found, [re, fn]) => found ?? (re.test(key) ? key.replace(re, fn) : null), null);
    if (translated == null) return null;
    // 保留原本前後的空白，避免排版跑掉
    return text.replace(key, translated);
  };

  const ATTRS = ['title', 'aria-label', 'placeholder'];

  // 終端機（xterm DOM renderer、無障礙鏡像）裡是 Claude Code 的輸出，不能動
  const isInTerminal = (node) => !!(node.parentElement ?? node).closest?.('.xterm');

  const translateTextNode = (node) => {
    if (isInTerminal(node)) return;
    const next = translate(node.nodeValue);
    if (next != null && next !== node.nodeValue) node.nodeValue = next;
  };

  const translateAttrs = (el) => {
    if (isInTerminal(el)) return;
    ATTRS.forEach((attr) => {
      const value = el.getAttribute(attr);
      if (!value) return;
      const next = translate(value);
      if (next != null && next !== value) el.setAttribute(attr, next);
    });
  };

  const translateTree = (root) => {
    if (root.nodeType === Node.TEXT_NODE) return translateTextNode(root);
    if (root.nodeType !== Node.ELEMENT_NODE) return;
    translateAttrs(root);
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    while (walker.nextNode()) {
      const node = walker.currentNode;
      if (node.nodeType === Node.TEXT_NODE) translateTextNode(node);
      else translateAttrs(node);
    }
  };

  const start = () => {
    document.documentElement.lang = 'zh-Hant';
    translateTree(document.body);
    // 終端機的輸出不是介面文字：不翻（剛好跟對照表同字的輸出會被改掉），而且輸出時每一列都會進來，查表很浪費
    const isInTerminal = (node) => Boolean((node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement)?.closest('.xterm'));
    new MutationObserver((mutations) => {
      mutations.forEach((m) => {
        if (isInTerminal(m.target)) return;
        if (m.type === 'characterData') translateTextNode(m.target);
        else if (m.type === 'attributes') translateAttrs(m.target);
        else m.addedNodes.forEach(translateTree);
      });
    }).observe(document.body, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
      attributeFilter: ATTRS,
    });
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
