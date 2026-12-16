---
lang: zh-cn
chapterSlug: quick-start
chapter: 0
part: start
title: "从下载到第一次使用 Agent"
subtitle: "在测试服务器或团队服务器上注册，申请共享 Agent 或创建本地 Agent，再用一段会议记录试试第一次对话。"
description: "入门手册，介绍如何下载和安装 Hagency Desktop、注册账号、向资源池申请 Agent、启用消息响应，在私聊和团队房间里完成任务。"
readingMinutes: 5
tags: [下载与注册, 资源池申请, 第一次对话]
screenshots: [desktop-agent-manager, workspace-chooser-zh]
---

Hagency 把能在聊天里帮你完成任务的 AI 助手叫作 **Agent**。如果已有团队账号，请先向同事确认服务器地址。

已经登录？可以[向团队申请 Agent](#3-向资源池申请-agent)，或用自己的模型账号[创建本地 Agent](#用自己的模型账号创建本地-agent)。已有可用的 Agent？跳到[第一次对话](#5-发送第一条任务)。

## 1. 下载并安装

打开 [Hagency Desktop 发布页](https://github.com/hagency-org/hagency-desktop/releases)，找到团队推荐的版本，展开 **Assets**，按电脑类型下载。

- **Mac（苹果芯片）** 下载 `hagency-desktop-macos-arm64.dmg`。打开镜像，将 Hagency Desktop 拖到「应用程序」，再从那里启动。
- **Windows（64 位，Intel 或 AMD）** 下载 `hagency-desktop-windows-amd64.exe`，双击安装，按提示打开应用。

如果没有适合你电脑的安装包，请向团队确认支持的平台。「Source code」是给开发者的源码包。

## 2. 注册账号并登录

先确认资源所有者或管理员发给你的服务器地址。**已有测试账号可以直接登录**，无需再注册。两台测试服务器的账号和资源池各自独立。请只在测试服使用示例资料。

**测试服 1**（下文截图使用这台服务器）

```text
https://hagency1.meldry.com/
```

**测试服 2**（账号在这台服务器时使用）

```text
https://hagency2.meldry.com/
```

在 Desktop 的「选择你的 Hagency 服务器」页面粘贴地址，点 **继续**。核对「当前服务器」，地址有误可以点 **修改**。点下方截图可放大查看。

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-entry.png" data-screenshot><img src="../../images/screenshots/preview-entry.png" width="1280" height="800" alt="Desktop 服务器地址输入框" loading="lazy"></a>
  <figcaption>复制完整地址，再点「继续」。</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-methods.png" data-screenshot><img src="../../images/screenshots/preview-methods.png" width="1280" height="800" alt="登录页面的单点登录和注册入口" loading="lazy"></a>
  <figcaption>已有账号用单点登录，需要注册时点下方的「注册账号」。</figcaption>
</figure>
</div>

**已有账号**，点 **使用单点登录继续**，在浏览器里输入这台服务器的用户名和密码。核对浏览器自动填入的用户名，登录后直接跳到下方的「完成授权」。

**需要自行注册时**，点 **注册账号**，浏览器会打开 Pasion 的 **Create account** 页面。

1. 填写用户名和能收信的邮箱，手机号可选。输入两次新密码，点 **Create account**。
2. 在下一页输入邮件里的 6 位验证码，点 **Verify**。若提示设置显示名，填好后点 **Continue**，也可以点 **Skip** 稍后再设。

<figure class="guide-shot registration">
  <a class="screenshot-open" href="../../images/screenshots/preview-registration.png" data-screenshot><img src="../../images/screenshots/preview-registration.png" width="1393" height="1741" alt="Pasion 注册页的用户名、邮箱和密码输入框" loading="lazy"></a>
  <figcaption>注册表单示例。请按所选服务器的要求完成验证。</figcaption>
</figure>

**完成授权**。如果注册后没有返回客户端，回到 Desktop 点 **使用单点登录继续**。保持 Desktop 打开，在浏览器中核对应用名为 **Hagency Desktop**，确认账号无误后点 **Allow**。回到 Desktop，看到左侧的 **聊天** 和 **Agent** 就已登录。

没有「注册账号」？先核对服务器地址。团队可能关闭了自行注册，请联系管理员开通账号。没收到验证邮件时，先核对邮箱并查看垃圾邮件，再等倒计时结束点 **Resend code**。

登录后，建议在 **设置 → 账号 → 加密与恢复 → 设置恢复** 中保存恢复密钥，以便换设备后找回加密聊天记录。

## 3. 向资源池申请 Agent

资源池是其他人共享的模型额度。向池里申请一个 Agent 后，任务会在资源所有者的电脑上运行，你的电脑无需安装模型工具。

**先确认申请资格**。请把自己的完整账号（例如 `@xiaolin:hagency1.meldry.com`）发给资源所有者，确认池名和模型。所有者发布资源池时把你加入可申请名单。如果服务器要求准入审批，还要等管理员批准这个池接入。加入名单后，你就可以提交申请，这一步不会分配额度。

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-welcome.png" data-screenshot><img src="../../images/screenshots/preview-welcome.png" width="1280" height="800" alt="登录后聊天列表和打开 Agent 按钮" loading="lazy"></a>
  <figcaption>新账号的聊天列表可能是空的。点「打开 Agent」。</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-agent-manager.png" data-screenshot><img src="../../images/screenshots/preview-agent-manager.png" width="1280" height="800" alt="Agent 管理者首页的浏览资源池按钮" loading="lazy"></a>
  <figcaption>点右侧「浏览资源池」，或切到上方的「资源池」。</figcaption>
</figure>
</div>

1. 在欢迎页点 **打开 Agent**，或点左侧 **Agent**。如果要选择工作台，在 **Agent 管理者** 旁点 **进入**。已经在其他工作台时，点右上角角色菜单切换。进入后右上角显示 **申请者**。[查看界面截图](#interface-previews)
2. 点 **浏览资源池**，也可以直接打开 **资源池** 标签。按池名或所有者搜索，筛选 **可申请**，核对所有者后点 **申请 Agent**。

若显示 **可申请 0**，点 **显示全部资源池** 查看原因。若显示「所有者尚未发布」，请所有者发布资源池并向你的账号开放，再点右上角刷新。也可以先[创建本地 Agent](#用自己的模型账号创建本地-agent)。

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-open-pools.png" data-screenshot><img src="../../images/screenshots/preview-open-pools.png" width="1280" height="800" alt="资源池页面筛选可申请后没有匹配结果" loading="lazy"></a>
  <figcaption>上方「添加 Agent」使用本机账号。下方列表才是向他人申请共享额度的入口。</figcaption>
</figure>

**填写申请表**。第一次只做文字整理，可以这样填。

| 表单项 | 填写示例 |
| --- | --- |
| Agent 名称 | 会议助手 |
| 说明 | 把会议记录整理成待办，标出负责人和期限。 |
| 能力 | 从池里提供的选项中选择，例如「文档」。 |
| Token 额度 | Token 是计算模型用量的单位。请按「本次申请上限」填写。显示「每期 Token 额度」时，核对重置日期。 |

以每月共享 `30000` Token、单个 Agent 每月上限 `10000` Token 的池为例，首次试用可以在额度栏填 `1000`。如果页面显示的本次上限更低，请按页面上限调整，或向所有者确认下次重置时间。

点 **提交给资源 owner**，再打开 **我的 Agent → 会议助手**。看到「等待资源 owner 审批」就表示已提交，无需重复申请。服务器管理员负责资源池准入，资源所有者审批你的 Agent 申请。

## 4. 获批后启用消息响应

回到 **我的 Agent**，打开「会议助手」并刷新。根据当前状态继续。

- **已批准，正在等待设备确认或验证会话**。先等资源所有者的电脑联网并分配额度。如果长时间没有变化，请对方检查托管状态和剩余额度。
- **会话已验证**。打开 **消息响应**，点 **启用消息响应**。已显示「已启用消息响应」就可以直接去聊天。

## 用自己的模型账号创建本地 Agent

本地 Agent 使用你自己电脑上的模型账号和额度，无需等资源池审批。如果共享 Agent 已经能用了，可以直接去[发送第一条任务](#5-发送第一条任务)。

1. 在这台电脑上安装并登录团队支持的编程工具，例如 Codex 或 Claude Code。打开 Desktop 的 **Agent → 资源托管**，核对当前账号。首次使用点 **设置托管**，按提示授权。若显示 **启动托管服务**，点它并等服务就绪。
2. 回到 **Agent 管理者 → 资源池**，在「这台电脑」下点 **添加 Agent**。也可以从 **我的 Agent → 添加本地 Agent** 进入。点 **新建本地 Agent**，在 **智能体名称** 中填「本地会议助手」。
3. 在 **编码智能体** 中选择已登录的工具。如果出现 **连接我的本地账号**，先确认账号再连接。在 **本地模型或 Octos 配置** 中选择可用项，推理强度可保留默认值。列表为空时点 **刷新可用模型**。
4. 点 **创建本地 Agent**，等待私聊建立。打开 **服务运行**。看到 **停止处理消息** 表示服务已启动，不用再点。若显示 **开始处理消息**，点一次并等私聊显示「已启用」。
5. 回到 **Agent** 标签，确认「执行设备」显示 **本机**，点 **打开私聊**。

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-local-agent.png" data-screenshot><img src="../../images/screenshots/preview-local-agent.png" width="1280" height="800" alt="创建本地 Agent 的名称、编码智能体和模型选项" loading="lazy"></a>
  <figcaption>示例用的是本机已登录的 Codex。模型列表因账号而异，整理会议记录可以关闭「联网搜索」。</figcaption>
</figure>

没有「添加本地 Agent」？先检查[这台电脑是否正在托管当前账号](../04-local-hosting-and-clis/)。详细设置见[创建个人助手](../05-create-first-agent/)。

## 5. 发送第一条任务

回到左侧 **聊天**，按名称找到「会议助手」或「本地会议助手」的原始会话。只有你和 Agent 时，直接复制并发送这段示例，无需先建项目或群聊。

```text
请把下面的会议记录整理成三行待办表，列出事项、负责人和期限。
没有确定的信息写「待定」。
小林周三前交初稿，小周周五前完成校对。发布人和发布日期还没定。
```

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-chat.png" data-screenshot><img src="../../images/screenshots/preview-chat.png" width="1280" height="800" alt="本地会议助手在私聊中返回三行待办表" loading="lazy"></a>
  <figcaption>检查第三行。会议记录没有指定谁负责发布，也没有给出日期，这两格都应该是「待定」。</figcaption>
</figure>

接着在同一会话里发「请把前两项写成一句能直接发到群里的提醒，保留人名和期限。」核对内容后就可以复制回复发给同事。

下次从 **聊天** 打开同一会话即可继续。想让同事一起用？先加入团队的 **Agent 空间** 和目标聊天室，再从 **聊天信息 → 成员 → 添加 Agent** 选中「会议助手」。在群里输入 `@`，从候选列表选中它，再写任务并发送。

## 遇到问题怎么办？

| 情况 | 下一步 |
| --- | --- |
| 搜不到资源池 | 清除筛选，核对登录账号和服务器。请所有者检查是否已发布、通过所需的管理员审批，并将你的账号加入可申请名单。 |
| 提交时断网，结果不确定 | 先回「我的 Agent」检查原申请。按提示恢复原请求，避免重复提交。 |
| 申请被拒绝或额度分配未成功 | 和所有者确认可用额度，再按提示减少申请量或改选其他池。 |
| 启用后没有回复 | 在 **消息响应 → 查看任务记录** 看任务是否开始，再检查 **额度**。群聊里确认已从候选列表选中 Agent。若设备离线，请资源所有者检查。 |

## 接下来可以做什么？

- **分享额度**。想让同事也能申请 Agent，请看[创建和发布资源池](../10-resource-pools/)。
- **继续协作**。了解怎样[追加指令、停止任务与导出回答](../08-daily-agent-collaboration/)。
