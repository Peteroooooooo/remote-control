# rcY 開發與使用指南

本分支以 [Peteroooooooo/remote-control](https://github.com/Peteroooooooo/remote-control) 的 AGPL-3.0 程式為基礎。以下為 YChen0317/rcY 在 926b9ca 之後的修改。保留原授權、套件、執行檔、Gradle 目錄與工作流程。

**驗證狀態**　Linux 無頭版已通過型別檢查與單元測試。Windows、macOS 和 Android 仍需原生建置與實機驗證。請先在有本機鍵鼠和實體螢幕可用的環境部署。不要把自動復原當作唯一的救援方式。

rcY 預設停用上游自動更新，避免原版覆蓋本分支。桌面端在設定本分支的簽章公鑰前不會請求更新清單。

## 既有架構和新功能

| 上游模組 | 沿用和擴充 |
| --- | --- |
| rc-ident、rc-node、rc-net、vendor/iroh、apps/rc-relay | 裝置身分、配對、裝置證明、存取控制、直連與中繼。無新 VPN 或外層 TLS |
| rc-proto、rc-stream、rc-audio、rc-viewer | 保留桌面影像、4:4:4、FEC、音訊及原有訊息。新功能使用獨立終端連線，不啟動影像擷取 |
| apps/remote-control | 沿用主機准入、終端、檔案傳輸、剪貼簿、虛擬顯示、隱私和平台輸入。新增原生 KVM、WSL SSH、同步與設定 |
| rc-mobile、rc-android、rc-ios、Android Kotlin 和 iOS Swift | 保留既有通訊格式與裝置偏好。手機未新增 KVM、同步或 SSH 代理介面 |
| spikes、tools、發行腳本 | 不變。沿用上游工具鏈 |

新串流使用 rc/term/1 的 OPEN，保留 1–5。6 為 WslSsh，7 為 KvmInput，8 為 FileSync。新客戶端必須收到完全對應的 v1 READY 才開始輸送內容。舊主機遇到未知種類會拒絕。9 ClipboardExtended、10 EnvTelemetry 保留，未開放獨立串流。RTF 能力透過既有 ClipOffer 的序號 0 宣告，實際拷貝從 1 開始。網路狀態由本機選路取得。

## 設定

請先在兩端啟動大廳並配對。只對信任的裝置開啟免確認控制。以下指令以配對裝置名稱 laptop 為例，也可用完整 ID。兩端應使用同版 rcY。選單 Settings → rcY 可編輯主要功能，按 Save rcY 儲存。其他欄位放在與 settings.txt 同目錄的 rcy.json。手動編輯後按 Reload，避免舊畫面覆寫。服務必須使用實際裝置金鑰所屬的設定目錄。剪貼簿、快捷鍵和自動啟動建議使用預設設定檔並重開大廳和檢視器。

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
  "match_display": true,
  "sync_receive": false
}
```

### 宿舍 KVM

兩端都執行 enable。以下其餘指令在鍵鼠所在端執行。

```sh
remote-control kvm enable
remote-control kvm layout right
remote-control kvm status
remote-control kvm connect laptop
```

可選 left、right、top、bottom。使用主螢幕邊界。移過指定邊緣進入遠端，由相反邊緣返回，F12 強制返回。用另一個終端執行 `remote-control kvm disable` 可停用。status 顯示設定值。變更排列後重新連線。macOS 需要輔助使用與輸入監控權限。Windows 建議使用登入使用者的大廳，Session 0 的輸入桌面限制仍適用。

選中的直接 IP 路徑必須是私有或鏈路本地 IPv4、鏈路本地 IPv6 或同一 IPv6 網段（前綴至少 64 位元），且雙端 RTT 均小於門檻。建議加入宿舍 SSID 或預設閘道 MAC，例如 `["aa:bb:cc:dd:ee:ff"]`。每個非空清單都必須匹配。系統不提供 SSID 時會停留在 Standby，請檢查定位權限。這些條件是環境判斷，裝置身分仍由配對驗證。

連線保持期間使用心跳確認狀態，滑鼠位置走具序號的資料報，按鍵與按鈕走可靠串流。交接時釋放雙側修飾鍵。相同裝置在主機開啟桌面會暫停 KVM，結束後重新判斷。路徑改變有偵測延遲，斷線需要重新連線。kvm_auto_peer 可填完整配對 ID，讓預設大廳啟動時嘗試連線一次。未啟動 KVM 時沒有擷取執行緒。

### Windows 主機和 WSL SSH

在 WSL 安裝 openssh-server，先將用戶端公鑰放入 Linux 使用者的 ~/.ssh/authorized_keys。Windows 使用者的 %UserProfile%\\.wslconfig 可設定

```ini
[wsl2]
localhostForwarding=true
```

在 WSL 的 /etc/ssh/sshd_config 設定下列選項，確認沒有其他對外 ListenAddress 或 systemd ssh.socket 覆寫監聽設定。

```text
Port 2223
ListenAddress 127.0.0.1
PasswordAuthentication no
PermitRootLogin no
```

設定 wsl_ssh_enabled 為 true，確認 distro 名稱和 port 一致。Windows 端 2223 必須留給該 WSL 服務。主機先連回環位址，只有收到拒絕才用 wsl.exe 啟動 sshd，重試間隔 200 毫秒，時限 12 秒。服務模式需要 WSL 擁有者登入主控台。SSH 仍要驗證主機指紋與金鑰。

用戶端可執行 `remote-control wsl-ssh-config laptop`，或將下列內容放到 ~/.ssh/config，供 OpenSSH 或 VS Code Remote-SSH 使用。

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

wsl_tunnel_peer 接受完整配對 ID，在預設大廳開啟時啟動。監聽只允許回環位址，其他裝置不能直接使用此埠。行動裝置沒有內建轉送器。

**閒置終止會停止發行版內所有工作。** 僅供沒有其他背景工作的專用發行版。預設不終止。一般使用者模式需明確設 wsl_dedicated 為 true，最後一條連線結束後才開始計時。0 秒停用。到期重新檢查設定、連線世代及 TTY，無法保證偵測所有背景工作。服務模式不自動終止。其他 WSL 發行版和 Docker 仍可能使用記憶體。

### 剪貼簿、顯示與檔案

- Windows 和 macOS 在桌面或 KVM 連線中共用文字、RTF、PNG 與檔案清單。舊端收到純文字。上限取設定值和原生限制的較小者，不限制後續貼上檔案的總大小。檔案允許重複複製。
- smart_mac_keys 將 Mac Command 映射到右 Ctrl，實體 Control 映射到左 Ctrl，影響所有組合鍵。Windows 可用 capture_system_keys 控制檢視器是否安裝系統快捷鍵掛鉤。
- match_display 在首次可寫桌面連線採用本機解析度、刷新率和 DPI，沿用各裝置的虛擬顯示記憶與斷線還原。已有自訂設定優先。Android 使用原有顯示與記住 DPI 選項。
- Windows 實體隱私模式使用金鑰旁的 rcy-physical-active 標記。輔助程序等待父程序結束，異常中止時嘗試套用 Windows 已儲存的顯示拓撲。下次啟動再次檢查實體輸出。疊層模式保留原有 EOF 與作業物件保護。驅動程式、Session 0 或權限錯誤仍可能需要本機恢復。
- 將檔案或資料夾拖到檢視器後，由原有 cp 傳到對端使用者既有的 Downloads 目錄，檔名前加隨機識別碼。Windows 提示代表開始傳送。macOS 沒有額外完成通知。傳輸失敗請查日誌。未自動覆寫剪貼簿。
- 接收端設 sync_receive 為 true。Settings → rcY → Remote sync folders 可依裝置列出及瀏覽 Downloads/RemoteControl/Sync 內的目錄，每層最多顯示 512 筆。此面板為唯讀，所有獲授權的同步端共用同一目錄。

```sh
remote-control sync laptop ./notes ./papers --exclude '*.tmp' --max-files 5000 --kib-per-sec 4096
remote-control sync laptop ./notes --watch
```

同步是單向推送，使用資料夾末段名稱作為目的目錄，會取代同路徑檔案，不會遠端刪除、合併衝突、保留空目錄或傳送符號連結。請勿將接收目錄同時設成監看來源。預設尊重 .gitignore 並略過隱藏檔。單檔最多 32 MiB，每次最多 10000 個檔案，深度 64，單一接收作業。256 KiB 區塊以 SHA-256 比對，僅傳異動資料，預設每秒 8192 KiB。watch 用 notify 合併變更後重新掃描，程序結束即停止。沒有常駐同步服務。

## 建置

在工作區根目錄使用 Rust stable、CMake、平台原生編譯工具。以下是操作說明，本次未執行這些平台建置。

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

除根目錄和共用 crate 外，下表路徑相對於 apps/remote-control/src。

| 檔案 | 變更 |
| --- | --- |
| Cargo.lock、apps/remote-control/Cargo.toml | 鎖定 notify、ignore 和相關套件，啟用 Tokio 標準輸入輸出 |
| crates/rc-proto/src/lib.rs、crates/rc-proto/src/extensions.rs | 匯出擴充通道編號和版本確認值 |
| main.rs、rcy.rs | CLI、標準輸出隔離、設定、啟動、拖放和剪貼簿輔助 |
| node/hosting.rs | KVM 專屬准入、追蹤與桌面優先權 |
| term/mod.rs、term/protocol.rs | 新模組與 OPEN 編解碼 |
| term/client.rs、term/host.rs | 驗證 READY 和分派服務 |
| term/wsl.rs | SSH 轉送、啟動和閒置回收 |
| term/kvm/mod.rs、term/kvm/windows.rs、term/kvm/mac.rs | 選路、狀態、輸入交接、Win32 掛鉤與 CGEventTap |
| wlan.rs、mac/wlan.rs | 系統 SSID 查詢 |
| clipboard.rs、mac/clipboard.rs、clipsync.rs | 平台 RTF、摘要、傳輸上限與工作清理 |
| files/mod.rs、files/sync.rs | 資料夾同步及遠端瀏覽面板 |
| lobby/mod.rs、lobby/backend.rs、lobby/ui/settings.rs | 預設大廳啟動、設定路徑與頁面 |
| privacy/mod.rs、quality.rs | 顯示復原和裝置偏好 |
| view/session.rs、window/mod.rs | 拖放目的裝置 |
| window/input.rs、window/proc.rs、mac/viewer.rs | 系統鍵、快捷鍵映射與原生拖放 |
| docs/RCY_MOD_GUIDE.md | 本指南 |
