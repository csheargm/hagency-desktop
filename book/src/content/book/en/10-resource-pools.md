---
lang: en
chapterSlug: "10-resource-pools"
chapter: 10
part: part-3
title: "Resource Pools: Sharing Capacity & Approvals"
subtitle: "Share approved local coding capacity with teammates while keeping CLI credentials sealed on your machine and governance explicit."
description: "Complete walkthrough of Resource Owner pool enrollment and publication, inline collaborator search, Server Admin admission, Applicant requests, top-ups and stopping supply."
readingMinutes: 8
tags:
  - Resource pools
  - Inline search
  - Admin admission
  - Shared capacity
screenshots:
  - coding-agents-dark
  - pool-detail
walkthrough: resource-pool
---

Not every teammate needs local Codex, Claude Code or Antigravity installations on their own laptop. With **Resource Pools**, a **Resource Owner** publishes bounded capacity from their computer to an explicit allowlist of teammates (**Agent Managers / Applicants**). Local CLI credentials never leave the owner’s machine, and pooled Claude tasks run inside isolated containers without inheriting owner hooks.

## Local Agent vs Pooled Agent at a glance

| Aspect | Personal Local Agent | Shared Resource Pool Agent |
| --- | --- | --- |
| Execution computer | Your own computer | The Resource Owner’s computer |
| Needs local CLI on applicant’s machine? | Yes | **No** — only the Resource Owner runs the CLI |
| Quota & access approval | Configured directly by you | Owner sets pool & per-Agent caps and approves requests |
| Best for | Solo coding and owner-hosted multi-Agent sprints | Sharing team quota and empowering teammates without local CLI setup |

## 1. Resource Owner: create and publish a pool

Switch to **Agent → role menu → Resource Owner**, which opens directly on the **Coding Agents** tab:

1. **Choose runtime & shareable model**: Auto-discovered local CLIs appear in the dropdown with live sign-in status.
   - Multiple Octos profiles show an additional **Profile** row.
   - Non-shareable models and models that already have a pool are labeled clearly.
   - When using Claude with container support available, toggle **Run Agent in a container** for isolated execution.
2. **Local name & monthly ceiling**: The name displays locally on your computer (defaults to the model name). Set a monthly token ceiling with the slider, quick presets (`0.5 M / 1 M / 2 M / 5 M`) or exact input (`1 M = 1,000,000 tokens`).
3. **Confirm enrollment on the native sheet**: Click **Create pool** to review account, model, declared ceiling and credential custody on a native confirmation sheet (300-second expiry). Confirming saves the pool as an **unpublished draft**.
4. **Configure period, allowlist & publish**: Open the pool detail and click **Set period & publish…** to launch the native publication sheet (`grants.review`):
   - Pick a reset period (Daily / Weekly / Monthly) and timezone;
   - Verify the period total and **max per-Agent ceiling**;
   - Type a teammate’s name or handle in the allowlist input—**matching verified candidates appear inline right below the cursor** after a brief debounce; click to add (deduplicated) or remove freely;
   - Submit. On success, the confirmation sheet closes automatically. On servers supporting publication-first (`pool-publication-first-v1`), quota, schedule, allowlist and server admission submit in one step.

> **One computer per model account**: A resource pool is tied to this computer and this account. To move a pool to a different computer, close its connection on the old device first or follow the migration guide under **This computer**.

## 2. Server Admin: admit pools when admission is enabled

When your server requires admission for shared resource pools, newly published pools wait in **Pending admin approval**—teammates cannot discover them in search until admitted.

An account with `canAdmitResources` completes admission in seconds:

1. Switch to **Server Admin** (both the sidebar Agent badge and the Admin card show a red pending count).
2. Open **Approvals**, click **Review** on the pending entry, verify the pool metadata, and click **Approve admission** (one-click submit with busy guard; Reject and Close connection always require confirmation).
3. Once approved, the pool immediately appears to allowlisted applicants.

> **Privacy boundary**: Server Admins see admission requests and server connections, and **never** see owner credentials, private token usage details or room conversation contents.

## 3. Applicant: request and enable a pooled Agent

Once admitted, allowlisted teammates get started in four steps:

1. Open **Agent → Agent manager → Pools** and search or filter by **Open**. See the [Meeting Assistant example](../quick-start/#3-request-an-agent-from-a-pool) for a sample request. Creating or publishing pools requires a computer.
2. Click **Request** on the desired pool.
   - Name the Agent and choose one of the pool’s supported capabilities;
   - Set a positive token ceiling with the slider, exact input, or `10% / 25% / 50% / 100%` presets (bounded automatically by the minimum of per-request cap, published quota and available device capacity);
   - Click **Submit to resource owner**. Desktop re-checks pool revision right before submitting so stale quotas or paused pools never slip through silently.
3. **Owner approval**: The Resource Owner sees the **Requests** badge increment and approves in one click. (If requested tokens exceed available capacity, Approve stays disabled with quick links to raise the monthly cap or stop an older Agent.)
4. **Enable message responses**. Open the Agent under **My Agents**. Wait for the resource device to confirm capacity and the conversation to be verified. Open **Message responses** and click **Enable message responses**.
   - For personal use, find the original conversation under **Chats** and send your task directly.
   - For team use, open a room you have joined in your Agent Space. Choose **Chat information → Members → Add agent**, then type `@` and select the Agent from the suggestions.

## 4. Top-ups, pausing & stopping supply

- **Applicant top-up request (non-periodic pools)**: Under **Budget & top-ups**, enter a positive integer token amount and reason; pending requests can be canceled anytime before decision.
- **Owner-funded top-up**: In the request detail, click **Top up Agent**—confirming once applies immediately without requiring a second owner approval.
- **Periodic pool exhaustion**: When a periodic pool’s current allowance runs out, the applicant sees `Paused · period allowance exhausted` until the next reset or owner authorization. Unknown remaining balances explicitly state pending confirmation rather than displaying `0`.
- **Owner controls**: Pause new applications via **Pause sharing**, terminate a specific grant via **Stop supply…**, or run guided multi-step pool deletion (stop Agents → reject requests → remove templates → disconnect → delete). Applicants can also retire their own grant via **Remove Agent…**.

Next, learn how Hagency handles restarts, interrupted commands and real-world troubleshooting in [Chapter 11: Lifecycle, Recovery & Troubleshooting](../11-lifecycle-recovery-troubleshooting/).
