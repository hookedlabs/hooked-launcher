# hooked launcher

An app for macOS and Linux that lists the branches of
[hooked](https://github.com/hookedlabs/hooked), builds one beside the running service and switches
the service to it. On macOS it also updates the desktop app. It installs, updates and removes
extensions too. It is a separate app so that a restart of hooked does not take it down. It used to
live in hooked's `desktop/launcher/`.

## Install

```bash
mise run install
```

This builds the launcher, installs it, opens it, then restarts the hooked service
(`HOOKED_SERVICE_LABEL` names another one):

- **macOS**: `/Applications/hooked-launcher.app`.
- **Linux**: the binary in `~/.local/bin/hooked-launcher`, and a desktop entry with its icon in
  `~/.local/share` (`XDG_DATA_HOME`), so it shows in the applications menu.

## Which hooked it drives

The service manager is the one hooked's `mise run service-install` uses: launchd on macOS,
`systemd --user` on Linux.

- **Service**: the launchd job `com.hooked.dashboard` or the systemd unit `hooked-dashboard`, or
  `HOOKED_SERVICE_LABEL` (as for hooked's `service-restart`). A switch restarts it with
  `launchctl kickstart -k` or `systemctl --user restart`.
- **Checkout**: `HOOKED_REPO`, else the service's `WorkingDirectory`, which `service-install` sets
  to the checkout: read from the job's plist, or with `systemctl --user show` (which also sees a
  unit installed by home-manager). hooked's older `deploy/linux/install.sh` writes a `hooked-dev`
  unit without one: set `HOOKED_REPO` for it.
- **API**: `HOOKED_URL`, default `http://localhost:4123`.
- **Extensions**: `HOOKED_EXTENSIONS_DIR`, else `extensions/` in `HOOKED_DATA_DIR` (default
  `~/.claude/hooked`), as the service resolves it.
- **Desktop app**: updated after a switch on macOS only, when `/Applications/hooked.app` is there.
  hooked has no recipe that installs it on Linux, where the app updates itself from the `edge`
  pre-release.

Started from the Finder or the applications menu, the launcher gets none of your shell's
variables. For a second hooked, install a second launcher that sets them.

On macOS, a copy of the app with another `CFBundleIdentifier` and name, with this in its
`Info.plist`:

```xml
<key>LSEnvironment</key>
<dict>
  <key>HOOKED_SERVICE_LABEL</key><string>com.hookedlabs.dashboard</string>
  <key>HOOKED_URL</key><string>http://localhost:4124</string>
  <key>HOOKED_DATA_DIR</key><string>/Users/you/.claude/hookedlabs</string>
</dict>
```

On Linux, a second desktop entry whose `Exec` sets them:

```ini
[Desktop Entry]
Type=Application
Name=hooked labs launcher
Exec=env HOOKED_SERVICE_LABEL=hookedlabs-dashboard HOOKED_URL=http://localhost:4124 HOOKED_DATA_DIR=/home/you/.claude/hookedlabs /home/you/.local/bin/hooked-launcher
Icon=hooked-launcher
```

## What comes from hooked

- **hooked-ui**, the look the launcher shares with the desktop app (`desktop/ui/` in hooked): a git
  dependency pinned in `Cargo.lock`. `cargo update -p hooked-ui` follows hooked's `main`.
- **Rune**: the commit hooked's `desktop/Cargo.lock` pins, and the same `[patch.crates-io]` table.
  Move both together.
- **scripts/install-app** and **scripts/npm-deps.sh**: copies of hooked's
  `desktop/scripts/install-app` and `deploy/npm-deps.sh`. A branch that has the script runs its
  own; the copies serve the branches that predate it. A test checks they match hooked's.
- **icons/icon.svg**: a copy of hooked's `desktop/icons/icon.svg`, from which `scripts/icons`
  draws the macOS and Linux icons.

## Develop

```bash
mise run test
```

The tests read hooked's own files (its `EXTENSION_API`, its test fixtures) from a checkout of hooked:
`HOOKED_CHECKOUT`, else `../hooked` next to this repository. CI clones hooked's `main`.

The ignored tests install an extension in a running service: run them against a test service only,
never the one you use, with `HOOKED_URL` and that service's `HOOKED_EXTENSIONS_DIR` set, and
`cargo test -- --ignored`.
