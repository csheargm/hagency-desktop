---
lang: en
chapterSlug: quick-start
chapter: 0
part: start
title: "From download to your first Agent task"
subtitle: "Sign up on a test server or your team’s server, request a shared Agent or set up a local one, and try a first chat using sample meeting notes."
description: "Download and install Hagency Desktop, create an account, request an Agent from a resource pool, enable message responses, and use your Agent in a private chat or team room."
readingMinutes: 5
tags: [Download and sign up, Resource pools, First chat]
screenshots: [desktop-agent-manager, workspace-chooser-zh]
---

An **Agent** is an AI assistant you can give tasks to in chat. If you have a team account, ask a teammate for the server address first.

Already signed in? [Request an Agent](#3-request-an-agent-from-a-pool) or [create a local Agent](#create-a-local-agent-with-your-own-model-account). Already have one? [Send your first task](#5-send-your-first-task).

## 1. Download and install Desktop

Open the [Hagency Desktop releases page](https://github.com/hagency-org/hagency-desktop/releases). Find the version your team recommends, expand **Assets**, and choose the file for your computer.

- **Mac with Apple silicon** — Download `hagency-desktop-macos-arm64.dmg`. Open the disk image, drag Hagency Desktop into Applications, and open it from there.
- **64-bit Windows on Intel or AMD** — Download `hagency-desktop-windows-amd64.exe`. Double-click the installer and follow the prompts to open the app.

If neither file matches your computer, check with your team about supported platforms. The “Source code” archives are for developers.

## 2. Create an account and sign in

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

**Already have an account?** Click **Continue with single sign-on** and enter your username and password for this server. Check any username your browser fills in, then skip to **Approve access** below.

**Need to register?** Click **Create an account**. Your browser opens the Pasion **Create account** page.

1. Choose a username and enter an email address you can access. The phone number is optional. Enter a new password twice and click **Create account**.
2. Enter the six-digit code sent by email and click **Verify**. If prompted, enter a display name and click **Continue** or choose **Skip** to set it later.

<figure class="guide-shot registration">
  <a class="screenshot-open" href="../../images/screenshots/preview-registration.png" data-screenshot><img src="../../images/screenshots/preview-registration.png" width="1393" height="1741" alt="Pasion sign-up form with username, email and password fields" loading="lazy"></a>
  <figcaption>Sample registration form. Follow the verification steps on your server.</figcaption>
</figure>

**Approve access.** If registration did not bring you back to Desktop, click **Continue with single sign-on** in Desktop. Keep Desktop open. In the browser check that **Hagency Desktop** is asking for access to the correct account and click **Allow**. When you return to Desktop, look for **Chats** and **Agent** on the left.

Can’t see **Create an account**? Check the server address. If self-registration is closed, ask the administrator for an account. If the email hasn’t arrived, check the address and your spam folder. Once the countdown ends, click **Resend code**.

Once signed in, open **Settings → Account → Encryption and recovery → Set up recovery** and save your recovery key so you can restore encrypted chats on a new device.

## 3. Request an Agent from a pool

A resource pool shares a model allowance. The Agent runs on the resource owner’s computer, so you can use it without installing model tools locally.

**Check access first.** Give the owner your full account ID (for example, `@xiaolin:hagency1.meldry.com`) and confirm the pool name and model. The owner adds you to the list of eligible applicants when publishing the pool. If the server requires admission, an administrator must also approve the pool. Being on the list lets you submit a request. It does not reserve any tokens.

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

1. Click **Open Agent** on the welcome screen or **Agent** on the left. If asked to choose a workspace, click **Open** next to **Agent manager**. To switch from a different workspace, use the role menu at the top right. It should now say **Applicant**. [See the screenshots](#interface-previews).
2. Click **Browse resource pools** or open the **Pools** tab. Search by pool name or owner and filter by **Open**. Check the owner, then click **Request**.

If the filter shows **Open 0**, view all pools to check why. If a pool is unpublished, ask its owner to publish it and give your account access, then refresh at the top right. You can also [create a local Agent](#create-a-local-agent-with-your-own-model-account).

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-open-pools.png" data-screenshot><img src="../../images/screenshots/preview-open-pools.png" width="1280" height="800" alt="Pools tab with no open pools for this account" loading="lazy"></a>
  <figcaption>Add at the top uses your own model account. Request shared capacity from a pool in the list below.</figcaption>
</figure>

**Fill in the request form** using these examples.

| Field | What to enter |
| --- | --- |
| Agent name | Meeting Assistant |
| Instructions | Turn meeting notes into tasks with owners and deadlines. |
| Capability | Choose an option the pool offers, such as **Documentation**. |
| Token allowance | Tokens measure model usage. Stay within the **Request limit**. If you see **Tokens per period**, check the reset date. |

For example, a pool may share `30000` tokens a month with a monthly limit of `10000` per Agent. For a first task, try entering `1000`. If the form shows a lower limit, reduce the amount or ask the owner when the allowance resets.

Click **Submit to resource owner**, then open **My Agents → Meeting Assistant**. “Waiting for resource owner approval” means the request reached the owner. Submit only once. The server administrator handles pool admission and the resource owner reviews your Agent request.

## 4. Enable message responses

Open Meeting Assistant under **My Agents** and refresh its status.

- **Approved, waiting for a device or conversation verification.** Allow time for the owner’s computer to connect and allocate capacity. If the status stalls, ask the owner to check hosting and the remaining allowance.
- **Conversation verified.** Open **Message responses** and click **Enable message responses**. If responses are already enabled, go straight to chat.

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

Open **Chats** and find the original conversation named Meeting Assistant or Local Meeting Assistant. When it’s just you and the Agent, send the following message directly. You can do this before creating a project or a team room.

```text
Turn these meeting notes into a table with three tasks.
Include the task, owner, and deadline. Write “TBD” for anything undecided.
Sam will deliver a draft by Wednesday. Lee will proofread it by Friday.
We haven’t decided who will publish it or when.
```

<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-chat.png" data-screenshot><img src="../../images/screenshots/preview-chat.png" width="1280" height="800" alt="A local Agent replies with a three-row task table in a private chat" loading="lazy"></a>
  <figcaption>Check the third row. The owner and deadline for publishing should both say “TBD” (“待定” in this Chinese example).</figcaption>
</figure>

Follow up in the same chat with “Turn the first two tasks into a one-sentence team reminder. Keep the names and deadlines.” Check the reply, then copy it into your team chat.

Next time, reopen the same conversation under **Chats**. To work together, join both the team’s **Agent Space** and the target room. Open **Chat information → Members → Add agent** and select Meeting Assistant. In a shared room, type `@`, pick the Agent from the suggestions, and send your request.

## If you get stuck

| What happened | What to do |
| --- | --- |
| The pool is missing | Clear the filters and check your server and account. Ask the owner to confirm publication, any required admin approval, and that your account is on the access list. |
| The connection dropped during submission | Check **My Agents** and follow any prompts to recover the original request. Avoid submitting a duplicate. |
| The owner declined or capacity allocation failed | Check the available allowance with the owner, then follow the prompts to request less or choose another pool. |
| Responses are enabled but nothing came back | Open **Message responses → View work history** to see whether the task started. Check **Budget** and, in shared rooms, the Agent mention. If the device is offline, contact the owner. |

## What can I do next?

- **Share your allowance.** [Create and publish a pool](../10-resource-pools/) so teammates can request their own Agents.
- **Manage a conversation.** Learn how to [follow up, stop a task, and export answers](../08-daily-agent-collaboration/).
