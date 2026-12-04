# 远程部署、批量配置与无感自更新运维指南

本文档汇总 Remote Control（Windows）在**首次批量部署、日常远程配置、远控内一键升级、旧版迁移与故障排查**中的全部指令与推荐运维模式。

---

## 一、核心设计原则与安全边界

1. **纯手动检查与触发更新**：不提供后台静默自动更新或空闲自动弹窗，绝不打扰正在使用电脑的用户。
2. **严格权限隔离**：所有远程运维指令（远程升级、远程读写配置、批量同步中转）**仅对已将本机设为「我的设备」（`auto_accept = true`，免确认）的在线电脑生效**；临时信任设备与陌生设备一律拒绝。
3. **官方签名校验 + 失败自动回滚**：
   - 无论本地点击还是远程触发，更新包均强制通过内置 Ed25519 公钥签名 + SHA256 校验；
   - 替换 `.exe` 或重启 Windows 后台服务失败时，自动将 `.old` 备份还原并重新拉起旧版，防止把远程机器升“失联”。
4. **无感断连重连（`CLOSE_HANDOFF`）**：被控状态下触发更新时，先在不断连状态下下载并校验完新包，替换前向主控端发送 `CLOSE_HANDOFF`；主控端窗口不会关闭，而是自动停留在「正在重连…」（最多等待 45 秒），对方服务/大厅重启后自动恢复画面。

---

## 二、全部相关指令速查

### 1. 批量部署与运维 UI 开关（默认隐藏）

为了保持普通用户的设置界面极简干净，**设置页里的「远程运维与批量部署」分组以及设备右键菜单里的「远程配置」默认隐藏**（普通用户仍可直接使用被控内「立即更新」和设备右键「远程升级」）。管理员如需在界面里操作批量部署/远程配置，通过命令行开启即可：

```powershell
# 在界面中显示「远程运维与批量部署」与「远程配置」入口（立即生效，持久化保存）
remote-control.exe set fleet on

# 用完后重新隐藏（不影响命令行 deploy / ctl 继续使用）
remote-control.exe set fleet off
```

开启后，设置页将显示「远程运维与批量部署」分组（以及设备卡片右键菜单中的「远程配置」）：

![远程运维与批量部署设置界面](images/fleet-deploy-settings.png)

### 2. 批量部署与初始化

```powershell
# 读取指定 deploy.toml 完成初始化（写配置、预授权主控、默认安装后台服务）
remote-control.exe deploy --config .\deploy.toml

# 仅写入配置和预授权，不安装 Windows 后台服务（适合普通权限或测试）
remote-control.exe deploy --config .\deploy.toml --no-service

# 指定独立 device.key 路径进行隔离部署/测试（不影响本机正式服务）
remote-control.exe deploy --config .\deploy.toml --key C:\Temp\rc-test\device.key --no-service
```

> **零命令行模式**：直接把 `deploy.toml` 放在 `remote-control.exe` 同目录，双击启动大厅时会自动应用配置，成功后重命名为 `deploy.toml.applied`（避免下次启动覆盖用户后续修改）。

### 2. 本机升级与服务管理

```powershell
# 仅检查是否有新版本（不下载不安装）
remote-control.exe update --check

# 检查并静默下载安装（自动重启关联的后台服务）
remote-control.exe update -y

# 安装/卸载/查看 Windows 后台服务（需管理员权限；支持开机上线、锁屏与 UAC 远控）
remote-control.exe install-service --allow <64位主控ID>
remote-control.exe uninstall-service
remote-control.exe service-status

# 查看本机 64 位设备 ID
remote-control.exe id
```

### 3. 本地配置修改（`set`）

所有选项立即生效（已运行大厅或后台服务时热更新，否则写入 `settings.txt` 下次启动生效）：

```powershell
remote-control.exe set `
  relay rcr1... `          # 加入自建中转（可重复，首个为主中转）
  allow <ID或rc1连接码> `   # 预授权免确认主控（"我的设备"，可重复）
  revoke <ID或rc1连接码> `  # 移除授权设备
  public on|off `          # 公网中转辅助
  lan on|off `             # 局域网发现
  name "机房-01" `         # 自定义设备名称（"" 表示使用计算机名）
  language auto|zh|en `    # 界面语言
  boot on|off `            # 开机自动上线（后台服务）
  lock on|off `            # 锁屏状态允许控制（后台服务）
  awake on|off `           # 插电时保持唤醒（后台服务）
  host-only on|off         # 仅被控模式（隐藏主控入口）
  fleet on|off             # 显示/隐藏界面中的「远程运维与批量部署」和「远程配置」（默认 off）
```

### 4. 远程运维与诊断（1 控 N）

```powershell
# 列出设备及在线状态
remote-control.exe devices
remote-control.exe devices --scan 3      # 额外扫描局域网 3 秒

# 远程读取/修改对方配置（需对方已设本机为 auto_accept）
remote-control.exe ctl admin-get-config <目标设备ID>
remote-control.exe ctl admin-set-config <目标设备ID> "host_only=1\nstay_awake=0"

# 远程检查/触发升级（需对方已设本机为 auto_accept）
remote-control.exe ctl admin-check-update <目标设备ID>
remote-control.exe ctl admin-trigger-update <目标设备ID>

# 远程命令执行、交互终端与文件传输
remote-control.exe exec <设备名或ID> "hostname"
remote-control.exe shell <设备名或ID>
remote-control.exe cp .\local.zip <设备名或ID>:C:\Temp\local.zip

# 网络、P2P 打洞、防火墙与中转诊断
remote-control.exe doctor
```

---

## 三、`deploy.toml` 完整字段说明

```toml
# 可选：自定义设备显示名称；省略或留空则默认使用 Windows 计算机名
name = "Lab-PC-01"

# 预授权免确认主控列表（"我的设备"），支持 64 位设备 ID 或 rc1... 连接码
# 建议：跨网/严格防火墙环境优先填自建中转 relays，或直接填主控端的 rc1... 连接码
allow = [
  "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
]

# 可选：自建中转列表，支持 rcr1... 中转码或 https://... 中转地址
relays = [
  "rcr1..."
]

# 是否将 relays 中的第一个设为首选主中转
relay_primary = true

# 网络与运维策略（省略的字段保持默认值）
public_relays = true      # 允许公网中转辅助
lan_visible = true        # 允许局域网发现
boot_online = true        # 开机自动上线（后台服务）
lock_control = true       # 允许在锁屏界面被控制
stay_awake = true         # 插电时保持唤醒不休眠
host_only = true          # 仅被控模式（隐藏大厅的主控入口，推荐给纯被控机开启）

# 部署行为
install_service = true    # 部署时自动安装 Windows 后台服务（推荐，支持免 UAC 远程自更新）
open_lobby = false        # 部署完成后是否自动打开大厅窗口
```

---

## 四、常见部署与运维模式（全生命周期）

### 场景 1：第一次批量部署（新机 0 → 1）

#### 方式 A：图形化零命令行（适合发给非技术人员）
1. 在你的主控电脑打开 Remote Control → **设置 → 远程运维与批量部署**；
2. 按需勾选 **「批量部署：仅被控模式」**（纯被控机建议开启）与 **「批量部署：安装后台服务」**；
3. 点击 **「导出 `deploy.toml`」**（会在 `remote-control.exe` 同目录生成 `deploy.toml`，已自动填入本机 ID 与当前中转）；
4. 把 `remote-control.exe` 和 `deploy.toml` 放进同一个文件夹/压缩包发给对方；
5. 对方解压后双击 `remote-control.exe`，配置自动生效并改名为 `deploy.toml.applied`，几秒后该设备自动出现在你的主控端列表（若需安装系统服务，建议右键“以管理员身份运行”或用方式 B）。

#### 方式 B：一键 PowerShell 脚本（适合 IT/机房批量装机）
1. 在主控端 **设置 → 远程运维与批量部署** 点击 **「复制 PowerShell 命令」**；
2. 在目标机器上以**管理员身份**打开 PowerShell，进入 `remote-control.exe` 所在目录，直接粘贴回车；
3. 脚本自动写出 `deploy.toml` 并执行 `deploy`：自动安装 Windows 后台服务、放行防火墙规则、配置中转、预授权你的主控端，全程无需手动扫码或抄连接码。

> **跨网首连提示**：如果主控端和被控端不在同一局域网，且没有配置自建 `rc-relay`，建议在 `deploy.toml` 的 `allow` 中填入主控端的 `rc1…` 连接码（内嵌中转地址），或配置统一的私有中转 `relays = ["rcr1…"]`，确保新机上线即可双向发现。

---

### 场景 2：旧版本（如 v0.57 / v1.0.4）首次迁移到新版

旧版本尚未包含“被控时允许更新”与远程管理协议，因此**从旧版升上来的这一次**需要一次性迁移：

- **若旧版已支持 CLI 更新（含 `update` 子命令）**：在远控里打开终端执行一次：
  ```powershell
  & "C:\路径\remote-control.exe" update -y
  ```
  装有后台服务的机器会自动重启服务上线；未装服务的机器执行完再补一句 `Start-Process "C:\路径\remote-control.exe"`。
- **若为更早版本或内测包**：直接用新版 `.exe` 覆盖（或停服务后替换再起服务）。
- 一旦两台电脑都运行新版，此后所有升级与配置均可在界面一键完成，彻底告别终端。

---

### 场景 3：后续日常升级（全图形化、纯手动）

1. **在被控电脑桌面直接点更新**：
   - 即使你正远控连着它，也可以直接打开它的 **设置 → 关于 → 检查更新 → 立即更新**；
   - 下载与签名校验期间**不断连**；
   - 准备替换时被控端发 `CLOSE_HANDOFF` 并启动独立更新器；你这边主控窗口自动显示「正在重连…」，数秒后对方新版服务与大厅自动拉起，画面无感恢复。
2. **从主控端 1 控 N 远程升级（不用进对方桌面）**：
   - **单台升级**：在大厅设备列表直接看副标题版本号（如 `在线 · 4 ms · 直连 · v1.0.4`），右键或点 `…` 菜单 → **「远程升级」**；
   - **批量升级**：在主控端 **设置 → 远程运维与批量部署 → 「升级旧版设备」**，一键手动向所有在线且版本较旧（或未上报版本）的电脑下发更新指令。

> **关于 UAC 防卡死预检**：如果被控端装在 `C:\Program Files` 等需要管理员权限的目录且当前无后台服务免 UAC 权限，点击更新时会在**断连之前**直接弹出提示拦截，不会贸然断连导致卡死在 UAC 确认框。建议批量被控机统一安装后台服务，或放置在当前用户可写目录（如 `%LOCALAPPDATA%\RemoteControl`）。

---

### 场景 4：后续日常运维与配置变更

- **更换/新增自建中转服务器**：
  1. 先在主控端 **设置 → 自建中转** 添加新中转并确认连通；
  2. 点击 **设置 → 远程运维与批量部署 → 「同步到全部在线设备」**，一键把新中转列表、主中转策略和公网中转开关推送给所有在线电脑。
- **单台设备单独微调**：
  - 在设备卡片右键 / `…` → **「远程配置」**，直接开关对方的公网中转、局域网发现、开机上线、锁屏控制、插电防休眠、仅被控模式，也可单独勾选「同时把本机中转列表同步过去」。

---

## 五、常见问题与排查

| 现象 | 原因 | 处理方式 |
| :--- | :--- | :--- |
| 远程升级/配置提示「无权限」 | 对方未将本机设为「我的设备」（`auto_accept`） | 在对方大厅将该主控端设为「我的设备（免确认）」，或通过 `deploy.toml` 的 `allow` 预授权 |
| 远程升级提示「需要管理员权限 / UAC」 | 程序位于受保护目录（如 `Program Files`）且无免 UAC 写权限/服务控制权 | 在目标机安装后台服务（`install-service`），或将 `.exe` 移至用户可写目录 |
| 设备在线但不显示版本号，远程指令超时 | 对方运行的是旧版本（不支持版本号上报与 `AdminReq`） | 按「场景 2」把对方先升到新版即可 |
| 临时测试新版 `.exe` 怕影响正式服务 | 同机默认共用 `%APPDATA%\remote-control\device.key` 和服务管道 | 测试时务必传独立 `--key C:\Temp\rc-test\device.key` 并加 `--no-service`，与正式版完全隔离 |
