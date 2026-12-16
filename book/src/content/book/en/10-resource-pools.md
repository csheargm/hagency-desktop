---
lang: en
chapterSlug: "10-resource-pools"
chapter: 10
part: part-3
title: "Publishing a resource pool and reviewing requests"
subtitle: "Share a pool, invite teammates to request Agents and check the approval and allowance."
description: "Create and publish a pool, add applicants, handle server admission, request an Agent, approve capacity, enable responses and stop sharing."
readingMinutes: 8
tags:
  - Resource pools
  - Eligible applicants
  - Admin admission
  - Shared capacity
screenshots:
  - coding-agents-dark
  - pool-detail
walkthrough: resource-pool
---

A teammate can request an Agent from your **resource pool** to help with tasks such as editing documents. You decide who can apply, set limits per period and review each request. Teammates sign in to Desktop with their own accounts.

- **I want an Agent.** Go straight to the [illustrated request form](../quick-start/#3-request-an-agent-from-a-pool).
- **I already have a pool.** Jump to [adding an applicant](#add-someone-to-an-existing-pool) or [reviewing a request](#review-the-request-as-the-resource-owner).
- **I administer the server.** See [pool admission](#2-server-admin-admit-pools-when-admission-is-enabled).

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
2. **Name the pool and set its limit**. Use a name teammates can find, such as `Codex Test`. Set the monthly allowance you can provide. In a field marked M, `0.03 M` means 30,000 tokens.
3. Click **Create pool**. Check the model account, model and allowance in the confirmation window on this computer. An unpublished pool is registered but cannot accept requests yet.
4. Under **Pools**, open the new pool and click **Publish resource pool**. If prompted to connect to a server first, follow the connection and admission steps, then choose **Set Period & Publish…**.
5. Check the period, time zone, total allowance and per-Agent limit. For example, reset on the first of each month in `Asia/Shanghai`, with 30,000 tokens per month and at most 10,000 per Agent. Review the renewal policy. Select teammates under **Who can request** and confirm publication on this computer.
6. Check the publication status in the pool details. If the pool needs administrator approval, follow the next section. Give teammates the **pool name, owner ID and server address**.

### Add someone to an existing pool

1. Open **Resource Owner → Pools**, select the pool and open **Who can request**. Check the current list first.
2. Under **Add people**, type a username such as `xiaolin`. Check the full ID, for example `@xiaolin:hagency1.meldry.com`, and select the matching result.
3. Click **Add to This Month’s List**. Check the count and confirm on this computer. Reopen the list, verify the ID and ask the teammate to refresh. Adding a person lets them request an Agent without reserving an allowance.

> One computer provides the pool for a model account. To switch computers, close the connection on the old computer first or follow the migration instructions under **This computer**.

## 2. Server Admin: admit pools when admission is enabled

Administrators handle pool admission. This step only applies if admission is required and a request is pending.

1. In **Agent**, switch to **Server Admin → Review**. Find the matching owner and pool, then click **Review**.
2. Check the server, owner and resource details before clicking **Approve admission**.
3. Ask the owner to check the publication status and list of eligible applicants. Teammates can now refresh and look for the pool. The resource owner decides how many tokens to approve for each Agent.

## 3. Applicant: request and enable a pooled Agent

### Submit a request as an applicant

1. Go to **Agent → Agent manager → Pools**, select **Open**, search by pool name or owner and click **Request**. Skip the local Agent section under **This computer**.
2. Name the Agent, describe its job and choose the capabilities you need. Use the [illustrated request form](../quick-start/#3-request-an-agent-from-a-pool) to check units. With a 10,000-token request limit, **10%** should show `0.001 M`, or 1,000 tokens per period.
3. Check the period and renewal policy. Click **Submit to resource owner** once. If settings changed, refresh and review the limits. If the outcome is uncertain, check the original request in **My Agents**.

### Review the request as the resource owner

1. In the **Resource Owner** workspace, open **Requests**. Filter for **New**. The badge beside Requests shows the number waiting for a decision.
2. Search by Agent name, applicant or pool. Match the applicant, then click the arrow on that row. Review **capabilities, instructions, allowance per period, renewal policy and pool**. In this example, Meeting Assistant only needs Documentation and requests `0.001 M`, or 1,000 tokens per month, from Codex Test.
3. Click **Approve** once when the details match. This authorizes the requested allowance for this Agent. Keep the original request open while waiting for the result.

<div class="shot-grid cols-2">
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-owner-requests.png" data-screenshot><img src="../../images/screenshots/preview-owner-requests.png" width="440" height="314" alt="The owner’s Requests tab shows one new request and a search field for Agent, applicant or pool" loading="lazy"></a>
  <figcaption>In the owner workspace, filter for new requests and check the number awaiting your decision.</figcaption>
</figure>
<figure class="guide-shot">
  <a class="screenshot-open" href="../../images/screenshots/preview-owner-approve.png" data-screenshot><img src="../../images/screenshots/preview-owner-approve.png" width="440" height="545" alt="Owner review with Documentation, instructions, automatic renewal and a 0.001 M request from Codex Test" loading="lazy"></a>
  <figcaption>Verify the amount and pool in the details. The hosting device must confirm capacity after approval.</figcaption>
</figure>
</div>

If the button is disabled, read the notice and check this period’s available allowance and the hosting device. Keep that device online after approval so it can confirm capacity and set up the conversation. The applicant can track progress in My Agents.

### Enable responses as the applicant

Open **My Agents → Meeting Assistant**. Follow the [steps after approval](../quick-start/#4-enable-message-responses) to check capacity, verify the conversation and enable responses. Send personal tasks in the original conversation. For team use, open a room in your Agent Space, choose **Chat information → Members → Add Agent** and select the Agent from the `@` suggestions.

## 4. Top-ups, pausing & stopping supply

- **Applicant top-up request (non-periodic pools)**: Under **Budget & top-ups**, enter a positive integer token amount and reason; pending requests can be canceled anytime before decision.
- **Owner-funded top-up**: In the request detail, click **Top up Agent**—confirming once applies immediately without requiring a second owner approval.
- **Periodic pool exhaustion**: When a periodic pool’s current allowance runs out, the applicant sees `Paused · period allowance exhausted` until the next reset or owner authorization. Unknown remaining balances explicitly state pending confirmation rather than displaying `0`.
- **Owner controls**: Pause new applications via **Pause sharing**, terminate a specific grant via **Stop supply…**, or run guided multi-step pool deletion (stop Agents → reject requests → remove templates → disconnect → delete). Applicants can also retire their own grant via **Remove Agent…**.

Next, learn how Hagency handles restarts, interrupted commands and real-world troubleshooting in [Chapter 11: Lifecycle, Recovery & Troubleshooting](../11-lifecycle-recovery-troubleshooting/).
