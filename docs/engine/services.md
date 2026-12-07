# Native services

`acanthus-services` exposes Linux desktop protocols and system services as reactive `Signal`s on the UI thread while running all D-Bus, PipeWire, Wayland, and subprocess work on supervised background threads.

## Architecture: `kit` and `platform`

The crate is split into two layers:

1. **`kit` — reusable service building blocks.**
   - `Exec` — run child commands asynchronously and stream lines or JSON output.
   - `Http` — lightweight background HTTP fetcher.
   - `Store` — atomic JSON file persistence (`atomic_write`) with reload hooks.
   - `Feed` — declarative periodic/event-driven data feeds with backoff and caching.
   - `Daemon` — supervised long-running background process wrapper with restart backoff.
   - `Notifier` / `Ctx` — UI-thread delivery and lifecycle context helpers.
2. **`platform` — native desktop backends.**
   - Shared `async-executor` thread and shared session/system `zbus` D-Bus connections, avoiding per-service thread sprawl.
   - `dbus::while_owned` and `dbus::wait_for_owner` watch `NameOwnerChanged` and automatically restart a service worker when a system daemon (UPower, NetworkManager, PowerProfiles) restarts.
   - **Clean stop on drop.** Every service handle stops its worker immediately when dropped — even a supervised worker waiting on D-Bus or sleeping in restart backoff — so any service can be held inside an `acanthus_app::Slot::demand` and shut down cleanly when no consumer needs it.

## Available platform services and feature flags

All optional services are enabled by default and individually toggleable via Cargo features (`--no-default-features` compiles cleanly):

| Module | Feature flag | Capability |
|---|---|---|
| `platform::compositor` | always on | Hyprland, Sway, Niri, and MangoWC workspaces, active window, monitors, and dispatch. |
| `platform::desktop` | always on | `.desktop` entry index, icon resolution, and `AppMatcher`. |
| `platform::mpris` | `mpris` | Media player state, metadata, artwork, playback/seek controls. |
| `platform::notifications` | `notifications` | `org.freedesktop.Notifications` server, actions, urgency, history, DND. |
| `platform::tray` | `tray` | StatusNotifierWatcher / StatusNotifierItem host and `com.canonical.dbusmenu`. |
| `platform::pipewire` | `pipewire` | Audio sinks, sources, per-stream volumes, mute, and virtual sinks. |
| `platform::upower` | `upower` | Battery percentage, charging state, time remaining, display device. |
| `platform::power_profiles` | `power-profiles` | `power-profiles-daemon` active profile and switching. |
| `platform::network` | `network` | NetworkManager Wi-Fi scan, connections, Ethernet, VPN import (`ImportOptions::output_dir`). |
| `platform::bluetooth` | `bluetooth` | BlueZ adapter, device discovery, connect/disconnect, and pairing agent. |
| `platform::polkit` | `polkit` | PolicyKit authentication agent (caller supplies agent name). |
| `platform::pam` | `pam` | PAM authentication conversation over `libloading` (caller supplies PAM service name). |
| `platform::brightness` | `brightness` | Backlight brightness read/write. |
| `platform::gamma` | `gamma` | `wlr-gamma-control-unstable-v1` colour temperature and brightness. |
| `platform::idle` | `idle` | `ext-idle-notify-v1` idle/resume notifications. |
| `platform::toplevels` | `toplevels` | `wlr-foreign-toplevel-management-unstable-v1` running window list and focus/close. |
| `platform::file_chooser` | `file-chooser` | `org.freedesktop.portal.FileChooser` native open/save dialogs. |
| `platform::portal_settings` | `portal-settings` | `org.freedesktop.portal.Settings` (colour scheme and desktop reduced-motion preference). |
| `platform::screensaver` | `screensaver` | `org.freedesktop.ScreenSaver` inhibition and lock requests. |
| `platform::shortcuts` | `shortcuts` | Compositor-agnostic `Chord` registration (Hyprland/Sway runtime IPC, XDG GlobalShortcuts portal, or config snippets for Niri/Mango). |

## Testing services without a desktop

Every platform service separates its pure state transitions and formatting from the live bus/socket backend. Trait-abstracted hosts run deterministic unit tests without D-Bus, while integration tests spawn an isolated `dbus-daemon --session` with fake service objects. Enable the `testing` feature when building custom mocks against engine service types.
