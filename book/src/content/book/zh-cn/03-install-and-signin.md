---
lang: zh-cn
chapterSlug: "03-install-and-signin"
chapter: 3
part: part-1
title: "安装、登录与多账号管理"
subtitle: "从选择正确的安装包、通过 Pasion 完成浏览器授权，到多账号数据隔离、端到端加密恢复与常用外观偏好。"
description: "覆盖 macOS/Windows 安装包选择、Pasion OAuth 登录与注册、同机多账号切换隔离、退出登录与加密恢复密钥备份。"
readingMinutes: 7
tags:
  - 安装
  - Pasion 登录
  - 多账号
  - 端到端加密
---

第一次使用？跟着[入门手册](../quick-start/)下载安装、注册账号，再向团队的资源池申请 Agent，完成第一次对话。

Hagency Desktop 采用“一次 Pasion 授权，同时打通 Matrix 聊天与 Agent 管理会话”的登录设计，不再需要手工复制 token 或配置外部机器人脚本。

## 1. 获取与安装客户端

当前版本（`v0.5.0-rc.22`）在 GitHub Releases 提供以下原生安装包与 SHA-256 校验和：

| 平台与架构 | 安装包形式 | 说明 |
| --- | --- | --- |
| **macOS（Apple Silicon / ARM64）** | `.dmg` 安装镜像 | 拖入 `/Applications` 后即可正常运行并注册后台托管服务与系统通知权限 |
| **Windows（x86-64）** | 原生安装程序 | 使用系统凭据管理器保存会话，支持自动发现本机 CLI |
| **Linux / Intel Mac / 移动端** | 暂未提供本版成品安装包 | 如需尝试可参考仓库 `README.md` 从源码构建 |

> **升级提示**：原地升级时请保留原有账号与本地数据目录，这样加密房间的本地密钥和未结算账本记录才能平滑衔接。仅做“设备验证”并不能恢复已经丢失的旧房间密钥。

## 2. 通过 Pasion 完成首次登录

1. 启动 Hagency Desktop，在登录页输入你的 **Hagency Server** 地址（例如 `https://matrix.example.org`），或从最近服务器下拉列表中选择。
2. 点击 **Continue**，客户端会检查服务器元数据并显示 `Checking homeserver…`。
   - 服务器必须声明受支持的 Hagency 协议与 Pasion OAuth 端点；**普通 Matrix 服务器会被明确拒绝**。
   - 非 HTTPS 地址仅允许本机回环地址，带用户名密码或 `?`、`#` 的异常地址会被拦截。
3. 已有账号时，点 **使用单点登录继续（Continue with single sign-on）**。新用户在服务器开放注册时可点 **注册账号（Create an account）**。在默认浏览器中完成 Pasion 注册或登录并授权。
4. 完成登录后，浏览器通过本地 `http://127.0.0.1` 回调把会话交回 Desktop，界面自动进入主工作区。
   - 浏览器授权默认有 **300 秒** 有效期；若中途不想继续，可在客户端弹窗点击 **Cancel** 取消。
   - 如果服务器没有声明支持 `prompt=create`，注册入口会隐藏。请联系服务器管理员开通账号。

## 3. 多账号添加与切换隔离

很多团队成员会同时拥有“资源方主账号”和“项目负责人 / 测试账号”。Hagency Desktop 原生支持在同一台电脑保存多个账号（支持同服务器或跨服务器），但**同一时刻只激活一个界面会话**。

### 添加与切换步骤

- **添加账号**：进入 **设置 → 账号 → 已保存账号（Settings → Account → Saved Accounts）**，点击添加并完成新账号的 Pasion 浏览器登录。添加过程中如果取消或授权失败，原账号会话不受影响。
- **切换账号**：在登录页或 **Settings → Account → Saved Accounts** 点击目标账号即可切换（当前激活账号标有 `· Active`）。左下角账号菜单也会列出其他已保存账号。

### 切换账号时需要注意什么

客户端为每个账号按唯一标识隔离了独立的本地存储、Matrix 加密库、小应用状态和草稿（不会串号）。但结合真机实测，有两点建议务必牢记：

1. **后台托管按账号独立管理**：切换界面账号会清理原账号的私密 UI 状态并关闭旧工作区，但**不等于**自动停止所有后台托管供给；如需彻底停止算力供给，请到 **资源托管（Hosting）** 明确停止。
2. **切回主账号后抽查本机 Agent 状态**：如果主账号在本机运行着多个本地 Agent，在同一窗口切到别的账号再切回后，建议打开对应 Agent 的 **服务运行（Service）** 页确认房间服务状态为 `已启用 / Enabled`；如发现个别 Agent 提示等待重试或需要处理，点击一次 **停止 → 开始处理消息** 即可恢复。
3. **需要同时观察两个账号的画面？** 可以为第二个实例指定完全独立的绝对路径环境变量启动隔离窗口（注意：绝不要在第二个隔离实例里执行 Hosting Setup，以免覆盖正式版的系统守护进程）：

```sh
HAGENCY_DESKTOP_DATA_DIR="/absolute/path/to/profile-b" \
HAGENCY_OWNER_DAEMON_HOME="/absolute/path/to/daemon-b" \
"/Applications/Hagency Desktop.app/Contents/MacOS/hagency"
```

## 4. 退出登录与会话重新授权

- **退出登录**：通过左下角账号菜单 **Log Out** 或 **Settings → Account → Log out** 确认退出。退出只会撤销当前账号会话，本机加密库、恢复索引及其他已保存账号都会保留。
- **会话失效重连**：如果令牌过期或被远程吊销，页面会出现重新授权入口，自动预填原服务器地址。在原生重新登录确认页上，按 `Esc` 可取消，`Tab` 可切换焦点，`Enter` 不会误触发提交。

## 5. 设备验证与端到端加密恢复

Hagency 默认支持 Matrix 端到端加密（E2EE），建议在首次登录后立刻完成恢复密钥备份：

1. 打开 **设置 → 账号 → 加密与恢复（Settings → Account → Encryption and recovery）**。
2. 点击 **Set up recovery**，将恢复密钥保存到安全位置（如密码管理器或离线文件），然后确认 **I saved my key — enable recovery**。
3. 换设备或重装后，在同一页面输入恢复密钥（或选择备份文件）即可恢复房间历史密钥。

> **重要区分**：**设备验证**（比对表情或数字 SAS）证明设备身份可信；**持有房间密钥**决定能否解密历史消息。若设备已验证但仍看到 `Unable to decrypt`，请通过恢复密钥或密钥备份拉取房间密钥。

## 6. 常用偏好与外观设置

打开 **设置 → 偏好设置（Settings → Preferences）**，可以根据习惯快速微调：

- **语言（Language）**：支持简体中文与 English 实时切换，不丢失未发送草稿（所有账号共享该偏好）。
- **外观（App appearance）**：支持浅色（Light）、深色（Dark）、跟随系统（System），以及青色（Teal）/ 紫色（Violet）强调色；也可通过主题工作室导入或导出 `.octotheme` 自定义主题。
- **界面缩放（UI Zoom）**：支持 `Cmd/Ctrl + =` 放大、`Cmd/Ctrl + -` 缩小、`Cmd/Ctrl + 0` 恢复 `100%`，也可直接输入百分比回车生效。
- **多标签与分屏**：开启 **Open each chat in its own tab** 后，可同时打开多个聊天标签并拖拽分屏。
- **后台系统通知**：开启 **Background system notifications** 并授权系统通知后，切到后台会收到提醒。出于隐私保护，系统通知只提示有新动态，**绝不**在锁屏或横幅里暴露聊天正文、发件人或房间名。

## 7. 从源码本地构建（Linux 或开发者自部署）

当前预编译安装包覆盖 macOS ARM64 与 Windows x86-64。如果你需要在其他平台或开发环境中从源码运行（需要 Rust `1.98.0`、CMake 及对应平台原生编译依赖）：

```bash
git clone https://github.com/hagency-org/hagency-desktop.git
cd hagency-desktop
.jit/sources.sh           # 拉取锁定的 Makepad 源码依赖
cargo run --locked --bin hagency
```

> **开发与测试隔离**：源码运行或测试实例请务必传入独立的 `HAGENCY_DESKTOP_DATA_DIR` 与 `HAGENCY_OWNER_DAEMON_HOME`，不要在开发实例内执行 Hosting Setup 覆盖正式安装版的 LaunchAgent。
