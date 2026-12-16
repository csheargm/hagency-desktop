---
lang: zh-cn
chapterSlug: quick-start
chapter: 0
part: start
title: "从下载到第一次使用 Agent"
subtitle: "在测试服务器或团队服务器上注册，申请共享 Agent 或创建本地 Agent，再用一段会议记录试试第一次对话。"
description: "入门手册，介绍如何下载和安装 Hagency Desktop、注册账号、向资源池申请 Agent、启用消息响应，在私聊和团队房间里完成任务。"
readingMinutes: 10
tags: [下载与注册, 资源池申请, 第一次对话]
screenshots: [desktop-agent-manager, workspace-chooser-zh]
---

这份入门手册带你从安装出发，在聊天里用 AI 助手（**Agent**）把一段会议记录整理成待办表。先确认谁来提供模型额度。

- **团队提供额度**。准备好服务器地址和资源所有者的联系方式。注册后，[申请一个共享 Agent](#3-向资源池申请-agent)，在自己的电脑上无需安装模型工具。
- **自己提供额度**。如果电脑上已经登录了 Codex、Claude Code 等工具，可以在登录 Hagency 后直接[创建本地 Agent](#用自己的模型账号创建本地-agent)。

已提交申请？[查进度并启用消息响应](#4-获批后启用消息响应)。已有可用的 Agent？跳到[第一次对话](#5-发送第一条任务)。

## 1. 下载并安装

打开 [Hagency Desktop 发布页](https://github.com/hagency-org/hagency-desktop/releases)，找到团队推荐的版本，展开 **Assets**，按电脑类型下载。

- **Mac（苹果芯片）** 下载 `hagency-desktop-macos-arm64.dmg`。打开镜像，将 Hagency Desktop 拖到「应用程序」，再从那里启动。
- **Windows（64 位，Intel 或 AMD）** 下载 `hagency-desktop-windows-amd64.exe`，双击安装，按提示打开应用。

如果没有适合你电脑的安装包，请向团队确认支持的平台。「Source code」是给开发者的源码包。

## 2. 注册账号并登录

### 选对服务器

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

### 登录或注册，选其中一种

**已有账号**，点 **使用单点登录继续**，在浏览器里输入这台服务器的用户名和密码。核对浏览器自动填入的用户名，登录后直接跳到下方的「完成授权」。

**需要自行注册时**，点 **注册账号**，浏览器会打开 Pasion 的 **Create account** 页面。

1. 填写用户名和能收信的邮箱，手机号可选。输入两次新密码，点 **Create account**。
2. 在下一页输入邮件里的 6 位验证码，点 **Verify**。若提示设置显示名，填好后点 **Continue**，也可以点 **Skip** 稍后再设。

<figure class="guide-shot registration">
  <a class="screenshot-open" href="../../images/screenshots/preview-registration.png" data-screenshot><img src="../../images/screenshots/preview-registration.png" width="1393" height="1741" alt="Pasion 注册页的用户名、邮箱和密码输入框" loading="lazy"></a>
  <figcaption>注册表单示例。请按所选服务器的要求完成验证。</figcaption>
</figure>

### 完成授权

1. 保持 Desktop 打开。如果注册后浏览器停在账号首页，回到 Desktop，点 **使用单点登录继续**。
2. 在浏览器的授权页核对应用名 **Hagency Desktop** 和完整账号。以测试服 1 的用户 `xiaolin` 为例，应该看到 `@xiaolin:hagency1.meldry.com`。记下这个 ID，申请共享额度时会用到。如果浏览器选错了账号，先换回自己的账号再授权。
3. 点 **Allow**。看到授权完成提示后，切回 Desktop。左侧出现 **聊天** 和 **Agent** 就表示登录成功，新账号暂时没有会话也正常。

没有「注册账号」？先核对服务器地址。团队可能关闭了自行注册，请联系管理员开通账号。没收到验证邮件时，先核对邮箱并查看垃圾邮件，再等倒计时结束点 **Resend code**。

登录后，建议在 **设置 → 账号 → 加密与恢复 → 设置恢复** 中保存恢复密钥，以便换设备后找回加密聊天记录。

## 3. 向资源池申请 Agent

资源池是团队共享的模型额度。你可以向一个已有的池申请一名 Agent。任务在资源所有者的设备上运行，你只需要登录 Desktop。

### 先让所有者把你加入可申请名单

把自己的**完整账号**发给资源所有者，问清楚要找的模型和所有者账号。下面这句话可以直接改了发给对方。

> 请把我加入本月可申请名单。我的账号是 `@xiaolin:hagency1.meldry.com`，想申请一个有文档能力的会议助手，每月需要 1,000 Token。请告诉我池名和模型。

所有者在[资源池详情里添加申请人](../10-resource-pools/#已发布的池如何补加申请人)。如果服务器要求资源准入，还需管理员批准这个池。**加入名单只获得申请资格**。等你提交表单后，资源所有者才会审批这名 Agent 的额度。

### 从聊天进入申请页面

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

1. 在欢迎页点 **打开 Agent**，或点左侧 **Agent**。第一次进入时，在 **Agent 管理者** 旁点 **进入**。已经打开别的工作台时，从右上角的角色菜单切换。右上角显示 **申请者** 就选对了。[查看工作台截图](#interface-previews)
2. 点 **浏览资源池**，或切到上方的 **资源池**。上面的「这台电脑」用来创建本地 Agent。即使显示「不可用」，仍可以在下面的列表中申请共享 Agent。

### 找到能申请的资源池

1. 点「筛选」右侧的 **全部**，选择 **可申请**。图中共有 8 个池，其中 3 个对当前账号开放。数字会随账号、时间和搜索条件变化。
2. 输入所有者给你的池名，例如 `Codex Test`，点 **搜索**。也可以按所有者查找。池名相近时，先核对名称下方的所有者、能力和每个 Agent 的上限。
3. 点目标池右侧的 **申请 Agent**。在表单顶部再核对一次池名和所有者完整账号。示例池提供「文档」能力，适合整理会议记录。

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-pool-filter.png" data-screenshot><img src="../../images/screenshots/preview-pool-filter.png" width="560" height="652" alt="资源池筛选展开，全部 8 个、可申请 3 个、已申请 0 个、未开放 5 个" loading="lazy"></a>
  <figcaption>选「可申请」找新池。想找已经用过的池时，改选「已申请」。</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-pool-request.png" data-screenshot><img src="../../images/screenshots/preview-pool-request.png" width="413" height="273" alt="搜索后只剩一个可申请的资源池，右侧有申请 Agent 按钮" loading="lazy"></a>
  <figcaption>搜索后看列表右侧。图中 0.03 M 是池的总额度，0.01 M 是单个 Agent 每期的上限。</figcaption>
</figure>
</div>

**搜不到目标池？** 点 **清除**，切回 **全部**，再点右上角刷新。若仍是「可申请 0」，请看[没有可申请的资源池](#没有可申请的资源池)。

### 填名称、说明和能力

- **Agent 名称** 填 `会议助手`，之后用这个名字在聊天里找它。
- **说明** 填「把会议记录整理成待办，标出负责人和期限。」写清希望它完成的工作。
- **能力** 选 **文档**。选项取决于资源池。看到勾选标记就表示已经选中。

### 每月申请 1,000 Token 怎么填

Token 是模型用量的计量单位。**先看输入框右侧的单位**。下图用 M 表示百万，`1 M = 1,000,000 Token`。

1. 看 **每期 Token 额度 → 本次申请上限**。示例显示 `0.01 M`，即 10,000 Token。
2. 在 **申请 token** 中填 `0.001`，确认右侧是 **M**。也可以点 **10%**，再检查是否显示 `0.001 M`。百分比按本次上限计算，换一个池时要重新核对。**带 M 的框里不要填 1000**。
3. 向下滚动，核对周期、时区、首次重置时间和续期方式。示例按上海时间每个自然月重置，自动续期。未用完的额度不累积，提前用完后会暂停。

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-request-form.png" data-screenshot><img src="../../images/screenshots/preview-request-form.png" width="560" height="608" alt="申请表填入会议助手、工作说明，文档已勾选，申请额度为 0.001 M" loading="lazy"></a>
  <figcaption>表单上半部分。只勾选任务需要的能力，核对额度框右侧的 M。</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-request-submit.png" data-screenshot><img src="../../images/screenshots/preview-request-submit.png" width="560" height="642" alt="申请上限 0.01 M，选中 10% 后为 0.001 M，下方显示自动续期和提交给资源 owner" loading="lazy"></a>
  <figcaption>向下滚动可看到快捷比例、重置时间和提交按钮。图中的 0.001 M 就是每月 1,000 Token。</figcaption>
</figure>
</div>

### 提交一次，回到「我的 Agent」查进度

点一次 **提交给资源 owner**。等待页面跳转，转圈时不要重复点。看到 **等待审批** 后就可以离开页面。中途断网时，先到 **Agent → 我的 Agent** 查找原申请。如果提示「上次提交结果尚未确认」，按提示恢复原申请，保留已创建的聊天房间。

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-request-list.png" data-screenshot><img src="../../images/screenshots/preview-request-list.png" width="560" height="334" alt="我的 Agent 列表里只有一条会议助手，显示等待审批和 1000 token" loading="lazy"></a>
  <figcaption>在「Agent」标签按名称查找，点「会议助手」这一行看详情。</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-request-pending.png" data-screenshot><img src="../../images/screenshots/preview-request-pending.png" width="560" height="672" alt="会议助手等待审批，详情下方写着每期额度 1000 token、资源池 Codex Test" loading="lazy"></a>
  <figcaption>先看顶部状态，再到「额度」核对每期额度和池名。等待审批时可能同时显示「已暂停」。</figcaption>
</figure>
</div>

申请还在等待时，联系**资源所有者**，告知池名、Agent 名称和每期额度。对方可按[所有者审批步骤](../10-resource-pools/#资源所有者审批这名-agent)处理。无需请服务器管理员再批准一次。

## 4. 获批后启用消息响应

### 分清审批、额度和会话状态

资源所有者点 **批准** 后，托管设备还需要分配额度、验证会话。这几步可能不会同时完成。下面是**资源所有者**刚批准时的画面。

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-owner-approved.png" data-screenshot><img src="../../images/screenshots/preview-owner-approved.png" width="440" height="174" alt="资源所有者已批准 0.001 M，页面同时提示等待资源执行端确认可用额度" loading="lazy"></a>
  <figcaption>看到绿色「已批准」就不用再次批准。保持托管电脑开机联网，等待设备确认额度。</figcaption>
</figure>

回到**申请者**的 **Agent → 我的 Agent → 会议助手**，点右上角刷新。

- **等待审批**。资源所有者还没处理，或页面还没更新。先核对是否是同一条申请。
- **已批准 · 正在准备** 或 **等待资源执行端确认可用额度**。请所有者确认托管电脑已联网，托管服务在运行。
- **已拿到额度 · 正在验证会话**。等会话验证完成，保留原来的聊天房间。

### 核对额度，再打开消息响应

出现 **已批准 · 项目 Agent** 后，详情上方可以看到 **额度** 和 **消息响应** 两个入口。

1. 先看下方的「每期额度」和「资源池」。这里应显示 `1000 token` 和 `Codex Test`。如果摘要只显示 `<0.01 M`，在这里可以看到准确数值。
2. 点上方的 **额度**，进入「额度与追加」。**当前账面上限**是获批的额度，**设备剩余额度**是执行设备上报的余量。显示「尚未记录」时，实际余量仍未知。此例按月固定额度，本期不能追加。

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-agent-ready.png" data-screenshot><img src="../../images/screenshots/preview-agent-ready.png" width="560" height="694" alt="获批的会议助手详情页提供额度和消息响应两个入口，下方显示每期 1000 token" loading="lazy"></a>
  <figcaption>这里已经获批。点「额度」看详情，点「消息响应」检查是否接收消息。</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-agent-quota.png" data-screenshot><img src="../../images/screenshots/preview-agent-quota.png" width="560" height="556" alt="额度与追加页面显示当前账面上限 0.001 M，设备剩余额度尚未记录" loading="lazy"></a>
  <figcaption>0.001 M 是每期上限。设备还没上报余量时，不能据此判断还有多少可用。</figcaption>
</figure>
</div>

### 确认 Agent 会接收消息

回到「会议助手」，点 **消息响应**。看 Agent 名称下方的第一行。

- 显示 **尚未启用消息响应**，等会话验证完成后点 **启用消息响应**，再点 **刷新设置** 核对。
- 显示 **已启用消息响应**，就可以去聊天。下方的 **暂停消息响应** 会关闭接收，保持原样即可。

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-responses.png" data-screenshot><img src="../../images/screenshots/preview-responses.png" width="560" height="514" alt="会议助手已启用消息响应，下方可查看任务记录或暂停消息响应" loading="lazy"></a>
  <figcaption>这次打开时已经启用。下一行「执行状态」单独显示进程状态。要查某条消息有没有执行，请点「查看任务记录」。</figcaption>
</figure>

**已启用**说明 Agent 可以接收消息。实际执行还需要托管设备在线并有可用额度。即使进程显示「正在停止」，只要消息响应仍开启，新消息也能触发下一次执行。

已有共享 Agent 的读者可以直接去[发送第一条任务](#5-发送第一条任务)。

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

1. 打开左侧 **聊天**，按名称找到「会议助手」或「本地会议助手」的原始会话。核对顶部名称，第一次打开时可能只有「会话更新」。
2. 只有你和 Agent 时，直接把下面的示例粘贴到输入框。点右下角的纸飞机发送。发送后会使用模型额度，无需先建项目或群聊。

```text
请把下面的会议记录整理成三行待办表，列出事项、负责人和期限。
没有确定的信息写「待定」。
小林周三前交初稿，小周周五前完成校对。发布人和发布日期还没定。
```

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-chat-draft.png" data-screenshot><img src="../../images/screenshots/preview-chat-draft.png" width="770" height="544" alt="共享会议助手的原始会话，输入框已有待发送的会议记录，右下角有纸飞机按钮" loading="lazy"></a>
  <figcaption>发送前的共享 Agent 会话。确认顶部是「会议助手」，输入框里是要处理的内容。</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-chat.png" data-screenshot><img src="../../images/screenshots/preview-chat.png" width="1280" height="800" alt="本地会议助手在私聊中回复三行待办表" loading="lazy"></a>
  <figcaption>回复示例来自本地会议助手。第三行未指定发布人和日期，这两格都应该写「待定」。</figcaption>
</figure>
</div>

接着在同一会话里发「请把前两项写成一句能直接发到群里的提醒，保留人名和期限。」核对内容后就可以复制回复发给同事。

下次从 **聊天** 打开同一会话即可继续。想让同事一起用？先加入团队的 **Agent 空间** 和目标聊天室，再从 **聊天信息 → 成员 → 添加 Agent** 选中「会议助手」。在群里输入 `@`，从候选列表选中它，再写任务并发送。

## 遇到问题怎么办？

### 没有可申请的资源池

点 **显示全部资源池**。若还留有搜索词，先点 **清除**。按池名找到目标，查看它旁边的提示。

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-open-pools.png" data-screenshot><img src="../../images/screenshots/preview-open-pools.png" width="1280" height="800" alt="切到可申请后没有匹配结果，页面提供显示全部资源池入口" loading="lazy"></a>
  <figcaption>「可申请 0」只说明当前账号在这个筛选条件下没有匹配项。先清除筛选，再确认原因。</figcaption>
</figure>

- **所有者尚未发布**。请所有者确认已发布，若需要管理员准入，再检查审批是否通过。
- **尚未向你的账号开放**。发给所有者完整账号，请对方核对服务器和本月名单。加入后点右上角刷新。
- **已申请**。先看 **Agent → 我的 Agent** 有没有同名申请，打开原记录查看进度。
- **找不到这个池**。核对当前服务器、池名和所有者。等候期间，如果电脑上有自己的模型账号，可以先[创建本地 Agent](#用自己的模型账号创建本地-agent)。

### 能看到池，但提交或使用遇到问题

- **提交按钮是灰色的**。检查名称和能力，确认申请量大于零且不超过本次上限。「待刷新确认」时先点额度旁的刷新，再核对数值。
- **申请被拒绝**。请所有者确认原因、可用额度和允许的能力。原申请已有明确结果后，再决定是否调整申请量或改选其他池。
- **已经批准但仍显示暂停**。先看「额度」中的本期剩余和重置时间。若在等待设备确认，请所有者检查执行设备是否在线、托管服务是否运行。
- **从任务历史返回时看到「未能读取状态」**。点上方 **Agent**，在 **我的 Agent** 里重新打开同名 Agent，再点 **消息响应 → 刷新设置**。
- **启用后没有回复**。打开 **消息响应 → 查看任务记录**，看任务有没有开始。群聊里确认已从 `@` 候选列表选中这名 Agent。

## 接下来可以做什么？

- **分享额度**。想让同事也能申请 Agent，请看[创建和发布资源池](../10-resource-pools/)。
- **继续协作**。了解怎样[追加指令、停止任务与导出回答](../08-daily-agent-collaboration/)。
