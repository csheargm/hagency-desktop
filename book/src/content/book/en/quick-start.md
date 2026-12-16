---
lang: en
chapterSlug: quick-start
chapter: 0
part: start
title: "From download to your first Agent task"
subtitle: "Sign up on a test server or your team’s server, request a shared Agent or set up a local one, and try a first chat using sample meeting notes."
description: "Download and install Hagency Desktop, create an account, request an Agent from a resource pool, enable message responses, and use your Agent in a private chat or team room."
readingMinutes: 10
tags: [Download and sign up, Resource pools, First chat]
screenshots: [desktop-agent-manager, workspace-chooser-zh]
---

In this walkthrough you will ask an AI assistant (an **Agent**) to turn meeting notes into a task list in chat. Start by choosing who provides the model allowance.

- **Your team provides it.** Ask for the server address and the resource owner’s contact details. After signing in, [request a shared Agent](#3-request-an-agent-from-a-pool). You can skip installing model tools on your computer.
- **You provide it.** If you are already signed in to a tool such as Codex or Claude Code on this computer, sign in to Hagency and [create a local Agent](#create-a-local-agent-with-your-own-model-account).

Already applied? [Check progress and enable replies](#4-enable-message-responses). Already have an Agent? [Send your first task](#5-send-your-first-task).

## 1. Download and install Desktop

Open the [Hagency Desktop releases page](https://github.com/hagency-org/hagency-desktop/releases). Find the version your team recommends, expand **Assets**, and choose the file for your computer.

- **Mac with Apple silicon** — Download `hagency-desktop-macos-arm64.dmg`. Open the disk image, drag Hagency Desktop into Applications, and open it from there.
- **64-bit Windows on Intel or AMD** — Download `hagency-desktop-windows-amd64.exe`. Double-click the installer and follow the prompts to open the app.

If neither file matches your computer, check with your team about supported platforms. The “Source code” archives are for developers.

## 2. Create an account and sign in

### Choose the right server

Use the server specified by the resource owner or administrator. **If you received a test account, sign in directly.** Each test server has its own accounts and resource pools. Use sample data only.

**Test server 1** (shown in the screenshots)

```text
https://hagency1.meldry.com/
```

**Test server 2** (for accounts on this server)

```text
https://hagency2.meldry.com/
```

Paste the address in Desktop under **Choose your Hagency server** and click **Continue**. Check the server name and click **Edit** to correct it. Click any screenshot to enlarge it.

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-entry.png" data-screenshot><img src="../../images/screenshots/preview-entry.png" width="1280" height="800" alt="Server address field in Desktop" loading="lazy"></a>
  <figcaption>Paste one server address and click Continue.</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-methods.png" data-screenshot><img src="../../images/screenshots/preview-methods.png" width="1280" height="800" alt="Single sign-on and account creation options" loading="lazy"></a>
  <figcaption>New users can register below the green sign-in button.</figcaption>
</figure>
</div>

### Sign in or register

**Already have an account?** Click **Continue with single sign-on** and enter your username and password for this server. Check any username your browser fills in, then skip to **Approve access** below.

**Need to register?** Click **Create an account**. Your browser opens the Pasion **Create account** page.

1. Choose a username and enter an email address you can access. The phone number is optional. Enter a new password twice and click **Create account**.
2. Enter the six-digit code sent by email and click **Verify**. If prompted, enter a display name and click **Continue** or choose **Skip** to set it later.

<figure class="guide-shot registration">
  <a class="screenshot-open" href="../../images/screenshots/preview-registration.png" data-screenshot><img src="../../images/screenshots/preview-registration.png" width="1393" height="1741" alt="Pasion sign-up form with username, email and password fields" loading="lazy"></a>
  <figcaption>Sample registration form. Follow the verification steps on your server.</figcaption>
</figure>

### Approve access

1. Keep Desktop open. If registration leaves you on the account home page, return to Desktop and click **Continue with single sign-on**.
2. Check that the browser asks you to authorize **Hagency Desktop** for the correct account. For example, `xiaolin` on test server 1 should see `@xiaolin:hagency1.meldry.com`. Keep this full ID for requesting access. If the browser selected another account, switch accounts before approving.
3. Click **Allow**. When the browser confirms authorization, return to Desktop. **Chats** and **Agent** on the left mean you are signed in. A new account may have an empty chat list.

Can’t see **Create an account**? Check the server address. If self-registration is closed, ask the administrator for an account. If the email hasn’t arrived, check the address and your spam folder. Once the countdown ends, click **Resend code**.

Once signed in, open **Settings → Account → Encryption and recovery → Set up recovery** and save your recovery key so you can restore encrypted chats on a new device.

## 3. Request an Agent from a pool

A resource pool shares a team’s model allowance. You request an Agent from an existing pool. Tasks run on the owner’s device, so all you need on your computer is Desktop.

### Ask the owner to add you to the list of eligible applicants

Send your **full account ID** to the resource owner. Ask which model and owner to look for. Adapt this message to your team.

> Please add `@xiaolin:hagency1.meldry.com` to this month’s list. I’d like a meeting assistant with document access and 1,000 tokens per month. Which pool and model should I look for?

The [owner adds you in the pool details](../10-resource-pools/#add-someone-to-an-existing-pool). Your server may also require an administrator to admit the pool. **Being listed lets you apply.** The owner reviews the allowance for your Agent after you submit the form.

### Open the request page from Chats

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-welcome.png" data-screenshot><img src="../../images/screenshots/preview-welcome.png" width="1280" height="800" alt="Welcome screen with Open Agent" loading="lazy"></a>
  <figcaption>An empty chat list is normal. Click Open Agent.</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-agent-manager.png" data-screenshot><img src="../../images/screenshots/preview-agent-manager.png" width="1280" height="800" alt="Browse resource pools on the Agent manager home screen" loading="lazy"></a>
  <figcaption>Click Browse resource pools or use the Pools tab.</figcaption>
</figure>
</div>

1. Click **Open Agent** on the welcome screen or **Agent** on the left. If asked to choose a workspace, click **Open** next to **Agent manager**. To switch from a different workspace, use the role menu at the top right. Check that it says **Applicant**. [See the workspaces](#interface-previews).
2. Click **Browse resource pools** or open the **Pools** tab. The **This computer** section is for local Agents. You can still request shared capacity in the list below if the local option is unavailable.

### Find a pool you can use

1. Open **All** next to the filter and select **Open**. In this example, 3 of 8 pools accept requests from this account. The counts change with your account and search terms.
2. Enter the pool name the owner gave you, such as `Codex Test`, and click **Search**. You can also search by owner. Check the owner, capabilities and per-Agent limit, especially if several pools have similar names.
3. Click **Request** on the right. Verify the pool name and the owner’s full ID at the top of the **Request Agent** form. This example uses a pool that offers the Documentation capability.

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-pool-filter.png" data-screenshot><img src="../../images/screenshots/preview-pool-filter.png" width="560" height="652" alt="Expanded pool filter with 8 total, 3 open, 0 requested and 5 not open" loading="lazy"></a>
  <figcaption>Choose Open (可申请) to start a request. Requested (已申请) shows pools your Agents have requested or used.</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-pool-request.png" data-screenshot><img src="../../images/screenshots/preview-pool-request.png" width="413" height="273" alt="The search returns one open pool with a Request button on the right" loading="lazy"></a>
  <figcaption>Look on the right for Request (申请 Agent). Here 0.03 M is the pool total and 0.01 M is the per-Agent limit.</figcaption>
</figure>
</div>

**Can’t find your pool?** Click **Clear**, select **All** and refresh at the top right. If the count stays at zero, see [No open pools](#no-open-pools).

### Name the Agent and choose a capability

- **Agent name**. Enter `Meeting Assistant` (会议助手 in the screenshots). Use this name to find the conversation later.
- **Instructions**. Try “Turn meeting notes into tasks with owners and deadlines.”
- **Capabilities**. Select **Documentation**. A check mark shows the option is selected. Available capabilities depend on the pool.

### Request 1,000 tokens per month

Tokens measure model usage. **Check the unit beside the number.** The screenshots show M for millions, so `1 M = 1,000,000 tokens`.

1. Under **Tokens per period**, check **Request limit**. Here `0.01 M` means 10,000 tokens.
2. Enter `0.001` in **Requested tokens** when the unit is **M**. You can also click **10%** here and check that the field reads `0.001 M`. The percentage uses the current request limit, which varies between pools. **Do not enter 1000 in a field marked M.**
3. Scroll down to check the period, time zone, first reset and renewal policy. This example renews automatically each calendar month in Shanghai time. Unused tokens expire. If you run out early, the Agent pauses.

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-request-form.png" data-screenshot><img src="../../images/screenshots/preview-request-form.png" width="560" height="608" alt="Meeting Assistant with instructions, Documentation selected and 0.001 M in the amount field" loading="lazy"></a>
  <figcaption>At the top, choose only the capabilities you need. Look for the M next to the amount.</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-request-submit.png" data-screenshot><img src="../../images/screenshots/preview-request-submit.png" width="560" height="642" alt="10% of the 0.01 M limit gives 0.001 M, followed by the renewal policy and submit button" loading="lazy"></a>
  <figcaption>Scroll down for the presets, reset date and submit button. Here 0.001 M means 1,000 tokens each month.</figcaption>
</figure>
</div>

### Submit once and track the request in My Agents

Click **Submit to resource owner** once. Let the page finish loading. When you see **Awaiting approval**, you can leave the page. If the connection drops, check **Agent → My Agents** first. If the previous submission is unconfirmed, follow the recovery prompt to keep the original request and conversation.

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-request-list.png" data-screenshot><img src="../../images/screenshots/preview-request-list.png" width="560" height="334" alt="My Agents lists one Meeting Assistant awaiting approval for 1000 tokens" loading="lazy"></a>
  <figcaption>Find the name in the Agent tab. Select the row to view the request.</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-request-pending.png" data-screenshot><img src="../../images/screenshots/preview-request-pending.png" width="560" height="672" alt="Meeting Assistant awaiting approval with a 1000 token allowance from Codex Test" loading="lazy"></a>
  <figcaption>Check the status at the top and the allowance and pool below. A pause notice can appear while approval is pending.</figcaption>
</figure>
</div>

If you need to follow up, send the **resource owner** the pool name, Agent name and allowance per period. The [owner reviews this request](../10-resource-pools/#review-the-request-as-the-resource-owner). The server administrator only handles pool admission.

## 4. Enable message responses

### Check approval, capacity and conversation status

After the owner approves, the hosting device still needs to allocate the allowance and verify the conversation. These steps can finish at different times. This is the **owner’s view** immediately after approval.

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-owner-approved.png" data-screenshot><img src="../../images/screenshots/preview-owner-approved.png" width="440" height="174" alt="Owner approval for 0.001 M with a notice that device confirmation is pending" loading="lazy"></a>
  <figcaption>The green approval confirms the decision. Keep the hosting computer online and wait for capacity confirmation. No second approval is needed.</figcaption>
</figure>

As the **applicant**, open **Agent → My Agents → Meeting Assistant** and refresh at the top right.

- **Awaiting approval.** The owner may still be reviewing the request. Check that you are both looking at the same Agent and refresh.
- **Approved · setting up** or **waiting for capacity confirmation**. Ask the owner to check that the hosting computer is online and the hosting service is running.
- **Capacity given · verifying conversation**. Keep the original chat and wait for verification to finish.

### Verify the allowance and find message responses

When the status says **Approved**, look for **Budget** and **Message responses** at the top of the Agent details.

1. Check the allowance per period and the pool near the bottom of the page. This example shows `1000 token` and `Codex Test`. Use the exact figure here if the summary reads `<0.01 M`.
2. Click **Budget** to view the approved limit and the remaining amount reported by the execution device. **Not observed** means the device’s remaining capacity is unknown. This example uses a fixed monthly allowance with no top-ups during the period.

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-agent-ready.png" data-screenshot><img src="../../images/screenshots/preview-agent-ready.png" width="560" height="694" alt="Approved Meeting Assistant with Budget and Message responses links and 1000 tokens per period" loading="lazy"></a>
  <figcaption>Check the amount under Budget (额度). Open Message responses (消息响应) to see if the Agent accepts messages.</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-agent-quota.png" data-screenshot><img src="../../images/screenshots/preview-agent-quota.png" width="560" height="556" alt="The allowance page shows a 0.001 M limit and no device balance yet" loading="lazy"></a>
  <figcaption>0.001 M is the limit for each period. Wait for the device to report its balance before drawing conclusions about remaining capacity.</figcaption>
</figure>
</div>

### Check that the Agent accepts messages

Return to Meeting Assistant and open **Message responses**. Read the first line below the Agent name.

- **Message responses not enabled**. Wait for conversation verification, then click **Enable message responses**. Click **Refresh setting** to confirm.
- **Message responses enabled**. You can move on to chat. Leave **Pause message responses** alone to keep receiving messages.

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-responses.png" data-screenshot><img src="../../images/screenshots/preview-responses.png" width="560" height="514" alt="Message responses enabled for Meeting Assistant, with controls to view task history or pause responses" loading="lazy"></a>
  <figcaption>Responses were already enabled in this example. Execution status describes the process. Click View work history to check an individual task.</figcaption>
</figure>

**Enabled** means the Agent accepts messages. Execution also requires an online hosting device and available capacity. If the process is stopping, a new message can trigger the next run while responses remain enabled.

If you already have a shared Agent, [send your first task](#5-send-your-first-task).

## Create a local Agent with your own model account

If your shared Agent is ready, [send your first task](#5-send-your-first-task). For a local Agent, you’ll use your own model account and allowance on this computer.

1. Install and sign in to a supported coding tool such as Codex or Claude Code. In Desktop, open **Agent → Hosting** and check the account. If prompted, click **Set up hosting** and authorize it. If **Start hosting service** appears, click it and wait until the service is ready.
2. In **Agent manager → Pools**, click **Add** under **This computer**. You can also use **My Agents → Add Local Agent**. Select **New local agent** and enter “Local Meeting Assistant” as the **Agent name**.
3. Under **Coding agent**, choose the tool you signed in to. If **Connect my local account** appears, check the account and connect it. Choose a **Local model or Octos profile** and keep the default reasoning effort. If the list is empty, click **Refresh available models**.
4. Click **Create local agent** and wait for the private chat. Open **Service**. If you see **Stop responding**, the service is already running. If you see **Start responding**, click it once and wait for the chat to show as enabled.
5. Return to the **Agent** tab, check that it runs on this computer and click **Open private chat**.

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-local-agent.png" data-screenshot><img src="../../images/screenshots/preview-local-agent.png" width="1280" height="800" alt="Local Agent creation form with a name, coding agent and model" loading="lazy"></a>
  <figcaption>This example uses Codex on this computer. Available models vary by account. You can turn off live web search for meeting notes.</figcaption>
</figure>

Can’t see **Add Local Agent**? Check that [this computer hosts your current account](../04-local-hosting-and-clis/). For more settings see [Create a personal Agent](../05-create-first-agent/).

## 5. Send your first task

1. Open **Chats** and find the original conversation named Meeting Assistant or Local Meeting Assistant. Check the name at the top. A new chat may only show conversation updates.
2. When it’s just you and the Agent, paste the sample below into the message box. Click the paper plane at the bottom right to send it. Sending a task uses model capacity. You can do this before creating a project or team room.

```text
Turn these meeting notes into a table with three tasks.
Include the task, owner, and deadline. Write “TBD” for anything undecided.
Sam will deliver a draft by Wednesday. Lee will proofread it by Friday.
We haven’t decided who will publish it or when.
```

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-chat-draft.png" data-screenshot><img src="../../images/screenshots/preview-chat-draft.png" width="770" height="544" alt="Unsent meeting notes in the original shared Agent conversation with the paper plane at the bottom right" loading="lazy"></a>
  <figcaption>Before sending, check the conversation title and the text in the message box.</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-chat.png" data-screenshot><img src="../../images/screenshots/preview-chat.png" width="1280" height="800" alt="A local Agent replies with a three-row task table in a private chat" loading="lazy"></a>
  <figcaption>Example reply from a local Agent. The owner and deadline for publishing should both say “TBD” (“待定” in Chinese).</figcaption>
</figure>
</div>

Follow up in the same chat with “Turn the first two tasks into a one-sentence team reminder. Keep the names and deadlines.” Check the reply, then copy it into your team chat.

Next time, reopen the same conversation under **Chats**. To work together, join both the team’s **Agent Space** and the target room. Open **Chat information → Members → Add agent** and select Meeting Assistant. In a shared room, type `@`, pick the Agent from the suggestions, and send your request.

## If you get stuck

### No open pools

Click **Show All Pools**. If the search field still contains text, click **Clear**. Find the pool and read the message next to it.

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-open-pools.png" data-screenshot><img src="../../images/screenshots/preview-open-pools.png" width="1280" height="800" alt="Empty filtered pool list with a link to show all pools" loading="lazy"></a>
  <figcaption>Open 0 means nothing matches this account and filter. Clear the filter before checking the pool status.</figcaption>
</figure>

- **The owner hasn’t published yet.** Ask the owner to confirm publication and any required administrator approval.
- **Not shared with your account yet.** Send the owner your full ID. Have them check the server and this month’s list, then refresh at the top right.
- **Requested.** Look in **Agent → My Agents** for an existing request with the same name and open it to check progress.
- **The pool is missing.** Confirm the server, pool name and owner. If you have your own model account, you can [create a local Agent](#create-a-local-agent-with-your-own-model-account) while you wait.

### The pool is visible but I can’t submit or use an Agent

- **Submit is disabled.** Check the name and capability. Request more than zero and stay within the limit. If the limit needs verification, refresh beside the allowance and check the amount again.
- **The owner declined.** Ask why and check available capacity and allowed capabilities. Once the outcome is clear, decide whether to reduce the amount or choose another pool.
- **Approved but paused.** Check the remaining allowance and reset date. If device confirmation is pending, ask the owner to check that the device is online and hosting is running.
- **Status unavailable after returning from task history.** Select the **Agent** tab and reopen the same Agent under **My Agents**. Click **Message responses → Refresh setting**.
- **No reply after enabling responses.** Check **Message responses → View work history** to see if the task started. In a group chat, select the Agent from the `@` suggestions.

## What can I do next?

- **Share your allowance.** [Create and publish a pool](../10-resource-pools/) so teammates can request their own Agents.
- **Manage a conversation.** Learn how to [follow up, stop a task, and export answers](../08-daily-agent-collaboration/).
