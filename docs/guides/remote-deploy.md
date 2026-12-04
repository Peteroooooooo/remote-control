# 批量部署、远程配置与远程升级说明

这份说明面向需要管理多台 Windows 电脑的场景：给新电脑快速装好并绑定主控、统一修改中转服务器、以及直接远程升级。

几个前提先说清楚：

- **只支持手动升级**：不会在后台自动弹更新，也不会打扰正在用电脑的人。
- **只对免确认设备生效**：远程升级和远程改配置，只允许对方把你设为「我的设备（免确认）」的电脑执行。
- **只装官方签名包**：远程触发升级时，被控端仍会校验官方签名和文件哈希；替换或重启服务失败时会自动退回旧版本，不会把电脑升失联。

---

## 一、开启运维界面（默认隐藏）

普通用户平时用不到批量部署，所以这部分界面默认不显示。需要时在命令行打开即可（马上生效，不用重启）：

```powershell
# 打开界面里的「远程运维与批量部署」和右键「远程配置」
remote-control.exe set fleet on

# 用完关掉隐藏（命令行 deploy / ctl 依然可以用）
remote-control.exe set fleet off
```

打开后，设置页会出现下面这组选项：

![远程运维与批量部署设置界面](images/fleet-deploy-settings.png)

> 就算不开这个开关，普通用户依然可以在被远控时直接点「立即更新」，也可以在设备卡片右键点「远程升级」。

---

## 二、给新电脑批量装机（第一次部署）

目标：不用每台电脑手动抄连接码、扫码或点同意，装完直接出现在你的设备列表里。

### 方式 1：导出配置文件发给对方（适合非技术人员）

1. 在你的主控电脑打开 **设置 → 远程运维与批量部署**；
2. 按需勾选 **仅被控模式**（对方只被控、不需要控别人时建议打开）和 **安装后台服务**（支持开机自动上线、锁屏和 UAC 界面控制）；
3. 点 **导出 `deploy.toml`**，会在 `remote-control.exe` 同目录生成配置文件，里面已经自动填好你的设备 ID 和当前中转；
4. 把 `remote-control.exe` 和 `deploy.toml` 放进同一个文件夹发给对方；
5. 对方双击 `remote-control.exe`，配置会自动生效并改名为 `deploy.toml.applied`（以后再打开不会覆盖手动改过的设置）。

### 方式 2：复制 PowerShell 命令（适合机房/批量装机）

1. 在主控电脑点击 **复制 PowerShell 命令**；
2. 在目标电脑上用**管理员身份**打开 PowerShell，进入 `remote-control.exe` 所在目录，直接粘贴回车；
3. 命令会自动写出 `deploy.toml`、安装 Windows 后台服务、放行防火墙、写入中转并绑定你的主控电脑。

### 跨网部署注意

如果新电脑和你的主控电脑不在同一个局域网，且没有配置自建中转，建议把 `deploy.toml` 里的 `allow` 改成主控端的 `rc1…` 连接码（里面自带中转地址），或者在 `relays` 里填上你们共用的自建中转码 `rcr1…`，这样新电脑一上线双方就能互相找到。

---

## 三、远程升级

### 1. 正连着对方桌面时直接点更新

在被控电脑的 **设置 → 关于** 里直接点 **检查更新 → 立即更新**：

- 下载和校验期间不会断连；
- 准备替换文件时画面会短暂断开，主控窗口自动显示「正在重连…」（最多等 45 秒）；
- 对方替换完会自动重启服务并重新打开大厅，几秒后画面自动连回来。

### 2. 不进对方桌面，直接从主控端升级

- **升单台**：设备列表里可以看到在线电脑的版本号，右键卡片（或点 `…`）选 **远程升级**；
- **升多台**：在设置页的 **远程运维与批量部署** 里点 **升级旧版设备**，一次给所有在线的旧版电脑下发更新。

### 3. 旧版本（如 0.57 / 1.0.4）第一次升级

旧版本里还写着“远控中禁止更新”，所以从旧版升到新版的**这一次**，在远控终端里执行一次命令即可：

```powershell
& "C:\路径\remote-control.exe" update -y
```

装了后台服务的电脑会自动重启服务上线；没装服务的电脑跑完再启动一下 `remote-control.exe`。升完这一次后，以后全部在界面点按钮就行。

### 关于 UAC 弹窗的提醒

如果程序放在 `C:\Program Files` 这类需要管理员权限的目录，且没有安装后台服务，远控中升级会弹出 UAC 确认框导致没人点。新版会在断连前提前检查权限，遇到这种情况会直接提示，不会贸然断连。建议批量被控电脑统一安装后台服务，或者把程序放在当前用户有写权限的目录。

---

## 四、统一改中转和远程配置

- **换了中转服务器**：先在主控电脑的 **设置 → 自建中转** 配好新地址，再点 **同步到全部在线设备**，所有在线电脑会自动同步过去，不用挨台连进去改。
- **改单台电脑的设置**：在设备卡片右键点 **远程配置**，可以直接开关对方的公网中转、局域网发现、开机上线、锁屏控制、插电防休眠、仅被控模式，也可以顺手勾选把本机中转同步过去。

---

## 五、`deploy.toml` 配置示例

```toml
# 设备显示名称，不填默认用 Windows 计算机名
name = "Lab-PC-01"

# 允许免确认控制本机的主控列表，填 64 位设备 ID 或 rc1... 连接码
allow = [
  "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
]

# 自建中转列表，填 rcr1... 中转码或 https://... 地址
relays = [
  "rcr1..."
]

# 是否把第一个中转设为首选
relay_primary = true

# 常用开关（不写就按默认来）
public_relays = true      # 允许公网中转辅助
lan_visible = true        # 允许局域网发现
boot_online = true        # 开机自动上线
lock_control = true       # 锁屏时允许控制
stay_awake = true         # 插电时不休眠
host_only = true          # 仅被控模式（隐藏主控入口）

# 部署动作
install_service = true    # 自动安装 Windows 后台服务
open_lobby = false        # 部署完是否打开大厅窗口
```

---

## 六、常用命令速查

```powershell
# 查看本机设备 ID
remote-control.exe id

# 按配置文件批量部署（加 --no-service 可跳过装服务；加 --key 可隔离测试）
remote-control.exe deploy --config .\deploy.toml

# 本机检查/执行更新
remote-control.exe update --check
remote-control.exe update -y

# 后台服务安装、卸载、状态
remote-control.exe install-service --allow <64位主控ID>
remote-control.exe uninstall-service
remote-control.exe service-status

# 命令行修改本机设置（可一次写多个）
remote-control.exe set relay rcr1... public off host-only on fleet on

# 查看设备列表、远程执行命令、传文件
remote-control.exe devices
remote-control.exe exec <设备名或ID> "hostname"
remote-control.exe cp .\file.zip <设备名或ID>:C:\Temp\file.zip

# 命令行直接调远程管理接口（适合写脚本）
remote-control.exe ctl admin-get-config <目标设备ID>
remote-control.exe ctl admin-set-config <目标设备ID> "host_only=1\nstay_awake=0"
remote-control.exe ctl admin-check-update <目标设备ID>
remote-control.exe ctl admin-trigger-update <目标设备ID>
```

---

## 七、常见问题

| 遇到的问题 | 原因 | 怎么处理 |
| :--- | :--- | :--- |
| 远程升级或改配置提示「无权限」 | 对方没把你设为「我的设备（免确认）」 | 在对方设备上把本机改成「我的设备」，或重新用 `deploy.toml` 的 `allow` 授权 |
| 远控点更新提示「需要管理员权限 / UAC」 | 程序在受保护目录且没装后台服务 | 安装后台服务，或把 `remote-control.exe` 移到用户可写目录 |
| 在线但看不到版本号，远程管理超时 | 对方还是旧版本 | 先按上面第三节第 3 条升一次级 |
| 本机想临时测试新 exe，怕影响正在跑的服务 | 默认会共用同一个 `device.key` 和服务 | 启动时加 `--key C:\Temp\test\device.key`（部署加 `--no-service`，开大厅加 `--own-node`） |
