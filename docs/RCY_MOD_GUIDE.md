# rcY 開發與使用指南

本分支以 [Peteroooooooo/remote-control](https://github.com/Peteroooooooo/remote-control) 的 AGPL-3.0 程式為基礎。以下為 YChen0317/rcY 在 926b9ca 之後的修改。保留原授權、套件、執行檔、Gradle 目錄與工作流程。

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
| rc-mobile、rc-android、rc-ios、Android Kotlin 和 iOS Swift | 保留既有通訊格式與裝置偏好。手機未新增 KVM、同步或 SSH 代理介面 |
| spikes、tools、發行腳本 | 不變。沿用上游工具鏈 |

終端串流沿用 `rc/term/1`、裝置驗證和主機准入。原有 `OPEN` 種類 1–5 不變。擴充功能必須收到對應的完整 `READY` 才能傳送內容。9（ClipboardExtended）和 10（EnvTelemetry）保留。行動端通訊格式不變。

| OPEN 種類 | 用途 | READY |
| --- | --- | --- |
| 6 · WslSsh | Windows 主機的 WSL SSH | `v2/rcy/wsl-ssh/1` |
| 7 · KvmInput | 宿舍 KVM | `v2/rcy/kvm/1` |
| 8 · FileSync | 單向同步及收件目錄查詢 | `v2/rcy/file-sync/1` |
| 11 · FileBrowse | 查詢主目錄下的一層目錄 | `v2/rcy/file-browse/1` |

## 設定

Windows 和 macOS 的大廳設定頁、Windows 托盤及 macOS 選單列顯示目前程序中的活動。遠端桌面、宿舍 KVM、WSL SSH 和資料夾同步可以同時顯示。最後一個活動結束，狀態回到 **在线待机**（**Online · Idle**）。KVM 在等待網路、重連或因桌面接管而暫停時不列為活動。只開啟 SSH 監聽埠也不會顯示隧道。場景隨工作階段變更，不增加背景輪詢。其他程序執行的 CLI 或服務不會匯入大廳狀態。

在 **Settings → rcY → Start with the lobby** 為 KVM 和 WSL SSH 分別選擇已配對的電腦，選 **Off** 可取消。按 **Save rcY** 儲存。自動啟動只適用於預設設定檔，下次開啟大廳時生效。只對信任的裝置開啟免確認控制。以下指令以 `laptop` 為配對名稱，也可使用完整 ID。

`rcy.json` 與金鑰所屬設定檔的 `settings.txt` 同目錄。預設路徑為 Windows 的 `%APPDATA%\remote-control` 或 macOS 的 `~/Library/Application Support/remote-control`。服務模式需核對服務所用的設定目錄。手動編輯後在大廳按 **Reload**，避免用舊值覆寫。設定檔會拒絕未知欄位。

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
  "wsl_listen": "127.0.0.1:2222",
  "clipboard_mib": 64,
  "smart_mac_keys": true,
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
remote-control kvm status
remote-control kvm connect laptop
```

可選 `left`、`right`、`top`、`bottom`。從指定邊緣移入遠端，從相反邊緣移回。也可按 **Ctrl+Alt+Shift+K** 進入遠端中央，再按一次回到原來位置。長按只切換一次。**F12** 強制返回。macOS 使用實體 Control、Option、Shift 和 K。另一個終端可用 `remote-control kvm disable` 停用。

- Windows 使用整個虛擬桌面的外緣，支援負座標與滑鼠側鍵 XBUTTON1/2。遠端操作時將游標固定在目前螢幕內並隱藏。建議在登入使用者的大廳啟用，Session 0 仍有輸入限制。
- macOS 使用主螢幕邊界，支援垂直和水平捲動。先授予輔助使用及輸入監控權限。遠端操作時解除滑鼠與游標的連動並隱藏游標。事件掛鉤連續逾時前五次會重新啟用，第六次停止擷取，正常事件會清零計數。
- 兩端交接時非同步釋放修飾鍵。離開或中斷時由游標守衛復原。

`kvm status` 顯示設定值。變更排列後重新連線。在大廳選擇自動啟動裝置會將完整 ID 寫入 `kvm_auto_peer`，同時需開啟 `kvm_enabled`。

選中的直接 IP 路徑必須是私有或鏈路本地 IPv4、鏈路本地 IPv6 或同一 IPv6 網段（前綴至少 64 位元），且雙端 RTT 均小於門檻。建議加入宿舍 SSID 或預設閘道 MAC，例如 `["aa:bb:cc:dd:ee:ff"]`。每個非空清單都必須匹配。若已指定 SSID 清單但系統無法取得 SSID，請檢查定位權限。這些條件是環境判斷，裝置身分仍由配對驗證。

心跳維護兩端狀態。滑鼠位置合併後以帶序號的資料報傳送，鍵盤和按鈕走可靠串流。同一裝置的桌面連線優先，結束後重新判斷 KVM 條件。暫時斷線時，控制端按 1、2、5、10、30 秒退避重連，達上限後維持 30 秒。穩定連線超過 10 秒後重設退避。停用、拒絕授權或撤銷權限會停止重試。未啟動 KVM 時沒有擷取執行緒。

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
remote-control wsl-tunnel laptop --listen 127.0.0.1:2222
ssh -p 2222 your_linux_user@127.0.0.1
```

`wsl_tunnel_peer` 儲存自動啟動裝置的完整 ID，`wsl_listen` 只允許回環位址。每個 SSH 用戶端各自開啟串流並驗證版本。同一監聽器可重用連線，關閉單一串流不會中斷其他工作階段。

- **直連**的 `OPEN.text` 為空。`READY` 後立即雙向轉送原始 SSH 位元組，允許伺服器先送出識別字串。
- **透過大廳連線池**時，請求帶有 `OPEN.text = "rcy/wsl-frames/1"`。主機只在收到這個標記時，才於 `READY` 前回報分幀能力，用戶端確認版本後送出空的 `DATA`。主機等待確認最多 30 秒。逾時、提早結束或格式錯誤會關閉該串流，絕不在同一串流切換成原始 SSH。

舊主機若回覆相容的 `READY` 卻沒有宣告能力，用戶端會在讀取標準輸入前改用新的直連。為避免舊版主機仍用三秒探測，請同步升級兩端。

**閒置終止會停止發行版內所有工作。** 僅適合沒有其他背景工作的專用發行版。預設 `wsl_dedicated` 為 `false`。啟用後，最後一條主機連線結束才開始計時，`wsl_idle_shutdown_secs` 預設 900 秒，設 0 可停用。到期會確認設定未變、期間未新增連線、發行版仍在執行且沒有互動式 TTY。服務模式還要核對同一次主控台登入。無法確認時會跳過終止。無 TTY 的背景程序仍可能被中斷。其他 WSL 發行版及 Docker 仍可能占用記憶體。

### 桌面輸入、剪貼簿與顯示

- **macOS 檢視器**開啟 `smart_mac_keys` 後，連入非 Mac 主機時，單獨使用 ⌘ 搭配 A/C/F/L/N/P/R/S/T/V/W/X/Y/Z 會送出左 Ctrl 快捷鍵。單按 ⌘ 或搭配其他按鍵仍保留 Win 語意。按住 ⌘ 點擊、拖曳或捲動時會先送出 Win，單純移動游標不會打斷快捷鍵判斷。本機攔截的快捷鍵不會補送 Win。注意 ⌘C 在遠端終端可能中斷程式。
- **macOS KVM** 啟用 `smart_mac_keys` 後，⌘ 搭配 A/C/F/L/N/O/P/R/S/T/V/W/X/Y/Z 會送出右 Ctrl，可加 Shift。實體 Control 使用左 Ctrl。切換 KVM 需按實體 Control。
- **Windows 檢視器**可在設定中開關 `capture_system_keys`，儲存後通知現有視窗。關閉擷取可使用本機輸入法，組字完成後才傳送文字。失焦時清理按鍵和輸入法狀態。
- **剪貼簿**在桌面或 KVM 工作階段支援文字、RTF、PNG 與檔案清單。`ClipOffer` 序號 0 宣告 RTF 能力，早到的宣告會保留，實際複製從 1 開始。舊端收到純文字。上限取設定值與原生限制的較小者，不限制後續貼上檔案的總大小。
- **顯示**啟用 `match_display` 後，首次可寫桌面連線使用本機解析度、刷新率和 DPI，已有裝置設定優先。沿用虛擬顯示記憶和斷線還原。Android 保留原有顯示與記住 DPI 選項。
- **Windows 實體隱私模式**使用金鑰旁的 `rcy-physical-active` 標記。看門狗等待父程序管線關閉，異常中止時驗證標記並嘗試恢復已儲存的顯示拓撲。服務模式在主控台工作階段啟動看門狗。復原失敗會保留標記供下次啟動檢查。驅動程式或權限錯誤仍可能需要本機復原。

### 拖放與按需瀏覽

將檔案或資料夾拖到檢視器，每次最多 128 項。`drop_target_dir` 只接受 `Downloads`（預設）或 `Desktop`。同名項目自動編號，原有檔案和資料夾會保留。完成後顯示結果。開啟 `drop_copy_remote_path` 後會將成功項目的實際遠端路徑複製到剪貼簿，每行一個。預設關閉。

在已上線電腦的裝置選單選 **Browse remote files**。從主目錄或 Desktop、Downloads、Documents 捷徑進入，按需讀取一層，每次最多 512 項。可下載選取的檔案至本機接收目錄，或上傳到目前目錄。面板不在背景掃描目錄樹。

拖放與瀏覽器傳輸沿用終端准入和 `Get`／`Put`，加上 `FLAG_SAFE_FILE`。必須收到 `COPY_READY`（`v2/rcy/safe-file/1`）才會開始傳輸，舊端無法確認時停止。一般 CLI `cp` 的行為維持原樣。

### 單向資料夾同步

**同步會取代目的端同路徑檔案。** 先在接收端開啟 `sync_receive`。所有獲授權的同步端共用 `Downloads/RemoteControl/Sync`，子目錄取來源資料夾的最後一段名稱。各來源應使用不同名稱。同步不傳播刪除、不合併衝突，也不傳送空目錄或符號連結。來源不得與收件目錄重疊。**Remote sync folders** 只列出收件目錄，每層最多 512 項。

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

傳輸時以 256 KiB 分塊計算 SHA-256，只傳接收端需要的區塊。接收端在同目錄組裝暫存檔，驗證並執行 `sync_all` 後原子取代。單檔失敗會記錄錯誤，其他檔案可繼續。監看模式斷線後退避重試未確認的路徑，最長間隔 60 秒。

`SyncIndex` 依裝置、來源目錄和工作分別儲存在 `rcy-sync-index-*.json`。長度和毫秒修改時間相同時重用區塊雜湊，已確認的檔案通常會略過傳送清單。若遠端檔案被單獨刪除，可在工作面板按 **Sync now** 重新比對清單。若本機工具修改內容卻保留長度和修改時間，請先更新檔案修改時間再同步。

#### 由大廳管理工作

在 **Settings → rcY → Folder sync tasks** 填入配對裝置、來源絕對路徑和排除規則（每行一條），按 **Add disabled task**。**Start** 開始監看，**Sync now** 立即同步，**Stop** 停止監看。停止後可移除。面板顯示最近同步時間、推送數和錯誤。關閉程序後監看結束。

工作獨立存放於預設設定檔旁的 `rcy-sync.json`，最外層是陣列。即使記錄了 `enabled: true`，載入檔案也不會自動啟動工作。以下範例需將來源路徑換成本機已有的資料夾。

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
cargo check --locked -p remote-control --no-default-features
cargo test --locked -p remote-control --no-default-features
cargo test --locked -p rc-proto --test crate_dag
cargo check --locked -p remote-control --tests --target x86_64-pc-windows-gnu
cargo check --locked -p remote-control --tests --target aarch64-apple-darwin
```

在 Windows 或 macOS 原生環境中，可用下列命令執行桌面回歸測試。另請以兩台實機核對多螢幕切換與游標復原、輸入法、拖放重名檔案、SSH 半關閉及中斷後重連。先用測試資料夾驗證同步不會傳播刪除。結束最後一個活動後檢查托盤是否回到待機。

```sh
cargo test --locked -p remote-control --bin remote-control -- update::tests rcy:: term::protocol term::wsl term::kvm files::sync files::browser term::client::tests clipsync::tests privacy::tests privacy::watchdog_tests vdisplay::tests
```

| 平台 | 指令與產物 |
| --- | --- |
| Windows | 安裝 Visual Studio C++ 與 Windows SDK，使用 MSVC 工具鏈執行 `cargo build --locked -p remote-control`，產物 target/debug/remote-control.exe |
| macOS | 安裝 Xcode 工具，執行 `cargo build --locked -p remote-control`，再執行 `bash apps/remote-control/macos/make-app.sh`，產物 target/macos/Remote Control.app |
| Android | 準備 JDK、SDK、NDK、Gradle、cargo-ndk 與 aarch64-linux-android。執行 `cargo ndk -t arm64-v8a -P 29 -o apps/rc-android/app/src/main/jniLibs build --locked -p rc-android`，再執行 `gradle --no-daemon -p apps/rc-android :app:assembleDebug`，APK 在 apps/rc-android/app/build/outputs/apk/debug |
| Relay | `docker build -f apps/rc-relay/Dockerfile -t rc-relay .`。依 apps/rc-relay/README.md 和 deploy/docker-compose.yml 配置網路及持久儲存 |
| Linux 無頭版 | `cargo build --locked -p remote-control --no-default-features`，提供 SSH 用戶端 CLI |

GitHub Actions → `rcY CI`（[`rcy-ci.yml`](../.github/workflows/rcy-ci.yml)）→ Run workflow 可按需建置 Windows、macOS 和 Android，無需發行簽章憑證。預設只執行 Linux 檢查。

GitHub Actions → Release → Run workflow 可選 pc、macos、android、linux、ios 或 all。tag 留空只建置。標籤推送會觸發對應發行。rc-relay Docker 可手動觸發，原設定仍指向上游 GHCR 命名空間，fork 發布前需另行確認寫入權限及映像名稱。

## 檔案清單

下表的 `crates/`、`.github/` 和 `docs/` 路徑相對於儲存庫根目錄，其餘路徑相對於 `apps/remote-control/src/`。

| 檔案 | 變更 |
| --- | --- |
| update.rs、.github/workflows/rcy-ci.yml | 自動更新保護、日常檢查和按需建置 |
| crates/rc-proto/src/lib.rs、crates/rc-proto/src/extensions.rs | 匯出擴充通道編號和版本確認值 |
| main.rs、rcy.rs | CLI、標準輸出隔離、設定、啟動、拖放和剪貼簿輔助 |
| node/hosting.rs | KVM 專屬准入、追蹤與桌面優先權 |
| term/mod.rs、term/protocol.rs | 新模組與 OPEN 編解碼 |
| term/client.rs、term/host.rs | 池化 OPEN、READY 驗證、服務分派和活動紀錄 |
| term/wsl.rs | SSH 轉送、啟動和閒置回收 |
| term/kvm/mod.rs、term/kvm/daemon.rs、term/kvm/windows.rs、term/kvm/mac.rs | 選路、退避重連、游標守衛、輸入交接、Win32 掛鉤與 CGEventTap |
| wlan.rs、mac/wlan.rs | 系統 SSID 查詢 |
| clipboard.rs、mac/clipboard.rs、clipsync.rs | 平台 RTF、摘要、傳輸上限與工作清理 |
| files/sync.rs、files/sync_config.rs、files/sync_index.rs | 分塊同步、工作面板與本機索引 |
| files/mod.rs、files/browser.rs | 按需列出目錄和防覆寫傳輸 |
| lobby/mod.rs、lobby/backend.rs、lobby/ui/settings.rs、lobby/ui/rcy_panel.rs | 大廳自動啟動、裝置選擇和設定 |
| lobby/tray.rs、mac/lobby_tray.rs | Windows 托盤與 macOS 選單列活動狀態 |
| privacy/mod.rs、quality.rs | 顯示復原和裝置偏好 |
| view/session.rs、window/mod.rs | 拖放目的裝置 |
| window/input.rs、window/proc.rs、mac/viewer.rs | 系統鍵、快捷鍵映射與原生拖放 |
| docs/RCY_MOD_GUIDE.md | 本指南 |
