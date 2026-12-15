---
lang: en
chapterSlug: quick-start
chapter: 0
part: start
title: "From download to your first Agent task"
subtitle: "Request an AI assistant from your team’s resource pool and turn a few meeting notes into a task list. All you need on your computer is Hagency Desktop."
description: "Download and install Hagency Desktop, create an account, request an Agent from a resource pool, enable message responses, and use your Agent in a private chat or team room."
readingMinutes: 5
tags: [Download and sign up, Resource pools, First chat]
screenshots: [desktop-agent-manager, workspace-chooser-zh]
---

Ask a teammate for your **Hagency server address** and either the **pool name or its owner’s account ID**. A resource pool lets a teammate share their model allowance with you. You request a named AI assistant, called an **Agent**, from that pool.

Already signed in? [Request an Agent](#3-request-an-agent-from-a-pool). Already have one? [Send your first task](#5-send-your-first-task). Using your own model account? After signing in, [set up local hosting](../04-local-hosting-and-clis/) and skip the pool request.

## 1. Download and install Desktop

Open the [Hagency Desktop releases page](https://github.com/hagency-org/hagency-desktop/releases). Find the version your team recommends, expand **Assets**, and choose the file for your computer.

- **Mac with Apple silicon** — Download `hagency-desktop-macos-arm64.dmg`. Open the disk image, drag Hagency Desktop into Applications, and open it from there.
- **64-bit Windows on Intel or AMD** — Download `hagency-desktop-windows-amd64.exe`. Double-click the installer and follow the prompts to open the app.

If neither file matches your computer, check with your team about supported platforms. The “Source code” archives are for developers.

## 2. Create an account and sign in

1. Paste the full address from your team into **Hagency server address** and click **Continue**. Use **Edit** to correct the address if needed.
2. Choose the option that fits your account.
   - **New here?** Click **Create an account**. On the Pasion page in your browser, choose a username and password. Verify your email address or phone number if prompted.
   - **Already have an account?** Click **Continue with single sign-on** and sign in with your account on this server.
3. Check the account and approve access in the browser. Keep Desktop open. When you return to the app, look for **Chats** and **Agent** on the left.

Can’t see **Create an account**? Check the server address. If self-registration is closed, ask the administrator for an account. Once signed in, open **Settings → Account → Encryption and recovery → Set up recovery** and save your recovery key so you can restore encrypted chats on a new device.

## 3. Request an Agent from a pool

1. Click **Agent** on the left. If asked to choose a workspace, click **Open** next to **Agent manager**. To switch from a different workspace, use the role menu at the top right. It should now say **Applicant**. [See the screenshots](#interface-previews).
2. Click **Browse resource pools** or open the **Pools** tab. Search by pool name or owner and filter by **Open**. Check the owner, then click **Request**.
3. Fill in the **Request Agent** form. For this example, use the following settings.

| Field | What to enter |
| --- | --- |
| Agent name | Meeting Assistant |
| Instructions | Turn meeting notes into tasks with owners and deadlines. |
| Capability | Choose an option the pool offers, such as **Documentation**. |
| Token allowance | Tokens measure model usage. Start with a small amount within the **Request limit**. If you see **Tokens per period**, check the reset date. |

Click **Submit to resource owner**, then open **My Agents → Meeting Assistant**. “Waiting for resource owner approval” means the request reached the owner. You can come back later.

## 4. Enable message responses

Open Meeting Assistant under **My Agents** and refresh its status.

- **Approved, waiting for a device or conversation verification.** Allow time for the owner’s computer to connect and allocate capacity. If the status stalls, ask the owner to check hosting and the remaining allowance.
- **Conversation verified.** Open **Message responses** and click **Enable message responses**. If responses are already enabled, go straight to chat.

## 5. Send your first task

Open **Chats** and find the original conversation named Meeting Assistant. When it’s just you and the Agent, send the following message directly. You can do this before creating a project or a team room.

```text
Turn these meeting notes into a table with three tasks.
Include the task, owner, and deadline. Write “TBD” for anything undecided.
Sam will deliver a draft by Wednesday. Lee will proofread it by Friday.
We haven’t decided who will publish it or when.
```

**Check the third row.** Both the owner and deadline for publishing should say “TBD”. Follow up in the same chat with “Turn the first two tasks into a one-sentence team reminder. Keep the names and deadlines.” Check the reply, then copy it into your team chat.

Next time, reopen the same conversation under **Chats**. To work together, join both the team’s **Agent Space** and the target room. Open **Chat information → Members → Add agent** and select Meeting Assistant. In a shared room, type `@`, pick the Agent from the suggestions, and send your request.

## If you get stuck

| What happened | What to do |
| --- | --- |
| The pool is missing | Clear the filters and check your server and account. Ask the owner to confirm publication, any required admin approval, and that your account is on the access list. |
| The connection dropped during submission | Check **My Agents** and follow any prompts to recover the original request. Avoid submitting a duplicate. |
| The owner declined or capacity allocation failed | Check the available allowance with the owner, then follow the prompts to request less or choose another pool. |
| Responses are enabled but nothing came back | Open **Message responses → View work history** to see whether the task started. Check **Budget** and, in shared rooms, the Agent mention. If the device is offline, contact the owner. |

## What can I do next?

- **Use your own account.** After setting up local hosting, [create a personal Agent](../05-create-first-agent/) under **My Agents → Add Local Agent** and try step 5.
- **Share your allowance.** [Create and publish a pool](../10-resource-pools/) so teammates can request their own Agents.
- **Manage a conversation.** Learn how to [follow up, stop a task, and export answers](../08-daily-agent-collaboration/).
