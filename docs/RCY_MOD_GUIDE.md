# rcY 開發與使用指南

本分支以 [Peteroooooooo/remote-control](https://github.com/Peteroooooooo/remote-control) 的 AGPL-3.0 程式為基礎。以下為 YChen0317/rcY 在 926b9ca 之後的修改。保留原授權、套件、執行檔及 Gradle 目錄。發行流程與下載來源以本倉庫為準。

**先完成配對。建議兩端都使用新版 rcY 以啟用全部功能。** 上游發行包不含本分支的擴充功能。rcY 預設停用上游自動更新，桌面端在設定本分支的簽章公鑰前不會請求更新清單。首次測試 KVM 或隱私屏時，請保留可操作的本機鍵鼠與實體螢幕。

| 想做的事 | 從哪裡開始 |
| --- | --- |
| 兩台電腦共用鍵鼠 | 兩端啟用 [鍵鼠共享 KVM](#鍵鼠共享-kvm)，在控制端設定穿越邊緣 |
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
| 7 · KvmInput | 鍵鼠共享 KVM | `v2/rcy/kvm/1/windows` 或 `v2/rcy/kvm/1/macos`。未宣告平台的舊用戶端仍收到 `v2/rcy/kvm/1` |
| 8 · FileSync | 單向同步及收件目錄查詢 | `v2/rcy/file-sync/1` |
| 11 · FileBrowse | 按需查詢一層目錄與檔案操作 | `v2/rcy/file-browse/1`，明確協商後可用 `v2/rcy/file-browse/2` |

### 與舊版及手機互通

- WSL SSH、KVM、同步、檔案瀏覽和一般 `FLAG_SAFE_FILE` 串流逐條檢查配對、免確認和鎖屏策略。它們不佔桌面或一般終端名額，不啟動視訊管線，也不顯示控屏浮條。撤權、降級或節點停止會關閉相關連線。人工批准拖放的限制見下文。若使用舊主機，仍適用該版的准入與連線保留時間。
- 新 KVM 控制端在 `OPEN.cwd` 傳送 `rcy/kvm-bounds/1` 或自動連線的 `rcy/kvm-bounds/1/auto`。保留原來的 `OPEN.text` 和 `READY`。主機只向明確宣告的控制端傳送桌面尺寸。任一端未支援時仍用原有的歸一化位移。
- 檔案瀏覽先用 v1 的可選 `extended`、`drives`、`next` 欄位探測。進階操作使用 `OPEN.cwd = "rcy/file-browse/2"`，必須收到完整 v2 READY 才回傳 DATA 內的 JSON 請求。舊主機仍能列目錄、上下載，無法使用的新操作會提示版本限制。
- 手機沿用桌面握手。測試以共同基線 `926b9ca6` 的固定資料檢查 `rc/desktop/3` 和 `rc/files/1`，涵蓋唯讀連線、文字、檔案和續傳。實際測試上游 Android 時，請記錄 APK 的版本及來源，分別核對配對、畫面、聲音、觸控及檔案傳輸。能連線不代表可以覆蓋安裝。

### 升級與回退

1. 本次候選版為 `1.4.0-rc.1`。從 [rcY Releases](https://github.com/YChen0317/rcY/releases) 找到相應的 Pre-release 及其 `SHA256SUMS`。Windows 可執行 `Get-FileHash .\remote-control.exe -Algorithm SHA256`，macOS 可執行 `shasum -a 256 remote-control-macos-arm64.zip`，逐一核對摘要。保留前一版安裝包，安排可在主機旁操作的時段，避免遠端操作時中斷唯一的連線。
2. 先停止監看、關閉接收和隱私屏，確認本機畫面及鍵鼠已復原。離開大廳，停止相關 CLI 和服務，再備份目前使用的設定檔、同步索引和收件目錄。保留 `settings.txt`、`rcy.json`、`rcy-sync.json`、`rcy-sync-index-*.json` 和 `vdisplay-view.txt`。裝置身分及配對資料（`device.key`、`devices.txt`）須妥善保管，切勿公開或複製到其他電腦。
3. 兩端都換成相同版本的 rcY，請先從托盤退出舊版大廳，再啟動新版。服務模式下若顯示版本落後，點選「更新背景服務」並完成系統授權，無須先解除安裝。更新會中斷現有連線。若路徑有變，請核對執行檔與金鑰路徑。先以測試資料確認配對與收件目錄，再開啟接收並逐項選擇「啟動監聽」。舊工作只有 `enabled: true` 時會暫停。
4. 需要回退時再次停止相關程式及服務，使用舊版安裝包與升級前的對應設定、索引。新版能讀取舊版的網路規則。舊版可能拒絕 `trusted_ssids`、`trusted_gateway_macs`、`resume_on_startup`、`sync_receive_revision`、`wsl_host_revision`、`wsl_target_revision` 等未知欄位。另從備份還原被覆寫的檔案。恢復配對記錄前，先核對其間有沒有已撤銷的裝置，避免恢復舊權限。Android 的簽章與版本限制見[發行與更新來源](#發行與更新來源)。

## 設定

在大廳主畫面、Windows 托盤和 macOS 選單列可查看遠端桌面、鍵鼠共享 KVM、WSL SSH 傳輸、資料夾同步等同時進行的活動。僅開啟 WSL 監聽時，位址在選單詳情中顯示，開始轉送才算活動。最後一項結束後，節點連上中繼才會顯示線上待機，節點或中繼不可用時顯示離線。舊版節點未報告中繼狀態時，也可由活躍對端判斷連線。KVM 等候網路、重連或因桌面連線而暫停時，可在 KVM 外掛中檢查原因。

在大廳的 **外掛（Plugins）** 頁展開「鍵鼠共享 KVM」、「遠端 SSH」或「遠端檔案與同步」，選擇已配對的目標，按 **儲存設定**。每個外掛分開儲存。桌面快捷鍵與剪貼簿選項仍在「設定」。[外掛原始碼與維護方式](../plugins/README.md)。大廳和托盤可即時啟停 KVM 或 WSL 監聽。更換目標或監聽位址會結束舊的工作及其 SSH 連線。只對信任的裝置開啟免確認控制。以下範例使用配對名稱 `laptop`，設定中的自動啟動目標則需完整 ID。

`rcy.json` 與目前金鑰的 `settings.txt` 同目錄。預設路徑為 Windows 的 `%APPDATA%\remote-control` 或 macOS 的 `~/Library/Application Support/remote-control`。服務模式需核對服務使用的目錄。場景管理器監看設定目錄，以 200 毫秒合併 `rcy.json`、`rcy-sync.json` 的變更，也接受顯式重新載入。監看初始化失敗時每 30 秒檢查一次。大廳編輯器會在背景檢查檔案修改時間和大小，儲存時只更新已編輯的欄位。設定檔會拒絕未知欄位。

`sync_receive_revision`、`wsl_host_revision` 和 `wsl_target_revision` 是程式維護的修訂號。請在大廳變更同步接收及 WSL 設定，避免直接覆蓋修訂號。WSL 設定也可使用 `rcy-config`。

服務、大廳與獨立 CLI 透過本機節點交換活動及桌面對端。預設設定檔每秒更新執行中的跨程序工作，程序異常結束後記錄約 6 秒到期。自訂金鑰使用所屬節點和程序內狀態，避免資料混入預設設定檔。狀態報告不授予控制或檔案存取權。

以下為預設設定。請只開啟需要的權限。空白的自動啟動欄位表示停用。

```json
{
  "kvm_enabled": false,
  "kvm_edge": "Right",
  "kvm_rtt_ms": 3.0,
  "trusted_ssids": [],
  "trusted_gateway_macs": [],
  "kvm_auto_peer": "",
  "wsl_ssh_enabled": false,
  "wsl_distro": "Ubuntu",
  "wsl_ssh_port": 2223,
  "wsl_idle_shutdown_secs": 900,
  "wsl_dedicated": false,
  "wsl_tunnel_peer": "",
  "wsl_tunnel_enabled": true,
  "wsl_listen": "127.0.0.1:2222",
  "clipboard_mib": 64,
  "smart_mac_keys": false,
  "smart_windows_keys": false,
  "capture_system_keys": true,
  "drop_target_dir": "Downloads",
  "drop_copy_remote_path": false,
  "match_display": false,
  "mac_local_ime": false,
  "sync_root_dir": "",
  "sync_receive": false
}
```

### 鍵鼠共享 KVM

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
- 在本機按住滑鼠按鍵拖曳時，移到邊緣或按切換熱鍵都不會進入遠端。請先放開所有本機滑鼠按鍵（含側鍵），再移向邊緣或重按熱鍵。
- 兩端交接時非同步釋放修飾鍵。離開或中斷時由游標守衛復原。

`kvm detect` 顯示目前可取得的 SSID 及閘道 MAC。`kvm status` 顯示設定與節點回報的階段、RTT、直連 IP、符合的網路識別和暫停原因。若沒有相容的本機節點，CLI 會明確提示無法取得執行狀態。

`rcy-config` 可修改單一欄位。請把範例網路名稱和 MAC 換成探測值。重複指定同一選項可建立清單，`--clear-ssids`、`--clear-gateways` 可清空。自動啟動另用 `--kvm-auto-peer` 或 `--wsl-tunnel-peer` 指定完整裝置 ID。

```sh
remote-control rcy-config --ssid "Office Wi-Fi" --gateway-mac 02:11:22:33:44:55 --kvm-rtt-ms 3
remote-control rcy-config --wsl-listen 127.0.0.1:2222 --wsl-tunnel-enabled true
```

KVM 只向可直連的 LAN 位址撥號。兩端會檢查對端路由所屬的實體網卡和子網路，排除 VPN、EasyTier 和 TUN。IPv4 支援私有位址、鏈路本地位址與共用位址空間 `100.64.0.0/10`。IPv6 需同一網段且前綴長度至少 64。Wi-Fi 必須在同一張網卡上符合所有已填白名單。若同時填寫 SSID 和閘道 MAC，沒有 SSID 的實體有線網卡可憑符合的閘道 MAC 通過。只有 SSID 時不能用有線網路繞過；無法讀取名稱的 Wi-Fi 也不能視為有線。閘道 MAC 來自系統鄰居快取。macOS 如無法讀取 SSID，請檢查定位服務及啟動程式的權限。

預設進入門檻為 3 ms。啟用後連續 4 次採樣達到門檻，或單次超過兩倍門檻，會退回待機。網路探測逾時暫停輸入並重試。移動事件先合併，再與按鍵及點擊循序走可靠串流。

新版雙方互設自動連線時由配對 EndpointId 較小的一方控制，診斷會列出仲裁原因。若未宣告自動連線能力的舊版主動連入，新版會優先接受該連線，暫停向同一裝置的自動撥號，斷開後恢復。A、B 任一方正被其他裝置控制，或 A、B 正在彼此遠端桌面時，KVM 會暫停並釋放按鍵。A 主控無關的 C 時仍保留 A、B 間的鍵鼠與剪貼簿。舊版跨程序狀態沒有方向時會保守暫停。桌面結束後重新判斷條件。暫時斷線後退避重連，最長間隔 30 秒。明確拒絕或撤銷權限後停止重試。

主機和控制端會重新取得變更後的多螢幕範圍。使用新版尺寸資訊時，位移依目標桌面寬高換算。Windows 若有遊戲、RDP 或 VM 暫時限制游標，本次穿越會略過；解除限制後可再試。macOS 請在「隱私權與安全性」授予輔助使用及輸入監控權。在打包的 app 中探測 Wi-Fi 可觸發定位授權。開啟「安全鍵盤輸入」時請依診斷提示解除後再試。

### Windows 主機和 WSL SSH

在 Windows 被控端上，只對信任的已配對控制端開啟「連入免確認」，並在「遠端 SSH」允許 WSL SSH 連線。免確認未開啟、桌面鎖定與 WSL SSH 未啟用有不同的錯誤提示。若舊版被控端只回傳鎖屏錯誤，請一併升級其背景服務。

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

可從主機 CLI 設定發行版、連接埠與回收策略。以下指令保留專用模式關閉。

```sh
remote-control rcy-config --wsl-ssh-enabled true --wsl-distro Ubuntu --wsl-ssh-port 2223 --wsl-dedicated false --wsl-idle-shutdown-secs 900
```

在 Windows 主機開啟 `wsl_ssh_enabled`，確認發行版名稱和連接埠一致。Windows 的 2223 埠需留給該 WSL 服務。主機先連回環位址，只有收到拒絕才用 `wsl.exe` 啟動 sshd，每 200 毫秒重試，整個啟動流程上限 35 秒。服務模式需由 WSL 擁有者登入主控台。SSH 仍會驗證主機指紋與金鑰。

在 Windows 裝置選單按 **Copy WSL SSH config**，或執行 `remote-control wsl-ssh-config laptop` 產生帶有執行檔路徑的設定。將設定放入用戶端的 `~/.ssh/config`，供 OpenSSH 或 VS Code Remote-SSH 使用。若執行檔已在 PATH 中，也可以使用下列範例。

```sshconfig
Host rcy-wsl
    HostName rcy-wsl
    User your_linux_user
    ProxyCommand remote-control wsl-proxy laptop
    StrictHostKeyChecking ask
```

沒有 ProxyCommand 的程式可使用本機轉送。另一個終端連到 127.0.0.1 的 2222 埠。

```sh
remote-control wsl-tunnel laptop -L 127.0.0.1:2222
ssh -p 2222 your_linux_user@127.0.0.1
```

`-L` 與 `--listen` 等效。省略時使用 `wsl_listen`，只允許回環位址與非零連接埠。大廳可用 `wsl_tunnel_enabled` 啟停已選目標。若沒有本機節點，WSL 命令可用預設設定檔既有的 `devices.txt` 和 `device.key` 連至已配對的電腦。明確拒絕時不會繞過節點。每個 SSH 用戶端各自開啟串流並驗證版本。大廳綁定失敗時會顯示原因並以 1–30 秒退避重試，可按「立即重試」。主機最多允許 16 條並發 SSH 串流，超限回傳 ERROR。同一監聽器可重用連線，關閉單一串流不會中斷其他工作階段。

- **直連**的 `OPEN.text` 為空。`READY` 後立即雙向轉送原始 SSH 位元組，允許伺服器先送出識別字串。
- **透過大廳連線池**時，請求帶有 `OPEN.text = "rcy/wsl-frames/1"`。主機只在收到這個標記時，才於 `READY` 前回報分幀能力，用戶端確認版本後送出空的 `DATA`。主機等待確認最多 30 秒。逾時、提早結束或格式錯誤會關閉該串流，絕不在同一串流切換成原始 SSH。

舊主機若回覆相容的 `READY` 卻沒有宣告能力，用戶端會在讀取標準輸入前改用新的直連。為避免舊版主機仍用三秒探測，請同步升級兩端。

轉送期間每秒核對主機授權與目標。透過大廳或 CLI 停用 WSL SSH、變更目標發行版或連接埠，會中止舊連線。只改專用模式或閒置時間會取消先前的回收安排，既有 SSH 仍可使用。

**閒置終止會停止發行版內所有工作。** 只適合專用發行版，請勿用於平時開發或執行背景服務的環境。預設 `wsl_dedicated` 為 `false`，`wsl_idle_shutdown_secs` 預設 900 秒，設 0 可停用。

- 啟用後，只有 rcY 確認發行版已註冊且原本停止、由 rcY 冷啟動並成功建立轉送，才會在最後一條連線結束後開始計時。若連線前發行版已在執行，即使當時 sshd 沒有監聽，也不會因此取得終止權。
- 到期時會核對發行版執行個體、SSH 設定、回收策略及工作階段。服務模式還要核對同一次主控台登入。程式以 `ps` 檢查互動式終端及背景程序。若看到使用者工作、無法辨識的程序或無法確認閒置，會跳過終止。單次探測限時 5 秒，終止限時 15 秒。
- 檢查與終止之間仍可能出現新工作。請先用可捨棄的發行版測試，確認平時使用的發行版及背景工作不受影響。即使成功終止，其他 WSL 發行版及 Docker 仍可能占用記憶體。

### 桌面輸入、剪貼簿與顯示

- **macOS 檢視器與 KVM** 共用 `smart_mac_keys`。向非 Mac 主機傳送 ⌘ 與 A/C/F/L/N/O/P/R/S/T/V/W/X/Y/Z 的組合鍵時改用 Ctrl，可加 Shift。單按 ⌘ 仍代表 Win。可在會話選單切換。⌘C 在遠端終端可能中斷程式。
- **Windows 控制 Mac** 時，一般 Ctrl 快捷鍵沿用 Command。Mac 主機可在設定開啟 `smart_windows_keys`。識別到 Windows 控制端且前景為 Terminal、iTerm2、Ghostty、Alacritty、kitty、WezTerm、Warp、Warp Preview、Hyper、Tabby、Termius 或 Rio 時，Ctrl+C 會保留 Control+C。主機端修改設定後不必重連。未識別的終端及編輯器內嵌終端仍用既有映射。
- **macOS 本機輸入法** 預設關閉。設定或會話選單中啟用 `mac_local_ime` 後，本機組字、選字，提交的文字才以既有 `TextInput` 傳送。關閉則用實體按鍵。獲授權並聚焦時可透過 `capture_system_keys` 擷取 ⌘Tab、⌘Space。失焦會釋放鍵盤，⌃⌘Esc 在本機解除擷取。
- **Windows 檢視器** 預設擷取系統快捷鍵。在工具列關閉 `capture_system_keys` 後，本機輸入法、表情面板和語音輸入可提交文字。失焦時清理按鍵和輸入法狀態。
- **剪貼簿** 支援文字、RTF、HTML、PNG 與檔案清單。桌面與 KVM 共用 `ClipOffer` 序號 0 宣告能力，格式 4 表示 RTF，5 表示 RTF 與 HTML。新版傳送 UTF-8 純文字長度、純文字和 HTML 片段，兩種表示一起計入 SHA-256 和大小限制。未宣告格式 5 的舊版或手機僅收到 HTML 的純文字版本。Windows 讀圖先試 PNG 再試 DIBV5、DIB。富文字優先於預覽圖，只有網址、圖片檔名或沒有富文字時有圖就先用圖。`clipboard_mib` 預設 64 MiB，可設 1–256 MiB，文字上限仍為 16 MiB。
- **複製檔案** 時，Windows 和 Mac 的傳送端與接收端會各自檢查清單大小及整批檔案的內容總量。檔案在複製後變更大小，延遲讀取可能失敗，請重新複製。大檔建議用拖放或檔案傳輸。Finder 另有每批 1 GiB 暫存限制，連續 60 秒沒有收到資料或連線結束時取消。已交給 Finder 的檔案延後清理。
- **同時連線多台電腦** 時，Windows 和 Mac 的遠端寫入會帶上本機剪貼簿標記，讓其他 rcY 監聽器略過。例如 A 與 B 共用 KVM，A 同時控制 C，從 C 同步到 A 的內容不應再自動傳給 B。第三方剪貼簿管理器若移除標記後重寫內容，rcY 可能視為本機新複製。傳送敏感資料前請關閉不需要的同步。
- **顯示記憶** 依設定檔和對端裝置儲存。Windows 或 Mac 啟用 `match_display` 後，首次可寫連線會為虛擬螢幕填入本機解析度、刷新率和縮放。實體螢幕保留原解析度和刷新率，只會要求主機支援的最接近縮放，收到主機確認後才保存。沿用主機的閒置還原流程。既有設定優先，唯讀連線不發出還原要求。
- **Android** 建立虛擬螢幕時依裝置密度選擇縮放。可勾選下次連至此主機時還原虛擬螢幕，最多四個。桌面和 Android 記住虛擬螢幕後，主機確認的手動 DPI 會一併更新對應槽位，無須另開「記住縮放」。macOS 視窗移至其他螢幕時刷新本機螢幕參數，超過 3840×2160 時等比縮放並取偶數。若 Windows 主機僅還原部分螢幕，未成功的規格仍留在裝置偏好中。
- **Windows 實體隱私模式** 會在金鑰旁建立 `rcy-physical-active`。獨立看門狗繼承主機權杖，服務模式使用 SYSTEM。父程序異常退出或啟動時發現遺留標記，程式先核對會話和登入時間。若仍是同一次登入，會先嘗試鎖定 Windows，再重試恢復實體輸出。舊標記若缺少登入資訊，不會猜測要鎖定哪個使用者。每次啟用都會寫入新的識別碼，避免舊看門狗干擾新會話。確認實體輸出恢復後才刪除標記。

**恢復顯示不代表鎖屏成功。** 驅動連續三次保活失敗或斷線鎖定重試耗盡時，程式會嘗試解除本機輸入攔截並恢復顯示。若無法確認鎖定，本機可能出現未鎖定的桌面。首次測試請有人在場。異常復原時可查看金鑰旁 `rcy-privacy-recovery.txt` 中各自的 `lock` 和 `display` 結果。未能確認鎖定時會嘗試寫入 `rcy-privacy-lock-warning`。大廳偵測到這個檔案時會顯示「隱私屏安全警告」。請先在主機旁確認桌面安全，再按「我已知曉」。

### 拖放與按需瀏覽

將檔案或資料夾拖進可控制的檢視器，每批最多 128 項，依序上傳並顯示項目進度和結果。Windows 的上傳提示會持續到任務結束，macOS 在全螢幕中也會顯示視窗內提示。`drop_target_dir` 只接受 `Downloads`（預設）或 `Desktop`。同名項目自動編號。啟用 `drop_copy_remote_path` 會將主機回報的原生絕對路徑逐行複製到本機剪貼簿，這次寫入不會同步回主機。

人工批准只允許同一裝置透過目前可控制的主桌面向上述目錄進行防覆寫拖放。主桌面斷線或被替換時會中止受該桌面授權的傳輸。新版大廳按裝置和用途分開建立拖放、背景工作（含 WSL SSH）與一般終端連線，避免結束拖放時連帶關閉 SSH。建議兩端同時升級。若撤銷裝置權限，該裝置的背景工作也會結束。唯讀、獨立視窗與受限工作階段本身均不授予拖放權限。列目錄、任意路徑上傳、下載和終端仍須各自通過准入。傳輸沿用 `Get`／`Put` 與 `FLAG_SAFE_FILE`，需對端確認 `COPY_READY`。一般 CLI `cp` 行為維持原樣。

在大廳裝置選單、Windows 工具列或 macOS 會話選單選「瀏覽遠端檔案」。大廳會為目標裝置開啟獨立的檔案視窗。連線中可直接關閉，逾時後可重試。可從主目錄、Desktop、Downloads、Documents 開始，用麵包屑或路徑欄切換目錄。Windows 主機可切換本機邏輯磁碟機，路徑欄接受 `D:\Work`。檔名即時過濾，可搜尋整個目前目錄並繼續載入，每頁最多 512 項，目錄優先且檔名不分大小寫自然排序。Windows 支援 OneDrive 雲端檔案標籤和位於使用者目錄內的 Desktop、Documents 重新導向；拒絕符號連結、目錄聯接及未知重解析點。讀取雲端檔案可能觸發下載。

**重新命名與刪除都需再次確認**。刪除直接移除單一檔案或空資料夾，不進回收筒，不遞迴，不允許刪除磁碟根目錄或主目錄。請先用可丟棄的測試資料驗證。新建資料夾可按 Enter，重名會報錯。批次傳輸會先統計大小，舊主機不支援資料夾大小查詢時保留原有下載能力。可依名稱、大小或修改時間排序、建立資料夾、上傳或下載檔案和資料夾，亦可拖入面板上傳。上傳後自動刷新。下載使用 `file_save_dir`，取消時已完成的檔案會保留。傳送時略過連結及特殊檔案。

### 單向資料夾同步

**同步會取代目的端同路徑檔案。** 先在接收端開啟 `sync_receive`。所有獲授權的同步端預設共用 `Downloads/RemoteControl/Sync`。接收端可在 **外掛 → 遠端檔案與同步** 指定絕對路徑（`sync_root_dir`）並儲存，留空沿用原位置。子目錄預設取來源資料夾的最後一段名稱，也可用 `remote_subdir` 指定以斜線分隔的相對路徑。同一裝置的各項工作不可使用相同的目的地或互為上下層的子目錄。例如 `work` 和 `work/notes` 會衝突，`work` 和 `work-old` 則可並用。啟動傳輸前，程式還會以配對裝置 ID 核對同一程序中正在執行的工作，避免裝置別名造成重複寫入。同步不傳播刪除、不合併衝突，也不傳送空目錄或符號連結。來源不得與收件目錄重疊。可用檔案瀏覽器查看收件目錄。

**多台傳送端請分配不同的子目錄。** 同一接收程序會拒絕同時寫入相同檔案，但先後傳送仍會覆蓋。如果兩台電腦都同步 `notes`，可分別指定 `laptop/notes` 和 `desktop/notes`。

```sh
remote-control sync laptop ./notes ./papers --exclude '*.tmp' --max-files 5000 --kib-per-sec 4096
remote-control sync laptop ./notes --verify
remote-control sync laptop ./notes --watch --concurrency 2 --scan-interval-secs 0 --max-file-mib 1024
remote-control sync laptop ./work/notes --remote-subdir projects/notes --include-hidden --exclude .env
```

| 選項 | 預設與行為 |
| --- | --- |
| `--remote-subdir`、`--include-hidden` | 自訂子目錄只適用單一來源。隱藏檔預設關閉。開啟後仍遵守忽略規則，請檢查 .env 等敏感資料。 |
| `--watch` | 預設只推送一次。啟用後由檔案系統事件觸發，以 400 毫秒合併變更路徑。遵守 `.gitignore`、`.ignore` 和 `--exclude`，掃描前剪除被排除的子樹。變更忽略規則時，重新檢查受影響的子目錄。 |
| `--verify` | 首次掃描時重算檔案雜湊並與接收端逐檔核對。搭配 `--watch` 和定時掃描時，定時掃描也會重新計算。仍會推送差異及覆寫同路徑檔案。 |
| `--scan-interval-secs` | 預設 0，停用週期掃描。監看時可指定正整數秒數重新核對本機中繼資料。 |
| `--max-file-mib`、`--max-files` | 單檔預設 1024 MiB，可設 1–1536 MiB。檔案數預設上限 10000，目錄深度上限 64。 |
| `--concurrency`、`--kib-per-sec` | 重用 QUIC 連線，預設 2 條串流，可設 1–8 條。每項工作共用預設 8192 KiB/s 的傳輸額度。 |

傳輸時以 256 KiB 分塊計算 SHA-256，只傳接收端需要的區塊。接收端在同目錄組裝暫存檔，驗證並執行 `sync_all` 後，才會嘗試原子取代。傳輸期間會重查接收設定。最後取代前，接收端在設定鎖內檢查串流是否存續、接收開關、收件目錄、設定修訂號及原檔狀態。Windows 服務還會核對主控台登入。從 rcY 關閉接收或變更收件目錄，若設定先儲存，舊傳輸就無法再提交該檔案。已完成的檔案仍會保留。

單檔失敗會記錄錯誤，其他檔案可繼續。監看模式遇到斷線、暫時性 I/O 錯誤或來源在傳輸中變更，會退避重試，最長間隔 60 秒。收到監看器溢出通知時會自動全量核對。

`SyncIndex` 依裝置、來源目錄和工作分別儲存在 `rcy-sync-index-*.json`。一般掃描在檔案長度和毫秒修改時間相同時重用區塊雜湊。收到檔案變更通知時會重新計算。若遠端檔案曾被刪除，或本機工具保留了大小和修改時間，可用 `--verify` 或大廳的「立即同步」重新比對。兩者都可能寫入接收端，建議先備份。

兩端均升級後，傳送端會在使用索引前確認接收目錄。已啟用的監看工作即使沒有本機變更，也會每 60 秒核對一次目錄識別碼。識別碼未變時不會因此掃描本機目錄。若接收端改了 `sync_root_dir`，傳送端會自動重新核對所有檔案，重用本機區塊雜湊，只傳送新目錄缺少的區塊。舊目錄內容會保留。

同步沿用 v1 `READY`。傳送端以 `END` 的 `rcy/file-sync/root/1` 標記查詢能力，接收端以 `DONE` 回傳實際接收路徑的 SHA-256 摘要，不傳送絕對路徑。之後的 `Put` 帶有可選的 `receive_root`，若目錄已變更則拒絕該次寫入並重新核對。不支援查詢的舊主機若回傳空 `DONE`，傳送端繼續使用原有清單格式。舊傳送端無法自動辨識新目錄，切換目錄後須手動重新比對。

#### 由大廳管理工作

在 **外掛 → 遠端檔案與同步 → 資料夾同步工作** 選擇已配對的電腦和本機來源，填入排除規則（每行一條）。新工作預設停止。可手動同步、開始監看、停止、編輯或移除。面板顯示配對名稱、目前檔案、總進度、速率、本地時間與最近錯誤。CLI 也會回報進度。Windows 暫時共用或鎖定衝突會重試，明確策略拒絕不重試。啟用接收和修改工作都會立即保存。

工作清單和索引位於目前設定檔旁的 `rcy-sync.json` 和 `rcy-sync-index-*.json`。移除工作時清理對應索引。結束大廳時會停止監看並保存索引。

**舊工作即使有 `enabled: true`，沒有 `resume_on_startup: true` 仍會暫停。** 請確認來源、配對裝置和收件子目錄，再按「啟動監聽」。這會將 `enabled` 和 `resume_on_startup` 都設為 `true`，之後大廳啟動才會恢復監看。「停止」會清除這兩個開關。若啟動時來源磁碟尚未連接，1 秒後重試，逐步延長至最多 60 秒。此時按「立即同步」會立即重試啟動監看。停止或移除工作會取消重試。以下範例需將來源路徑換成本機已有的資料夾。

```json
[
  {
    "id": "notes",
    "enabled": false,
    "device": "laptop",
    "local_dir": "/Users/me/notes",
    "remote_subdir": "laptop/notes",
    "include_hidden": false,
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
  release:: update::tests rcy:: term::protocol term::wsl term::kvm term::client::tests \
  files::sync files::browser files::platform clipsync::tests clipfiles::tests keys::tests clipboard::tests \
  sessions::desktop_drop node::hosting::kvm_requires node::hosting::background_ node::request::generation_snapshot \
  lobby::backend::tests::service_prompt lobby::backend::tests::queued_actions lobby::ui::settings::hotkey_save \
  lobby::ui::rcy_panel lobby::browser_bridge lobby::ui::browser node::peer:: video_tx:: video_rx:: pipeline_core:: wgc:: \
  lobby::backend::rcy_offline quality::tests view::control::tests::monitor_dpi \
  privacy::tests vdisplay::tests privacy::watchdog_tests term_proc::tests::win32_command_line \
  term_proc::tests::checked_output window::input::tests window::proc::ime_ window::notice::notice_lines \
  window::displays::tests::vdisplay_memory

# macOS ARM64
cargo test --locked -p remote-control --bin remote-control -- \
  release:: update::tests rcy:: term::protocol term::wsl term::kvm term::client::tests \
  files::sync files::browser files::platform clipsync::tests clipfiles::tests keys::tests clipboard::tests \
  sessions::desktop_drop node::hosting::kvm_requires node::hosting::background_ node::request::generation_snapshot \
  lobby::backend::tests::service_prompt lobby::backend::tests::queued_actions lobby::ui::settings::hotkey_save \
  lobby::ui::rcy_panel lobby::browser_bridge lobby::ui::browser node::peer:: video_tx:: video_rx:: pipeline_core:: wgc:: \
  lobby::backend::rcy_offline quality::tests view::control::tests::monitor_dpi \
  window::dpi_tests inject::tests::terminal_interrupt host::smart_windows_keys macviewer:: \
  lobby::ui::mac_permissions macsys::permission_links
```

| 平台 | 指令與產物 |
| --- | --- |
| Windows | 安裝 Visual Studio C++ 與 Windows SDK，使用 MSVC 工具鏈執行 `cargo build --locked -p remote-control`，產物 target/debug/remote-control.exe |
| macOS | 安裝 Xcode 工具，執行 `cargo build --locked -p remote-control`，再執行 `RC_SIGN_MODE=debug RC_SIGN_IDENTITY=- bash apps/remote-control/macos/make-app.sh target/debug/remote-control target/macos`，產物 target/macos/Remote Control.app |
| Android | 準備 JDK、SDK、NDK、Gradle、cargo-ndk 與 aarch64-linux-android。執行 `cargo ndk -t arm64-v8a -P 29 -o apps/rc-android/app/src/main/jniLibs build --locked -p rc-android`，再執行 `gradle --no-daemon -p apps/rc-android :app:assembleDebug`，APK 在 apps/rc-android/app/build/outputs/apk/debug |
| Relay | `docker build -f apps/rc-relay/Dockerfile -t rc-relay .`。依 apps/rc-relay/README.md 和 apps/rc-relay/deploy/docker-compose.yml 配置網路及持久儲存 |
| Linux 無頭版 | `cargo build --locked -p remote-control --no-default-features`，提供 SSH 用戶端 CLI |

[rcY CI](../.github/workflows/rcy-ci.yml) 在 PR 和推送到 `main` 時執行 Linux、Windows 及 macOS 回歸。改動 `apps/rc-android/`、`apps/rc-relay/`、`crates/`、`vendor/`、`.cargo/`、工作區 `Cargo.toml`、`Cargo.lock` 或 rcY CI、Release 工作流程時，PR 和分支推送也會觸發 Android。手動執行預設只檢查 Linux。選 `target=all`、`profile=debug` 可測試三端並上傳除錯版本。此流程的 Android APK 固定為 Debug，不需要發行憑證。

Windows 和 macOS 作業涵蓋 `clipfiles::tests` 及背景連線隔離。Linux 作業執行發行腳本回歸。在已安裝 Python 3、PyYAML、Bash、Git、Node.js 和 jq 的 Linux 環境，可在倉庫根目錄執行 `python3 -I .github/scripts/test-release.py`。這些測試使用樣本檔案，仍需另行驗收正式簽章與安裝包。

### 發行與更新來源

兩個工作流程手動執行時均可用 `macos_runner` 選擇 `macos-15` 或 `macos-26`。若 GitHub 提示 Apple Silicon 容量不足，可在同一提交選另一個映像重試。ARM64 測試會核對執行器架構。Android Debug 與 Release 都會從實際 APK 驗證 ARM64 原生庫的 ELF 區段是否支援 16 KiB 記憶體頁面。Release 先建置及檢查 APK，再檢查簽章設定。缺少正式憑證時 Android 作業會失敗，不上傳未簽章的 APK。

[Release](../.github/workflows/release.yml) 的 `auto` 在一般版本標籤或留空時選擇 `rcy`，預設產物為 Windows x64 EXE、macOS ARM64 ZIP 和 Android ARM64 APK。另可選 `pc`、`macos`、`android`、`linux`、`ios` 或 `all`。Intel Mac 需選 `macos` 或 `all`。發行標籤必須與工作區 `Cargo.toml` 及 `CHANGELOG.md` 相符。請先閱讀[發行驗收清單](RELEASE_CHECKLIST.md)。

手動執行時將 `tag` 留空，會在建置後彙整 `rcy-release-bundle`，核對所選平台產物，產生 `SHA256SUMS` 和說明。若含 Android，還會驗證簽章、版本碼、APK 摘要及 `latest.json`。清單中的網址依預期標籤產生，演練本身不會建立標籤或發布 GitHub Release。

- Android 發行包沿用 `com.rc.android`，不同簽章無法直接覆蓋安裝。解除安裝會清除應用資料。並行測試可用 `com.rc.android.debug`。含 Android 的發行與演練都需要 `ANDROID_KEYSTORE_B64`、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS` 和 `ANDROID_KEY_PASSWORD`，並核對簽章憑證指紋。金鑰與密碼應離線分開備份，切勿提交至倉庫。
- Android 應用內更新讀取最新穩定版的 `latest.json`，要求簽章一致且版本碼遞增。候選版須手動下載。`1.4.0-rc.1` 對應 `100400001`，`1.4.0` 對應 `100400099`。若已分發同一簽章的 `1.4.0`，請改用更高版本，例如 `1.4.1-rc.1`（`100400101`），並同步調整工作區、鎖定檔和變更記錄。
- 桌面目前從 [rcY Releases](https://github.com/YChen0317/rcY/releases) 手動下載。Windows 未配置 `UPDATE_PUBLIC_KEY_HEX` 時不會檢查自動更新。將來啟用時需配對保管 Ed25519 私鑰 `UPDATE_SIGNING_KEY`，並先測試簽章、篡改及降版拒絕。`latest.json` 可同時包含 Android 和 Windows 的更新資料。未設定桌面簽章私鑰時會省略 Windows 資料。macOS、Linux 不讀取此清單。Windows 套件未做 Authenticode 簽章，macOS 採臨時簽章。
- [中繼映像](../.github/workflows/rc-relay-docker.yml) 使用獨立的 `relay-v<工作區版本>` 標籤，發布到 `ghcr.io/ychen0317/rc-relay`。手動留空只建置。候選版不更新 `latest`。Windows 和 Android 選用的 EasyTier 外掛仍由 [上游外掛倉庫](https://github.com/Peteroooooooo/rc-easytier-plugin) 與其 CNB 鏡像提供。

## 上游同步評估與實機驗收

以 `926b9ca6` 為共同基線，對照 [上游 38445e0b](https://github.com/Peteroooooooo/remote-control/commit/38445e0bfbbf5521e1462f340bf307ea0fe8c224)（工作區版本 1.5.0）。上游獨有 108 個提交，涉及 596 個檔案。`git merge-tree --write-tree --name-only` 在發行準備提交 `a5260e2b` 報告 12 個衝突檔案，在歷史提交 `125b88f7` 報告 28 個。這是舊版試算結果。評估本次候選版時請固定新的兩端提交後重算。

| 範圍 | 衝突數 | 合入前的檢查 |
| --- | ---: | --- |
| 工作區、發行與說明 | 7 | `Cargo.toml`、`Cargo.lock`、`release.yml`、變更記錄、兩份 README 和 `docs/ios.html`。核對新增套件、版本、簽章與 fork 下載來源 |
| 主機、節點、大廳、CLI 與更新 | 7 | `host.rs`、`node/hosting.rs`、`lobby/{backend,mod}.rs`、`main.rs`、`term/mod.rs`、`update.rs`。重測權限撤銷、工作階段接管和跨程序快照 |
| macOS | 6 | `mac/{clipboard,inject,lobby_tray,session_menu,viewer,window}.rs`。整合跨螢幕按鍵狀態、選單與延遲貼上 |
| 檢視器與剪貼簿 | 8 | `clipfiles.rs`、`clipsync.rs`、`quality.rs`、`view/{connection,control,mod}.rs`、`window/input.rs`、`crates/rc-viewer/src/session.rs`。檢查移動端握手和顯示記憶 |

請用測試設定檔、可刪除的樣本及有人值守的實機驗收。以下清單不代表已完成實機驗證。

1. **Windows** 分別在服務與一般模式啟動。讓 B 監看同步目錄、開 SSH、瀏覽和傳輸檔案，由手機連入 A 桌面，確認不互斥、不顯示背景控屏條。鎖屏、降級、忘記裝置、停止節點應依策略結束背景串流。人工批准的拖放須隨主桌面中止。測試 Winlogon、UAC、虛擬驅動失聯、異常結束後物理螢幕還原與輸入恢復。
2. **Windows** 以 `WSL_UTF8=1`、BusyBox、互動式 tty1、連接埠衝突和第 17 條連線測試；確認 SSH 半關閉、重連與專用發行版回收。測試遊戲限制游標、單按 Shift、輸入法候選框、多磁碟、OneDrive KFM、超過 512 項的目錄、鎖檔重試、重名和非空目錄刪除拒絕。
3. **macOS** 驗證輔助使用、輸入監控、定位服務與安全鍵盤輸入提示。用左上負座標副螢幕與雙 4K 主機測試往返、變更 DPI、熱插拔與 F12 釋放。測試中文組字、快捷鍵、失焦與 ⌃⌘Esc、視窗換屏、全螢幕拖放和超過 60 秒的 Finder 貼上。
4. **雙桌面** 驗證有線/無線混用、互設自動 KVM、只控制第三台時繼續共享剪貼簿、斷網恢復與撤權。互傳 HTML、RTF、截圖和圖片網址。驗證重啟自動恢復、停止持久化、同名來源不同子目錄、隱藏檔、剪枝與監看溢出。確認同一裝置的上下層目的地會被拒絕。同步完成後將接收目錄改至空目錄，保持來源不變，核對監看工作會自動補齊所有檔案。待機時觀察 CPU、重繪、網卡列舉與視訊管線。
5. **Android 與舊版桌面** 確認舊版握手、HTML 降級純文字及瀏覽 v1。僅開啟虛擬螢幕記憶，修改 DPI 並重連；確認部分還原不遺失其他槽位，唯讀連線不修改偏好。手機接管後 KVM 應暫停，斷線後恢復。

同步 v1 仍保留單檔 1.5 GiB 上限。同步不傳播刪除、不提供雙向衝突合併；瀏覽器的明確刪除操作與同步互相獨立。

## 檔案清單

下表的 `crates/`、`.github/` 和 `docs/` 路徑相對於儲存庫根目錄，其餘路徑相對於 `apps/remote-control/src/`。

| 檔案 | 變更 |
| --- | --- |
| update.rs、.github/workflows/rcy-ci.yml | 自動更新保護、日常檢查和按需建置 |
| crates/rc-proto/src/lib.rs、crates/rc-proto/src/extensions.rs | 匯出擴充通道編號和版本確認值 |
| main.rs、rcy.rs | CLI、標準輸出隔離、設定、啟動、拖放和剪貼簿輔助 |
| rcy/manager.rs、rcy/scenes.rs | 工作啟停、熱載入、本機 IPC 與跨程序狀態 |
| node/hosting.rs、node/request.rs | KVM 與背景通道獨立准入、桌面優先權、狀態快照及檔案瀏覽請求 |
| crates/rc-viewer/src/display_memory.rs、crates/rc-viewer/src/session.rs | 跨平台顯示規格及行動端握手 |
| crates/rc-mobile/src/engine.rs、crates/rc-mobile/src/store.rs、crates/rc-android/src/lib.rs | Android 顯示記憶和密度 |
| term/mod.rs、term/protocol.rs | 新模組與 OPEN 編解碼 |
| term/client.rs、term/host.rs | 池化 OPEN、READY 驗證、服務分派和活動紀錄 |
| term/wsl.rs | SSH 轉送、啟動和閒置回收 |
| term/kvm/mod.rs、term/kvm/daemon.rs、term/kvm/network.rs、term/kvm/windows.rs、term/kvm/mac.rs | 選路、退避重連、游標守衛、輸入交接、Win32 掛鉤與 CGEventTap |
| wlan.rs、mac/wlan.rs | 系統 SSID 查詢 |
| clipboard.rs、mac/clipboard.rs、clipsync.rs、clipfiles.rs、rcy/markup.rs | 平台 HTML、RTF、摘要、傳輸上限與工作清理 |
| files/sync.rs、files/sync_config.rs、files/sync_index.rs | 分塊同步、工作面板與本機索引 |
| files/mod.rs、files/browser.rs | 按需列出目錄和防覆寫傳輸 |
| lobby/mod.rs、lobby/backend.rs、lobby/ui/settings.rs、lobby/ui/rcy_panel.rs | 大廳自動啟動、裝置選擇和設定 |
| lobby/tray.rs、mac/lobby_tray.rs | Windows 托盤與 macOS 選單列活動狀態 |
| privacy/mod.rs、vdisplay/manager.rs、quality.rs、view/control.rs | 顯示復原和裝置偏好 |
| view/session.rs、window/mod.rs | 拖放目的裝置 |
| window/input.rs、window/proc.rs、mac/viewer.rs、mac/viewer_system_keys.rs | 系統鍵、快捷鍵映射與原生拖放 |
| docs/RCY_MOD_GUIDE.md | 本指南 |
