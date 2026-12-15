---
lang: en
chapterSlug: "03-install-and-signin"
chapter: 3
part: part-1
title: "Install, Sign In & Multi-Account Setup"
subtitle: "Pick the right installer, complete Pasion browser sign-in, isolate multiple accounts cleanly, and back up your encryption recovery key."
description: "Covers macOS/Windows installers, Pasion OAuth sign-in and account creation, multi-account isolation, logout, encryption recovery and UI preferences."
readingMinutes: 7
tags:
  - Install
  - Pasion OAuth
  - Multi-account
  - E2EE recovery
---

New to Hagency? Follow the [Quick Start](../quick-start/) to install Desktop, sign up, request an Agent from your team’s pool, and start your first chat.

Hagency Desktop uses a single **Pasion OAuth / PKCE** browser authorization to establish both your Matrix chat session and your native Agent management session—no manual token copying and no separate companion setup.

## 1. Choose an available installer

Published release `v0.5.0-rc.22` on GitHub Releases ships native installers with SHA-256 checksums for:

| Platform & architecture | Artifact | Notes |
| --- | --- | --- |
| **macOS (Apple Silicon / ARM64)** | `.dmg` disk image | Drag into `/Applications` so the app can register its background hosting service and macOS notifications |
| **Windows (x86-64)** | Native installer | Persists session secrets via Windows Credential Manager and auto-discovers installed CLIs |
| **Linux / Intel Mac / Mobile** | Not shipped as installers in this release | Build from source following the repository `README.md` if needed |

> **Upgrade note**: Keep your existing account and local data directory when upgrading in place so encrypted room keys and local usage ledgers carry over smoothly. Device verification alone cannot restore lost room keys.

## 2. Complete first sign-in through Pasion

1. Launch Hagency Desktop and enter your **Hagency Server** origin (for example `https://matrix.example.org`), or pick one from recent servers.
2. Click **Continue**. Desktop validates server discovery metadata (`Checking homeserver…`).
   - Your server must advertise supported Hagency management and Pasion OAuth metadata; **ordinary Matrix homeservers are explicitly rejected**.
   - Non-HTTPS origins are permitted only for loopback development addresses; malformed URLs with credentials, `?`, or `#` are refused.
3. Click **Continue with single sign-on** if you have an account. If registration is open, new users can click **Create an account**. Complete Pasion registration or sign-in and approve access in your default browser.
4. Once approved, the browser redirects back through a local `http://127.0.0.1` callback and Desktop enters the main workspace.
   - Browser authorization expires after **300 seconds**; click **Cancel** in Desktop at any time to abort cleanly.
   - If the server does not advertise registration (`prompt=create`), the signup option is hidden. Ask your administrator for an account.

## 3. Managing multiple accounts safely

Teams frequently work with both a **resource-owner account** and a **project-lead or teammate account**. Hagency Desktop stores multiple accounts (same server or cross-server) on one machine while keeping **only one active UI session at a time**.

### Adding and switching accounts

- **Add an account**: Open **Settings → Account → Saved Accounts** and add another account via Pasion sign-in. Canceling or failing browser sign-in leaves your current session intact.
- **Switch accounts**: Select any saved account on the sign-in screen or under **Settings → Account → Saved Accounts** (the active account is marked `· Active`). The bottom-left account menu also provides quick access.

### Field-tested multi-account tips

Desktop isolates each account’s local directory, Matrix crypto store, mini-app state and drafts automatically. Two practical notes from live testing are worth remembering:

1. **Background hosting is managed per account**: Switching the UI account clears private UI state and closes the previous workspace, but does **not** implicitly shut down every background hosting registration. Always open **Hosting** when you intend to stop capacity supply explicitly.
2. **Check local Agent Service status after switching back**: If your primary account runs multiple local Agents and you switch to a second account and back within the same app window, inspect each Agent’s **Service** tab. If any Agent reports waiting to retry or needing attention, one **Stop → Start responding** cycle brings it back cleanly.
3. **Need two accounts visible side by side?** Launch a second isolated instance with explicit absolute paths (never run **Hosting Setup** from a secondary test instance, or it will replace the installed app’s system LaunchAgent):

```sh
HAGENCY_DESKTOP_DATA_DIR="/absolute/path/to/profile-b" \
HAGENCY_OWNER_DAEMON_HOME="/absolute/path/to/daemon-b" \
"/Applications/Hagency Desktop.app/Contents/MacOS/hagency"
```

## 4. Logout and re-authentication

- **Log out**: Use the bottom-left account menu **Log Out** or **Settings → Account → Log out** and confirm. Logging out revokes only the active session while keeping local encrypted databases, recovery indices and other saved accounts intact.
- **Session expiry**: When a session expires or is revoked remotely, Desktop surfaces a re-authentication flow prefilled with the original server. On the native confirmation sheet, `Esc` cancels, `Tab` moves focus, and `Enter` intentionally never auto-submits.

## 5. Device verification & E2EE recovery

Back up your encryption recovery key right after first sign-in:

1. Open **Settings → Account → Encryption and recovery**.
2. Click **Set up recovery**, save the recovery key in a password manager or offline file, then confirm **I saved my key — enable recovery**.
3. On a new device or clean install, paste the recovery key (or select your saved key file) to restore historical room keys.

> **Important distinction**: **Verifying a device** (comparing SAS emoji or digits) proves device identity; **possessing room keys** determines whether encrypted history can be decrypted. A verified device still needs room keys restored to read older encrypted messages.

## 6. Appearance, zoom & privacy preferences

Under **Settings → Preferences** you can tune your daily workspace:

- **Language**: Switch between English and Simplified Chinese instantaneously without losing drafts (shared across accounts).
- **Appearance**: Choose Light, Dark or System mode with Teal or Violet accent, or open Theme Studio to preview, export or import `.octotheme` packages.
- **UI Zoom**: Use `Cmd/Ctrl + =`, `Cmd/Ctrl + -`, and `Cmd/Ctrl + 0` (reset to `100%`), or enter an exact percentage.
- **Multi-tab dock**: Enable **Open each chat in its own tab** to keep several rooms open and drag-split panes.
- **Background system notifications**: When enabled and authorized in OS settings, notifications stay strictly privacy-preserving—they announce new activity without exposing message bodies, senders or room names.

## 7. Build from source (Linux or developer setup)

Prebuilt installers cover macOS ARM64 and Windows x86-64. To build and run Desktop from source (requires Rust `1.98.0`, CMake, and native platform build dependencies):

```bash
git clone https://github.com/hagency-org/hagency-desktop.git
cd hagency-desktop
.jit/sources.sh           # fetches the pinned Makepad checkout
cargo run --locked --bin hagency
```

> **Isolate developer profiles**: Always pass dedicated `HAGENCY_DESKTOP_DATA_DIR` and `HAGENCY_OWNER_DAEMON_HOME` paths for development or testing builds, and never run Hosting Setup from a dev instance on a machine running an installed production Desktop.
