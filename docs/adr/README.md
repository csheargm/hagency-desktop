# Architecture decision records

Records distinguish proposed designs from decisions that have been accepted and
implemented. An ADR is not evidence that a feature has shipped.

| Record | Status | Subject |
| --- | --- | --- |
| [0001](0001-matrix-moments.md) | Accepted; first slice implemented | Matrix Moments, timeline audiences, and private self-chat/File Transfer |
| [0002](0002-octoscript-mini-app-authority.md) | Proposed; source review complete | Octoscript mini-app containment, account delegation and Markdown/HTML editor |
| [0003](0003-shared-article-components.md) | Accepted; implemented | Standalone article libraries, host authority and optional Blitz preview |
| [0006](0006-shared-app-hub-miniapps.md) | Accepted; implemented | Shared App Hub distribution and native mini-app library |
| [0007](0007-host-owned-octos-app-peers.md) | Accepted; implemented in part (native hosted flows unverified) | Host-owned Octos app peers and Rinx deployment modes |
| [0008](0008-rinx-system-app-catalog.md) | Accepted; implemented | Bundled native/OctoScript catalog, packaging and deployment boundaries |
| [0009](0009-shared-reloadable-themes.md) | Accepted; Rinx implementation delivered; host/device gates open | Shared OctoSense/Makepad themes, Rinx and mini-app design language, live reapply and customer themes |
| [0010](0010-palpo-admin-miniapp.md) | Implemented foundation; partly superseded by 0011 | Shared Matrix login, mini-app host, Inbox and notifications; historical workflow review |
| [0011](0011-hagency-server-engagements.md) | Accepted; implementation pending | Rust workflow migration, multiple Hagency server engagements, coordinator approvals, bounded resource allocations and agent visibility |
| [0012](0012-owner-daemon-shared-dashboard.md) | Implemented; runtime and numerical UX gates passed; manual VoiceOver open; standalone app removed by Client ADR-192 | Independent owner daemon, shared standalone/embedded dashboard, coding-plan telemetry and UX above 95/100 |
| [0013](0013-spontaneous-agent-messages.md) | Accepted; implementation and end-to-end acceptance pending | Independent coding-Agent reports, durable Matrix delivery and cross-client presentation |
| [0014](0014-room-standing-role.md) | Accepted; implemented for local Agents | A standing role that a local Agent keeps for a room across its conversations |
| [0015](0015-pooled-claude-containers.md) | Accepted; implemented for pooled Claude as each pool's choice, in Hosting or when the pool is created (macOS checked) | Pooled Claude Agents in a Docker-compatible container instead of the macOS sandbox |
| [0016](0016-time-limits-of-agent-execution.md) | Accepted; the room notice is implemented, the daemon's part is in review | Time limits of Agent execution on the daemon's side, and what a message that ended without a turn tells its sender |
| [0017](0017-a-pool-is-bound-to-one-computer.md) | Accepted; in review | A resource pool is bound to one computer and its owner: an offer names its provider account, and phones run no pool |
| [0018](0018-room-memory.md) | Proposed; first slice in review | Room memory for local Agents: storage rules, Agent read/propose tools and bounded prompt injection |
