# 批量部署、远程配置与远程升级

在主控电脑上导出一个 `deploy.toml`，把它和程序一起发到被控电脑上运行，就能自动配好并上线；以后改设置、升级也都直接在这边远程操作就行。

几个基本原则：

- **只支持手动升级**：不在后台自动更新，不弹窗打扰。
- **只对免确认设备生效**：远程升级和远程改配置，只允许对方把你设为「我的设备（免确认）」的电脑执行。
- **签名校验 + 失败回滚**：远程升级仍会校验官方 Ed25519 签名与 SHA256；替换、启动或健康检查失败会自动回滚到旧版本。

---

## 一、开启运维界面（默认隐藏）

批量部署界面默认隐藏，需要时用命令行开关（即时生效，不用重启）：

```powershell
remote-control.exe set fleet on     # 显示设置页「远程运维与批量部署」和右键「远程配置」
remote-control.exe set fleet off    # 隐藏界面（命令行 deploy / ctl 照常可用）
```

开启后，设置页会多出下面这组选项：

![远程运维与批量部署设置界面](images/fleet-deploy-settings.png)

> 不开这个开关，依然可以在远控时直接点「立即更新」，或在设备右键菜单点「远程升级」。

---

## 二、新电脑首次部署

### 方式 1：导出 `deploy.toml`（给非技术人员）

1. 主控端打开 **设置 → 远程运维与批量部署**，按需勾选 **仅被控模式** 和 **安装后台服务**，在 **导出批量部署配置** 中点 **导出 `deploy.toml`**。文件放在 `%LOCALAPPDATA%\remote-control\deploy-export`，内含有期限和数量上限的批量入组码；只发给目标设备的管理员。
2. 在被控机上把 `remote-control.exe` 和 `deploy.toml` 放在同一文件夹再运行，或者显式执行 `remote-control.exe deploy --config .\deploy.toml`。不要把给被控机的配置放到主控端程序旁边。
3. 本机应用配置或安装服务完成，不等于主控已经收到入组。主控离线时，保持被控服务运行，连通后会继续尝试。**安装 Windows 服务前，把 EXE 放在仅管理员可写的长期目录（如 `C:\Program Files\Remote Control`）。不要从下载或临时目录安装服务；服务注册后也不要删除或移动此 EXE。**

### 方式 2：PowerShell 一键命令（适合批量装机）

在主控端点击 **复制 PowerShell 命令**，到目标电脑管理员 PowerShell 的程序目录下粘贴执行即可（自动写出配置、安装后台服务并放行防火墙）。

### 方式 3：命令行批量入组

- 主控生成：`remote-control.exe code --batch`，默认有效 24 小时、最多 50 台；可用 `--ttl` 和 `--max-devices` 修改。主控同一时间只保留一个批次，用命令重新生成会替换旧码。
- 被控应用：`remote-control.exe set allow <rcb1…>`，需要后台运行时再安装服务；也可以把码填入目标机 `deploy.toml` 的 `allow`。命令返回成功表示已提交配置，不表示主控已经把设备加进列表。
- 主控停止接受同一批新设备：`remote-control.exe code --batch --revoke`。它不会移除已经入组的设备；要收回某台设备的控制授权，在该被控机撤销主控设备。
- 普通 `code` 仍生成单次连接码。批量码不是远控密码，也不会给予被控机免确认反控主控的权限。批量码不要贴进公开日志、工单或聊天。

### 跨网部署注意

双方必须有一条能找到对方的路线，例如可路由的 LAN／VPN 地址、已启用的公网辅助，或配置正确且双方可用的自建中转。批量码里的中转地址不是私有中转会员凭证，也不会替你开启禁用的公网辅助。

---

## 三、远程升级

### 1. 远控中直接点更新

在被控电脑的 **设置 → 关于** 点 **检查更新 → 立即更新**：下载和校验期间不断连，替换重启时短暂断开，主控端自动重连（最多等 45 秒）。

### 2. 从主控端直接推送升级

- **单台**：在线设备卡片右键（或 `…`）→ **远程升级**；
- **批量**：**设置 → 远程运维与批量部署 → 升级旧版设备**，给所有在线旧版电脑下发更新。

### 3. 旧版本（如 0.57 / 1.0.4）首次升级

旧版禁止远控中点更新，这一次在远控终端里跑一次命令即可，升完之后全部走界面：

```powershell
& "C:\路径\remote-control.exe" update -y
```

### UAC 权限说明

程序放在 `C:\Program Files` 等受保护目录且未装后台服务时，远控中升级无法弹 UAC。新版会在断连前做权限预检并直接提示；建议批量被控机把程序放在仅管理员可写的长期目录，再统一安装后台服务。

---

## 四、统一改中转与远程配置

- **换中转**：在主控端 **设置 → 自建中转** 配好新地址，点 **同步到全部在线设备**。
- **改单台**：设备卡片右键 → **远程配置**，可开关公网中转、局域网发现、开机上线、锁屏控制、插电防休眠、仅被控模式，或把本机中转同步过去。

---

## 五、`deploy.toml` 配置示例

```toml
# 显示名称，不填默认用计算机名
name = "Lab-PC-01"

# 主控列表（64 个十六进制字符的设备 ID、rc1... 连接码或 rcb1... 批量入组码）
allow = [
  "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
]

# 自建中转（rcr1... 中转码或 https://... 地址）
relays = [
  "rcr1..."
]
relay_primary = true

# 开关项（省略按默认）
public_relays = true      # 允许公网中转辅助
lan_visible = true        # 局域网发现
boot_online = true        # 开机自动上线
lock_control = true       # 锁屏控制
stay_awake = true         # 插电防休眠
host_only = true          # 仅被控模式
ai_admin = true           # 允许 AI / CLI 使用 --admin 提权（默认开启，设为 false 可禁用）

# 部署动作
install_service = true    # 安装 Windows 后台服务
open_lobby = false        # 部署完是否打开大厅
```

---

## 六、常用命令速查

```powershell
# 查看本机设备 ID
remote-control.exe id

# 按配置文件部署（--no-service 跳过装服务；--key 隔离测试）
remote-control.exe deploy --config .\deploy.toml

# 本机检查 / 执行更新
remote-control.exe update --check
remote-control.exe update -y

# 后台服务管理
remote-control.exe install-service --allow <64位主控ID>
remote-control.exe uninstall-service
remote-control.exe service-status

# 修改本机设置
remote-control.exe set relay rcr1... public off host-only on fleet on ai-admin off

# 远程设备管理 / 命令 / 传文件 / 界面操控
remote-control.exe devices --json
remote-control.exe exec <设备名或ID> "hostname"
remote-control.exe cp .\file.zip <设备名或ID>:C:\Temp\file.zip --exclude target
remote-control.exe windows <设备名或ID> --filter 记事本 --wait 5
remote-control.exe shot <设备名或ID>
remote-control.exe ui tree <设备名或ID> --hwnd <HWND>

# 远程管理接口（适合脚本批量调用）
remote-control.exe ctl admin-get-config <目标设备ID>
remote-control.exe ctl admin-set-config <目标设备ID> "host_only=1\nstay_awake=0"
remote-control.exe ctl admin-check-update <目标设备ID>
remote-control.exe ctl admin-trigger-update <目标设备ID>
```

---

## 七、常见问题

| 问题 | 原因 | 处理 |
| :--- | :--- | :--- |
| 远程升级或改配置提示「无权限」 | 对方未把本机设为「我的设备」 | 在对方设为「我的设备」，或通过 `deploy.toml` 的 `allow` 授权 |
| 远控点更新提示需要管理员权限 / UAC | 程序在受保护目录且未装后台服务 | 安装后台服务，或移到用户可写目录 |
| 在线但看不到版本号、远程管理超时 | 对方还是旧版本 | 按第三节第 3 条用命令升一次级 |
| 本机临时测新 exe，不想影响现役服务 | 默认共用 `device.key` 和服务 | 加 `--key C:\Temp\test\device.key`（部署加 `--no-service`，大厅加 `--own-node`） |
