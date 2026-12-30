# 批量部署与远程运维

本指南供有权管理目标电脑的人员使用。操作前先核对主控身份、目标设备、所需权限和有效期。设备显示在线或出现在列表中，不代表它已授权本机远程管理。

---

## 一、找到运维界面

打开 **设置**，在 **关于** 下方点 **高级 · 批量部署与运维 ›**，进入批量部署与远程运维。单台电脑可从设备卡片右键打开 **远程配置**；是否接受读取和修改，由目标电脑上的授权记录决定。

批量码和含码的 `deploy.toml` 都是凭据，不要贴进工单、群聊或日志。作废批量码只阻止新的入组；要终止已入组主控的访问，还需在目标电脑撤销该主控。

---

## 二、批量部署新电脑

### 方式 1：导出 `deploy.toml`（Windows）

1. 主控端打开上文的批量部署面板，在 **目标系统** 选 **Windows**，按需勾选 **仅被控模式** 和 **安装后台服务**，点 **导出 `deploy.toml`**（保存在 `%LOCALAPPDATA%\remote-control\deploy-export\deploy.toml`，自动填入批量码与当前中转）。
2. 由目标电脑管理员核对 `deploy.toml` 中的主控、权限和服务选项后，再运行同目录下的 `remote-control.exe`。配置会在启动时应用，不是只读预览。
3. 生效后原 `deploy.toml` 会自动删除，同目录仅保留不含任何凭据的 `deploy.toml.applied` 完成回执（可直接删掉）。

### 方式 2：复制一键部署命令（Windows / macOS / Linux）

在主控端选择目标系统（**Windows** / **macOS** / **Linux 桌面** / **Linux 无头**），点击 **复制 PowerShell 命令**（Windows）或 **复制终端命令**（macOS / Linux），到目标电脑的对应终端粘贴执行（Windows 需在程序所在目录用管理员 PowerShell；macOS / Linux 在终端执行）。命令会自动清理临时配置文件，但剪贴板、终端历史或屏幕录制仍可能保留批量码。请勿将命令发到群聊或粘贴在共享终端中。

### 方式 3：命令行 / 脚本部署

**主控端**生成或作废批量码：

```powershell
remote-control.exe code --batch                               # 默认 24 小时、50 台
remote-control.exe code --batch --ttl 48 --max-devices 100    # 自定义有效期与上限
remote-control.exe code --batch --revoke                      # 随时作废（不影响已入组设备）
```

**被控端**应用配置并装服务（纯局域网可省去 `relay rcr1…`）：

```powershell
remote-control.exe set relay rcr1… public off host-only on allow <主控批量码>
remote-control.exe install-service
```

> **两条注意**：跨网部署时请带上自建中转码 `rcr1…`；使用 Ghost / Sysprep 克隆系统母盘时**不要打包 `%APPDATA%\remote-control\device.key`**，避免克隆机设备 ID 冲突。

---

## 三、日常远程运维

### 远程改配置与统一换中转

- **统一换中转**：先在主控端 **设置 → 自建中转** 配好列表，再到运维面板的 **批量同步中转配置** 点 **同步到全部在线设备**。看完成提示里的成功和失败台数；部分失败不等于全部生效。
- **改单台配置**：设备卡片右键 → **远程配置**，可开关公网辅助、局域网发现、开机上线、锁屏控制、插电防休眠、仅被控模式，或同步本机中转。

### 更换或增删主控电脑

给已装好的被控电脑新增主控（如换新电脑、加同事协作），或移除旧主控时，在被控端本地或远程终端执行以下命令（即时生效，无需重启服务）：

```powershell
# 新增主控（推荐用新主控生成的批量码 rcb1…，被控机会主动报到，自动出现在对方列表，同网跨网通用）
remote-control.exe set allow <新主控的批量码 rcb1…>

# 移除旧主控并立即断开连接（可在旧主控端用 remote-control id 查看其 64 位 ID）
remote-control.exe set revoke <旧主控的64位ID>
```

> **为什么推荐用批量码，什么时候才用 64 位设备 ID？**
> 批量码 `rcb1…` 里打包了主控的**设备 ID、入组凭证、中转地址以及当前直连 IP/端口**，所以被控机执行后能直接找到新主控并主动报到。而 64 位设备 ID 只是纯身份标识，不含地址和入组凭证，`set allow <64位ID>` 只会在被控机本地加一条免确认白名单，**不会通知新主控**，新主控列表里也不会凭空出现这台电脑。因此绝大多数情况直接用 `rcb1…` 即可；只有在新主控**本来就能找到被控机**时（例如**同一局域网能自动发现**，或**新主控列表里已有这台电脑的记录**、只是缺免确认权限）才适合用 64 位 ID，跨网且列表里还没有这台机器时填 ID 连不上。

### 远程升级

- **主控端推送**：单台在线设备右键 → **远程升级**；批量升级在运维面板的 **升级旧版设备**（仅手动触发、不弹窗打扰，升级失败自动回滚）。
- **远控中更新**：在被控电脑的 **设置 → 关于 → 检查更新 → 立即更新**，重启后自动重连（最长等待 45 秒）。
- **旧版（0.57 / 1.0.4 等）首次升级**：在远程终端执行 `& "C:\路径\remote-control.exe" update -y`，升完后即可走界面操作。
- **Windows UAC**：需要提升权限时，由有权的人员在目标电脑本地批准。服务运行、屏幕上出现提示，都不代表已批准。

### 各平台的本机检查

- **Windows**：在程序所在目录用 PowerShell 执行 `.\remote-control.exe --version`。核对版本与目标后再检查配置文件中的主控、权限和后台启动选项。
- **macOS**：用 `"/Applications/Remote Control.app/Contents/MacOS/remote-control" --version` 核对应用。用户级 LaunchAgent 只负责登录后启动，不授予 TCC 权限。仅观看时在目标 Mac 的 **系统设置 → 隐私与安全性 → 录屏与系统录音** 授权；需要键鼠输入才开启 **辅助功能**。系统提示需重新打开时，请退出并重新打开应用。
- **Linux 桌面**：用 `remote-control --version` 核对已安装的版本。现代桌面包的 Wayland 画面采集依赖 PipeWire 和桌面 Portal；共享来源由目标会话选择。会话关闭或拒绝共享时，应由本机用户重新授权。legacy 桌面包仅支持 X11 被控。
- **Linux 无头**：便携包解压后可用 `./remote-control --help` 核对可用子命令；此包不提供图形桌面或屏幕采集。若由 systemd 管理，请核对实际单元、运行用户与状态；systemd 显示运行不等于有桌面或有桌面授权。

---

## 四、参考与速查

### 连接相关的 4 种标识

| 名称 | 格式 | 用途 | 有效期与限制 |
| --- | --- | --- | --- |
| **中转码** | `rcr1…` | 加入自建中转 | 长期有效，所有设备共用 |
| **连接码** | `rc1…` | 临时连接单台电脑（`remote-control code`） | 1 小时，单次有效 |
| **批量码** | `rcb1…` | 主控端批量装机自动入组（`code --batch`） | 默认 24 小时 / 50 台，可随时作废 |
| **设备 ID** | 64 位字母数字 | 电脑永久身份，用于 `revoke` 或命令行指定目标 | 永久不变 |

### `deploy.toml` 配置示例

```toml
# 显示名称，留空默认用计算机名
name = "Lab-PC-01"

# 推荐填批量码（rcb1…），上线后自动入组；64 位设备 ID 仅开启本机免确认（仅同局域网自动发现或主控已有该设备记录时可用）
allow = [
  "rcb1..."
]

# 自建中转（跨网部署时保留）
relays = [
  "rcr1..."
]
relay_primary = true

# 示例不授予锁屏控制或 AI 管理权限，请逐项核对
public_relays = false
lan_visible = true
boot_online = true
lock_control = false
stay_awake = true
host_only = true
ai_admin = false

# 部署动作
install_service = true
open_lobby = false
```

### 运维命令速查

```powershell
# 身份与连接码
remote-control.exe id
remote-control.exe code [--json]
remote-control.exe code --batch [--ttl 24] [--max-devices 50] [--json]
remote-control.exe code --batch --revoke

# 部署与配置
remote-control.exe deploy --config .\deploy.toml [--no-service]
remote-control.exe set relay rcr1… public off host-only on allow <rcb1…>
remote-control.exe set revoke <旧主控ID>

# 后台服务与升级
remote-control.exe install-service / uninstall-service / service-status
remote-control.exe update --check
remote-control.exe update -y

# 远程管理（脚本批量调用）
remote-control.exe ctl admin-get-config <目标设备ID>
remote-control.exe ctl admin-set-config <目标设备ID> "host_only=1\nstay_awake=0"
remote-control.exe ctl admin-check-update <目标设备ID>
remote-control.exe ctl admin-trigger-update <目标设备ID>
```

### 常见问题

| 问题 | 原因 | 处理方式 |
| :--- | :--- | :--- |
| 部署后主控列表没出现该电脑 | 批量码过期/满额/已作废，或跨网漏填 `rcr1…` 中转码 | 主控重新生成批量码，并确认配置含自建中转码 |
| 远程管理提示「无权限」 | 目标电脑没有授权当前主控 | 在目标电脑核对主控身份与现有授权；若不需要后台管理，保留拒绝，不要为消除提示而扩大权限 |
| 克隆后的电脑互相顶下线 | 系统母盘打包了 `device.key` | 删除 `%APPDATA%\remote-control\device.key` 后重启服务 |
| 在线但无版本号、远程管理超时 | 对方仍为旧版本 | 在远程终端执行一次 `remote-control.exe update -y` |
| 本机隔离测试不想影响现有服务 | 默认共用 `%APPDATA%\remote-control\device.key` | 加 `--key C:\Temp\test\device.key`（部署加 `--no-service`，大厅加 `--own-node`） |
