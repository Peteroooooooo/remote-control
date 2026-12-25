# rcY 開發與使用指南

本分支以 [Peteroooooooo/remote-control](https://github.com/Peteroooooooo/remote-control) 的 AGPL-3.0 程式為基礎。以下為 YChen0317/rcY 在 926b9ca 之後的修改。保留原授權、套件、執行檔及 Gradle 目錄。發行流程與下載來源以本倉庫為準。

**先在兩端使用相同版本的 rcY 並完成配對。** 上游發行包不含本分支的擴充功能。rcY 預設停用上游自動更新，桌面端在設定本分支的簽章公鑰前不會請求更新清單。首次測試 KVM 或隱私屏時，請保留可操作的本機鍵鼠與實體螢幕。

| 想做的事 | 從哪裡開始 |
| --- | --- |
| 兩台電腦共用鍵鼠 | 兩端啟用 [宿舍 KVM](#宿舍-kvm)，在控制端設定穿越邊緣 |
| 透過 SSH 連入 WSL | 在 [Windows 主機](#windows-主機和-wsl-ssh) 啟用 SSH，再由用戶端複製連線設定 |
| 在桌面傳送檔案 | [拖放或瀏覽遠端目錄](#拖放與按需瀏覽)會保留同名檔案 |
| 持續推送資料夾 | 先閱讀[單向同步](#單向資料夾同步)的覆寫規則，再啟動工作 |

## 既有架構和新功能

| 上游模組 | 沿用和擴充 |
| --- | --- |
| rc-ident、rc-node、rc-net、vendor/iroh、apps/rc-relay | 裝置身分、配對、裝置證明、存取控制、直連與中繼。無新 VPN 或外層 TLS |
| rc-proto、rc-stream、rc-audio、rc-viewer | 保留桌面影像、4:4:4、FEC、音訊及原有訊息。新功能使用獨立終端連線，不啟動影像擷取 |
| apps/remote-control | 沿用主機准入、終端、檔案傳輸、剪貼簿、虛擬顯示、隱私和平台輸入。新增原生 KVM、WSL SSH、同步與設定 |
| rc-mobile、rc-android、rc-ios、Android Kotlin 和 iOS Swift | Android 使用既有虛擬螢幕記憶協定。手機未新增 KVM、同步或 SSH 代理介面 |
| .github/workflows | rcY 日常測試、分平台發行與中繼映像 |

終端串流沿用 `rc/term/1`、裝置驗證和主機准入。原有 `OPEN` 種類 1–5 不變。擴充功能必須收到對應的完整 `READY` 才能傳送內容。9（ClipboardExtended）和 10（EnvTelemetry）保留。Android 可在桌面握手中附帶已儲存的螢幕規格。

| OPEN 種類 | 用途 | READY |
| --- | --- | --- |
| 6 · WslSsh | Windows 主機的 WSL SSH | `v2/rcy/wsl-ssh/1` |
| 7 · KvmInput | 宿舍 KVM | `v2/rcy/kvm/1/windows` 或 `v2/rcy/kvm/1/macos`。未宣告平台的舊用戶端仍收到 `v2/rcy/kvm/1` |
| 8 · FileSync | 單向同步及收件目錄查詢 | `v2/rcy/file-sync/1` |
| 11 · FileBrowse | 查詢主目錄下的一層目錄 | `v2/rcy/file-browse/1` |

## 設定

在大廳主畫面、Windows 托盤和 macOS 選單列可查看遠端桌面、宿舍 KVM、WSL SSH 監聽或傳輸、資料夾同步等同時進行的活動。只有最後一項結束後才會恢復待機。KVM 等候網路、重連或因桌面連線而暫停時，可在設定頁檢查原因。

在 **設定 → rcY** 選擇已配對的控制目標，按 **儲存 rcY 設定**。大廳和托盤可即時啟停 KVM 或 WSL 監聽。更換目標或監聽位址會結束舊的工作及其 SSH 連線。只對信任的裝置開啟免確認控制。以下範例使用配對名稱 `laptop`，設定中的自動啟動目標則需完整 ID。

`rcy.json` 與目前金鑰的 `settings.txt` 同目錄。預設路徑為 Windows 的 `%APPDATA%\remote-control` 或 macOS 的 `~/Library/Application Support/remote-control`。服務模式需核對服務使用的目錄。大廳會依檔案修改時間和大小重新載入，儲存時只更新已編輯的欄位。設定檔會拒絕未知欄位。

服務、大廳與獨立 CLI 透過本機節點交換活動及桌面對端。預設設定檔每秒更新執行中的跨程序工作，程序異常結束後記錄約 6 秒到期。自訂金鑰使用所屬節點和程序內狀態，避免資料混入預設設定檔。狀態報告不授予控制或檔案存取權。

以下為可合併至設定檔的範例，請只開啟需要的權限。空白的自動啟動欄位表示停用。

```json
{
  "kvm_enabled": true,
  "kvm_edge": "Right",
  "kvm_rtt_ms": 3.0,
  "dorm_ssids": [],
  "dorm_gateway_macs": [],
  "kvm_auto_peer": "",
  "wsl_ssh_enabled": false,
  "wsl_distro": "Ubuntu",
  "wsl_ssh_port": 2223,
  "wsl_idle_shutdown_secs": 900,
  "wsl_dedicated": false,
  "wsl_tunnel_peer": "",
  "wsl_tunnel_enabled": false,
  "wsl_listen": "127.0.0.1:2222",
  "clipboard_mib": 64,
  "smart_mac_keys": true,
  "smart_windows_keys": false,
  "capture_system_keys": true,
  "drop_target_dir": "Downloads",
  "drop_copy_remote_path": false,
  "match_display": true,
  "sync_receive": false
}
```

### 宿舍 KVM

兩端都執行 `kvm enable`。其餘指令在鍵鼠所在端執行。

```sh
remote-control kvm enable
remote-control kvm layout right
remote-control kvm detect
remote-control kvm status
remote-control kvm connect laptop
```

可選 `left`、`right`、`top`、`bottom`。從指定邊緣移入遠端，從相反邊緣移回。也可按 **Ctrl+Alt+Shift+K** 進入遠端中央，再按一次回到原來位置。長按只切換一次。**F12** 強制返回。macOS 使用實體 Control、Option、Shift 和 K。另一個終端可用 `remote-control kvm disable` 停用。

- Windows 使用整個虛擬桌面的外緣，支援負座標與滑鼠側鍵 XBUTTON1/2。遠端操作時將游標固定在目前螢幕內並隱藏。建議在登入使用者的大廳啟用，Session 0 仍有輸入限制。
- macOS 使用多螢幕桌面的外緣，支援觸控板的垂直與水平像素捲動。先授予輔助使用及輸入監控權限。遠端操作時解除滑鼠與游標的連動並隱藏游標。事件掛鉤連續逾時前五次會重新啟用，第六次停止擷取，正常事件會清零計數。
- 兩端交接時非同步釋放修飾鍵。離開或中斷時由游標守衛復原。

`kvm detect` 顯示目前可取得的 SSID 及閘道 MAC。`kvm status` 顯示設定與節點回報的階段、RTT、直連 IP、符合的網路識別和暫停原因。若沒有相容的本機節點，CLI 會明確提示無法取得執行狀態。

`rcy-config` 可修改單一欄位。請把範例網路名稱和 MAC 換成探測值。重複指定同一選項可建立清單，`--clear-ssids`、`--clear-gateways` 可清空。自動啟動另用 `--kvm-auto-peer` 或 `--wsl-tunnel-peer` 指定完整裝置 ID。

```sh
remote-control rcy-config --dorm-ssid "Dorm Wi-Fi" --dorm-gateway-mac 02:11:22:33:44:55 --kvm-rtt-ms 3
remote-control rcy-config --wsl-listen 127.0.0.1:2222 --wsl-tunnel-enabled true
```

KVM 只向可直連的 LAN 位址撥號。兩端會檢查對端路由所屬的實體網卡和子網路，排除 VPN、EasyTier 和 TUN。IPv4 支援私有位址、鏈路本地位址與校園網常用的 `100.64.0.0/10`。IPv6 需同一網段且前綴長度至少 64。每個非空白名單都必須在同一張網卡上符合。閘道 MAC 來自系統鄰居快取。macOS 如無法讀取 SSID，請檢查定位服務及啟動程式的權限。

預設進入門檻為 3 ms。啟用後連續 4 次採樣達到門檻，或單次超過兩倍門檻，會退回待機。網路探測逾時暫停輸入並重試。移動事件先合併，再與按鍵及點擊循序走可靠串流。

KVM 使用獨立准入，不占用主機的桌面或終端名額。任一端出現遠端桌面（包括手機連線）都會暫停 KVM 並釋放按鍵。桌面結束後重新判斷條件。暫時斷線後退避重連，最長間隔 30 秒。明確拒絕或撤銷權限後停止重試。

### Windows 主機和 WSL SSH

在 WSL 安裝 `openssh-server`，將用戶端公鑰放入 Linux 使用者的 `~/.ssh/authorized_keys`。Windows 使用者可在 `%UserProfile%\.wslconfig` 設定回環轉送和虛擬機閒置時間（毫秒）。

```ini
[wsl2]
localhostForwarding=true
vmIdleTimeout=60000
```

在 WSL 的 `/etc/ssh/sshd_config` 設定下列選項，確認沒有其他對外的 `ListenAddress`。

```text
Port 2223
ListenAddress 127.0.0.1
PasswordAuthentication no
PermitRootLogin no
```

Ubuntu 24.04 若由 `ssh.socket` 接管連接埠，請先以 `sudo sshd -t` 檢查設定，在本機 WSL 主控台切換到 `ssh.service`，再確認監聽位址。

```sh
sudo systemctl disable --now ssh.socket
sudo systemctl enable --now ssh.service
sudo systemctl restart ssh.service
ss -ltn
```

在 Windows 主機開啟 `wsl_ssh_enabled`，確認發行版名稱和連接埠一致。Windows 的 2223 埠需留給該 WSL 服務。主機先連回環位址，只有收到拒絕才用 `wsl.exe` 啟動 sshd，每 200 毫秒重試，整個啟動流程上限 35 秒。服務模式需由 WSL 擁有者登入主控台。SSH 仍會驗證主機指紋與金鑰。

在 Windows 裝置選單按 **Copy WSL SSH config**，或執行 `remote-control wsl-ssh-config laptop` 產生帶有執行檔路徑的設定。將設定放入用戶端的 `~/.ssh/config`，供 OpenSSH 或 VS Code Remote-SSH 使用。若執行檔已在 PATH 中，也可以使用下列範例。

```sshconfig
Host dorm-wsl
    HostName dorm-wsl
    User your_linux_user
    ProxyCommand remote-control wsl-proxy laptop
    StrictHostKeyChecking ask
```

沒有 ProxyCommand 的程式可使用本機轉送。另一個終端連到 127.0.0.1 的 2222 埠。

```sh
remote-control wsl-tunnel laptop -L 127.0.0.1:2222
ssh -p 2222 your_linux_user@127.0.0.1
```

`-L` 與 `--listen` 等效。省略時使用 `wsl_listen`，只允許回環位址與非零連接埠。大廳可用 `wsl_tunnel_enabled` 啟停已選目標。若沒有本機節點，WSL 命令可用預設設定檔既有的 `devices.txt` 和 `device.key` 連至已配對的電腦。明確拒絕時不會繞過節點。每個 SSH 用戶端各自開啟串流並驗證版本。同一監聽器可重用連線，關閉單一串流不會中斷其他工作階段。

- **直連**的 `OPEN.text` 為空。`READY` 後立即雙向轉送原始 SSH 位元組，允許伺服器先送出識別字串。
- **透過大廳連線池**時，請求帶有 `OPEN.text = "rcy/wsl-frames/1"`。主機只在收到這個標記時，才於 `READY` 前回報分幀能力，用戶端確認版本後送出空的 `DATA`。主機等待確認最多 30 秒。逾時、提早結束或格式錯誤會關閉該串流，絕不在同一串流切換成原始 SSH。

舊主機若回覆相容的 `READY` 卻沒有宣告能力，用戶端會在讀取標準輸入前改用新的直連。為避免舊版主機仍用三秒探測，請同步升級兩端。

**閒置終止會停止發行版內所有工作。** 僅適合沒有其他背景工作的專用發行版。預設 `wsl_dedicated` 為 `false`。啟用後，成功連到 sshd 後，最後一條主機連線結束才開始計時，`wsl_idle_shutdown_secs` 預設 900 秒，設 0 可停用。到期會確認 SSH 開關、發行版、專用模式和閒置秒數未變、期間未新增連線、發行版仍在執行且沒有互動式 TTY。服務模式還要核對同一次主控台登入。無法確認時會跳過終止。無 TTY 的背景程序仍可能被中斷。其他 WSL 發行版及 Docker 仍可能占用記憶體。

### 桌面輸入、剪貼簿與顯示

- **macOS 檢視器與 KVM** 共用 `smart_mac_keys`。向非 Mac 主機傳送 ⌘ 與 A/C/F/L/N/O/P/R/S/T/V/W/X/Y/Z 的組合鍵時改用 Ctrl，可加 Shift。單按 ⌘ 仍代表 Win。可在會話選單切換。⌘C 在遠端終端可能中斷程式。
- **Windows 控制 Mac** 時，一般 Ctrl 快捷鍵沿用 Command。Mac 主機可在設定開啟 `smart_windows_keys`。識別到 Windows 控制端且前景為 Terminal、iTerm2、Ghostty、Alacritty、kitty、WezTerm 或 Warp 時，Ctrl+C 會保留 Control+C。未識別的終端及編輯器內嵌終端仍用既有映射。
- **Windows 檢視器** 預設擷取系統快捷鍵。在工具列關閉 `capture_system_keys` 後，本機輸入法、表情面板和語音輸入可提交文字。失焦時清理按鍵和輸入法狀態。
- **剪貼簿** 支援文字、RTF、PNG 與檔案清單。`ClipOffer` 序號 0 宣告 RTF 能力，舊端收到純文字。複製富文字時優先處理文字，避免誤傳預覽圖。Windows 同時提供 PNG 和 DIB。`clipboard_mib` 可設 1–256，文字上限仍為 16 MiB。Finder 延遲貼上每批最多暫存 1 GiB，逾時或連線結束時取消。
- **顯示記憶** 依設定檔和對端裝置儲存。Windows 或 Mac 啟用 `match_display` 後，首次可寫連線會為虛擬螢幕填入本機解析度、刷新率和縮放。實體螢幕保留原解析度和刷新率，只會要求主機支援的最接近縮放，收到主機確認後才保存。沿用主機的閒置還原流程。既有設定優先，唯讀連線不發出還原要求。
- **Android** 建立虛擬螢幕時依裝置密度選擇縮放。可勾選下次連至此主機時還原虛擬螢幕，最多四個。手動縮放另由「記住縮放」控制。若 Windows 主機僅還原部分螢幕，未成功的規格仍留在裝置偏好中。
- **Windows 實體隱私模式** 在金鑰旁建立 `rcy-physical-active`。看門狗繼承主機權杖，服務模式使用 SYSTEM。父程序異常退出後會跟隨目前桌面、等待虛擬驅動逾時，並在約 8.6 秒內退避重試。每次啟用會寫入新的識別碼，舊看門狗不會覆蓋重啟後的新會話。確認實體輸出恢復才刪除標記。連續三次驅動保活失敗時主動退出隱私模式。斷線鎖定重試耗盡後會記錄警告並解除輸入攔截、嘗試復原顯示。**若 Windows 未能鎖定，本機可能顯示未鎖定的桌面。** 首次使用前請在有人值守的環境驗證。

### 拖放與按需瀏覽

將檔案或資料夾拖進可控制的檢視器，每批最多 128 項，依序上傳並顯示結果。`drop_target_dir` 只接受 `Downloads`（預設）或 `Desktop`。同名項目自動編號。啟用 `drop_copy_remote_path` 會將主機回報的原生絕對路徑逐行複製到本機剪貼簿，這次寫入不會同步回主機。

人工批准只允許同一裝置透過目前可控制的主桌面向上述目錄進行防覆寫拖放。主桌面斷線或被替換時會中止舊傳輸。唯讀、獨立視窗與受限工作階段本身均不授予拖放權限。列目錄、任意路徑上傳、下載和終端仍須各自通過准入。傳輸沿用 `Get`／`Put` 與 `FLAG_SAFE_FILE`，需對端確認 `COPY_READY`。一般 CLI `cp` 行為維持原樣。

在大廳裝置選單、Windows 工具列或 macOS 會話選單選「瀏覽遠端檔案」。會話入口會喚起所屬大廳。可從主目錄、Desktop、Downloads、Documents 開始，用麵包屑或路徑欄切換目錄。每次只列出一層，目錄優先排序後取前 512 項。可依名稱、大小或修改時間排序、建立資料夾、上傳或下載檔案和資料夾，亦可拖入面板上傳。上傳後自動刷新。下載使用 `file_save_dir`，取消時已完成的檔案會保留。傳送時略過連結及特殊檔案。

### 單向資料夾同步

**同步會取代目的端同路徑檔案。** 先在接收端開啟 `sync_receive`。所有獲授權的同步端共用 `Downloads/RemoteControl/Sync`，子目錄取來源資料夾的最後一段名稱。各來源應使用不同名稱。同步不傳播刪除、不合併衝突，也不傳送空目錄或符號連結。來源不得與收件目錄重疊。可用檔案瀏覽器查看收件目錄。

```sh
remote-control sync laptop ./notes ./papers --exclude '*.tmp' --max-files 5000 --kib-per-sec 4096
remote-control sync laptop ./notes --watch --concurrency 2 --scan-interval-secs 0 --max-file-mib 1024
```

| 選項 | 預設與行為 |
| --- | --- |
| `--watch` | 預設只推送一次。啟用後由檔案系統事件觸發，以 400 毫秒合併變更路徑。遵守 `.gitignore`、`.ignore` 和 `--exclude`，略過隱藏檔。變更忽略規則時，重新檢查受影響的子目錄。 |
| `--scan-interval-secs` | 預設 0，停用週期掃描。監看時可指定正整數秒數重新核對本機中繼資料。 |
| `--max-file-mib`、`--max-files` | 單檔預設 1024 MiB，可設 1–1536 MiB。檔案數預設上限 10000，目錄深度上限 64。 |
| `--concurrency`、`--kib-per-sec` | 重用 QUIC 連線，預設 2 條串流，可設 1–8 條。每項工作共用預設 8192 KiB/s 的傳輸額度。 |

傳輸時以 256 KiB 分塊計算 SHA-256，只傳接收端需要的區塊。接收端在同目錄組裝暫存檔，驗證並執行 `sync_all` 後原子取代。單檔失敗會記錄錯誤，其他檔案可繼續。監看模式遇到斷線、暫時性 I/O 錯誤或來源在傳輸中變更，會退避重試，最長間隔 60 秒。收到監看器溢出通知時會自動全量核對。

`SyncIndex` 依裝置、來源目錄和工作分別儲存在 `rcy-sync-index-*.json`。長度和毫秒修改時間相同時重用區塊雜湊，已確認的檔案通常會略過傳送清單。若遠端檔案被單獨刪除，可在工作面板按 **Sync now** 重新比對清單。若本機工具修改內容卻保留長度和修改時間，請先更新檔案修改時間再同步。

#### 由大廳管理工作

在 **設定 → rcY → 資料夾同步工作** 選擇已配對的電腦和本機來源，填入排除規則（每行一條）。新工作預設停止。可手動同步、開始監看、停止、編輯或移除。面板顯示當前檔案、速率、最近同步時間、推送數與錯誤。啟用接收和修改工作都會立即保存。

工作清單和索引位於目前設定檔旁的 `rcy-sync.json` 和 `rcy-sync-index-*.json`。移除工作時清理對應索引。結束大廳時會停止監看並保存索引。即使記錄了 `enabled: true`，重新啟動大廳也不會自動監看。以下範例需將來源路徑換成本機已有的資料夾。

```json
[
  {
    "id": "notes",
    "enabled": false,
    "device": "laptop",
    "local_dir": "/Users/me/notes",
    "excludes": ["*.tmp"],
    "kib_per_sec": 8192,
    "concurrency": 2,
    "scan_interval_secs": 0
  }
]
```

## 建置

在工作區根目錄使用 Rust stable、CMake 和平台原生編譯工具。日常驗證使用 debug。Linux 可執行下列檢查。後兩項需先安裝對應的 Rust 目標及交叉編譯工具，型別檢查不會執行目標平台測試。

```sh
cargo test --locked -p rc-ident -p rc-proto -p rc-stream
cargo test --locked -p rc-mobile -p rc-viewer --lib
cargo check --locked -p remote-control --no-default-features
cargo test --locked -p remote-control --no-default-features
cargo test --locked -p rc-proto --test crate_dag
cargo check --locked -p remote-control --tests --target x86_64-pc-windows-gnu
cargo check --locked -p remote-control --tests --target aarch64-apple-darwin
```

在 Windows 或 macOS 原生環境中，可用下列命令執行桌面回歸測試。另請以兩台實機核對多螢幕切換與游標復原、輸入法、拖放重名檔案、SSH 半關閉及中斷後重連。先用測試資料夾驗證同步不會傳播刪除。結束最後一個活動後檢查托盤是否回到待機。

```sh
# Windows
cargo test --locked -p remote-control --bin remote-control -- \
  release:: update::tests rcy:: term::protocol term::wsl term::kvm files::sync files::browser privacy::tests vdisplay::tests \
  privacy::watchdog_tests term::client::tests term_proc::tests::win32_command_line \
  term_proc::tests::checked_output clipsync::tests keys::tests clipboard::tests \
  window::input::tests::decode_vk_packet window::proc::ime_result window::displays::tests::vdisplay_memory \
  sessions::desktop_drop node::hosting::kvm_requires node::request::generation_snapshot quality::tests view::control::tests::monitor_dpi

# macOS ARM64
cargo test --locked -p remote-control --bin remote-control -- \
  release:: update::tests rcy:: term::protocol term::wsl term::kvm files::sync files::browser \
  term::client::tests clipsync::tests keys::tests clipboard::tests window::dpi_tests inject::tests::terminal_interrupt \
  sessions::desktop_drop node::hosting::kvm_requires node::request::generation_snapshot quality::tests view::control::tests::monitor_dpi
```

| 平台 | 指令與產物 |
| --- | --- |
| Windows | 安裝 Visual Studio C++ 與 Windows SDK，使用 MSVC 工具鏈執行 `cargo build --locked -p remote-control`，產物 target/debug/remote-control.exe |
| macOS | 安裝 Xcode 工具，執行 `cargo build --locked -p remote-control`，再執行 `RC_SIGN_MODE=debug RC_SIGN_IDENTITY=- bash apps/remote-control/macos/make-app.sh target/debug/remote-control target/macos`，產物 target/macos/Remote Control.app |
| Android | 準備 JDK、SDK、NDK、Gradle、cargo-ndk 與 aarch64-linux-android。執行 `cargo ndk -t arm64-v8a -P 29 -o apps/rc-android/app/src/main/jniLibs build --locked -p rc-android`，再執行 `gradle --no-daemon -p apps/rc-android :app:assembleDebug`，APK 在 apps/rc-android/app/build/outputs/apk/debug |
| Relay | `docker build -f apps/rc-relay/Dockerfile -t rc-relay .`。依 apps/rc-relay/README.md 和 apps/rc-relay/deploy/docker-compose.yml 配置網路及持久儲存 |
| Linux 無頭版 | `cargo build --locked -p remote-control --no-default-features`，提供 SSH 用戶端 CLI |

[rcY CI](../.github/workflows/rcy-ci.yml) 在 PR 和推送到 `main` 時自動執行 Linux、Windows 及 macOS 回歸。手動執行預設只檢查 Linux。選 `target=all`、`profile=debug` 可同時測試 Android，並上傳三個調試產物。桌面 CLI 均執行 `--version`、`sync --help`、`kvm --help`、`rcy-config --help`、`wsl-tunnel --help` 和 `wsl-ssh-config laptop`。

### 發行與更新來源

[Release](../.github/workflows/release.yml) 的 `auto` 在一般版本標籤或留空標籤時選擇 `rcy`，涵蓋 Windows、macOS ARM64 和 Android。另可選 `pc`、`macos`、`android`、`linux`、`ios` 或 `all`。標籤留空只建置。版本取自工作區 `Cargo.toml` 並核對 `CHANGELOG.md`。

- Android 沿用 `com.rc.android`，無法與相同套件名稱的版本並存。不同簽章無法直接覆蓋安裝。發行需要 `ANDROID_KEYSTORE_B64`、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS` 和 `ANDROID_KEY_PASSWORD`，並核對簽章憑證指紋。金鑰與密碼應離線分開備份，切勿提交至倉庫。
- 桌面目前從 [rcY Releases](https://github.com/YChen0317/rcY/releases) 手動下載。Windows 未配置 `UPDATE_PUBLIC_KEY_HEX` 時不會檢查自動更新。將來啟用時需配對保管 Ed25519 私鑰 `UPDATE_SIGNING_KEY`，並先測試簽章、篡改及降版拒絕。Windows 和 Android 共用 `latest.json`，沒有 macOS 或 Linux 專用清單。Windows 套件未做 Authenticode 簽章，macOS 採臨時簽章。
- [中繼映像](../.github/workflows/rc-relay-docker.yml) 發布到 `ghcr.io/ychen0317/rc-relay`。Windows 和 Android 選用的 EasyTier 外掛仍由 [上游外掛倉庫](https://github.com/Peteroooooooo/rc-easytier-plugin) 與其 CNB 鏡像提供。

## 上游同步評估與實機驗收

以 `926b9ca6` 為共同基線，對照 [上游 38445e0b](https://github.com/Peteroooooooo/remote-control/commit/38445e0bfbbf5521e1462f340bf307ea0fe8c224)（工作區版本 1.5.0）。上游獨有 108 個提交，涉及 596 個檔案。`git merge-tree --write-tree --name-only` 在發行準備提交 `a5260e2b` 報告 12 個衝突檔案，在本輪程式碼 `125b88f7` 報告 28 個。這項試算沒有修改工作樹或合入上游。

| 範圍 | 衝突數 | 合入前的檢查 |
| --- | ---: | --- |
| 工作區、發行與說明 | 7 | `Cargo.toml`、`Cargo.lock`、`release.yml`、變更記錄、兩份 README 和 `docs/ios.html`。核對新增套件、版本、簽章與 fork 下載來源 |
| 主機、節點、大廳、CLI 與更新 | 7 | `host.rs`、`node/hosting.rs`、`lobby/{backend,mod}.rs`、`main.rs`、`term/mod.rs`、`update.rs`。重測權限撤銷、工作階段接管和跨程序快照 |
| macOS | 6 | `mac/{clipboard,inject,lobby_tray,session_menu,viewer,window}.rs`。整合跨螢幕按鍵狀態、選單與延遲貼上 |
| 檢視器與剪貼簿 | 8 | `clipfiles.rs`、`clipsync.rs`、`quality.rs`、`view/{connection,control,mod}.rs`、`window/input.rs`、`crates/rc-viewer/src/session.rs`。檢查移動端握手和顯示記憶 |

1. 先以兩台實機驗證這一版。Windows 需覆蓋服務模式未登入、鎖定與 UAC 桌面、驅動失聯、程序異常退出及本機輸入恢復。以備用機測試鎖定失敗。連入手機桌面時確認獨立 KVM 暫停，離線後再恢復。
2. 驗證跨螢幕游標、右 Shift、Caps Lock、Shift 組合鍵、表情與語音輸入、RTF 優先級和中斷 Finder 貼上。確認物理螢幕縮放還原、Android 重連與虛擬螢幕部分還原。
3. 用測試資料檢查拖放權限、同名檔案、傳輸取消、監看溢出和斷線重試。驗證 WSL SSH 半關閉、停用和空閒回收，確認未建立成功的連線不會啟動回收。
4. 另開整合分支，固定上游提交。先核對工作區依賴和 `vendor/` 修改，再整合傳輸、桌面生命週期及平台介面，最後套回 fork 發行設定。即使 `term/client.rs`、`term/host.rs`、`privacy/` 與 `rc-proto` 沒有文字衝突，也要對照舊版 READY 和權限語意。逐批執行回歸，完整 CI 與上述實機驗收通過後再考慮合入。

### 後續選配項目

- macOS 本機中文輸入法需要接入 `NSTextInputClient`，區分組字、候選位置、提交與快捷鍵。系統鍵擷取還需要處理輔助使用權限、焦點和可靠的本機退出手勢。本版保留現有輸入路徑。
- 同步 v1 保留 1.5 GiB 上限。若需要更大的檔案，另行協商 v2 二進位區塊雜湊幀及數量上限。刪除同步需先設計回收站、保留期限與復原操作。重新命名、空目錄、自訂目的地、雙向衝突處理和 Linux 端另行測試。瀏覽器目前不提供遠端刪除或重新命名。

## 檔案清單

下表的 `crates/`、`.github/` 和 `docs/` 路徑相對於儲存庫根目錄，其餘路徑相對於 `apps/remote-control/src/`。

| 檔案 | 變更 |
| --- | --- |
| update.rs、.github/workflows/rcy-ci.yml | 自動更新保護、日常檢查和按需建置 |
| crates/rc-proto/src/lib.rs、crates/rc-proto/src/extensions.rs | 匯出擴充通道編號和版本確認值 |
| main.rs、rcy.rs | CLI、標準輸出隔離、設定、啟動、拖放和剪貼簿輔助 |
| rcy/manager.rs、rcy/scenes.rs | 工作啟停、熱載入、本機 IPC 與跨程序狀態 |
| node/hosting.rs、node/request.rs | KVM 專屬准入、桌面優先權、狀態快照及檔案瀏覽請求 |
| crates/rc-viewer/src/display_memory.rs、crates/rc-viewer/src/session.rs | 跨平台顯示規格及行動端握手 |
| crates/rc-mobile/src/engine.rs、crates/rc-mobile/src/store.rs、crates/rc-android/src/lib.rs | Android 顯示記憶和密度 |
| term/mod.rs、term/protocol.rs | 新模組與 OPEN 編解碼 |
| term/client.rs、term/host.rs | 池化 OPEN、READY 驗證、服務分派和活動紀錄 |
| term/wsl.rs | SSH 轉送、啟動和閒置回收 |
| term/kvm/mod.rs、term/kvm/daemon.rs、term/kvm/network.rs、term/kvm/windows.rs、term/kvm/mac.rs | 選路、退避重連、游標守衛、輸入交接、Win32 掛鉤與 CGEventTap |
| wlan.rs、mac/wlan.rs | 系統 SSID 查詢 |
| clipboard.rs、mac/clipboard.rs、clipsync.rs | 平台 RTF、摘要、傳輸上限與工作清理 |
| files/sync.rs、files/sync_config.rs、files/sync_index.rs | 分塊同步、工作面板與本機索引 |
| files/mod.rs、files/browser.rs | 按需列出目錄和防覆寫傳輸 |
| lobby/mod.rs、lobby/backend.rs、lobby/ui/settings.rs、lobby/ui/rcy_panel.rs | 大廳自動啟動、裝置選擇和設定 |
| lobby/tray.rs、mac/lobby_tray.rs | Windows 托盤與 macOS 選單列活動狀態 |
| privacy/mod.rs、vdisplay/manager.rs、quality.rs、view/control.rs | 顯示復原和裝置偏好 |
| view/session.rs、window/mod.rs | 拖放目的裝置 |
| window/input.rs、window/proc.rs、mac/viewer.rs | 系統鍵、快捷鍵映射與原生拖放 |
| docs/RCY_MOD_GUIDE.md | 本指南 |
