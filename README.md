# hooked launcher

A macOS app that lists the branches of [hooked](https://github.com/hookedlabs/hooked), builds one
beside the running service, switches the service to it and updates the desktop app. It also
installs, updates and removes extensions. It is a separate app so that a restart of hooked does not
take it down. It used to live in hooked's `desktop/launcher/`.

## Install

```bash
mise run install
```

This builds the app, installs it as `/Applications/hooked-launcher.app`, opens it, then restarts
the hooked service (`HOOKED_SERVICE_LABEL` names another one). macOS only.

## Which hooked it drives

- **Service**: the launchd job `com.hooked.dashboard`, or `HOOKED_SERVICE_LABEL`.
- **Checkout**: `HOOKED_REPO`, else the job's `WorkingDirectory`, which hooked's
  `mise run service-install` sets to the checkout.
- **API**: `HOOKED_URL`, default `http://localhost:4123`.
- **Extensions**: `HOOKED_EXTENSIONS_DIR`, else `extensions/` in `HOOKED_DATA_DIR` (default
  `~/.claude/hooked`), as the service resolves it.

Started from the Finder, the app gets none of your shell's variables. For a second hooked, install
a copy of the app with another `CFBundleIdentifier` and name, and set them in its `Info.plist`:

```xml
<key>LSEnvironment</key>
<dict>
  <key>HOOKED_SERVICE_LABEL</key><string>com.hookedlabs.dashboard</string>
  <key>HOOKED_URL</key><string>http://localhost:4124</string>
  <key>HOOKED_DATA_DIR</key><string>/Users/you/.claude/hookedlabs</string>
</dict>
```

## What comes from hooked

- **hooked-ui**, the look the launcher shares with the desktop app (`desktop/ui/` in hooked): a git
  dependency pinned in `Cargo.lock`. `cargo update -p hooked-ui` follows hooked's `main`.
- **Rune**: the commit hooked's `desktop/Cargo.lock` pins, and the same `[patch.crates-io]` table.
  Move both together.
- **scripts/install-app** and **scripts/npm-deps.sh**: copies of hooked's
  `desktop/scripts/install-app` and `deploy/npm-deps.sh`. A branch that has the script runs its
  own; the copies serve the branches that predate it. A test checks they match hooked's.
- **icons/icon.svg**: a copy of hooked's `desktop/icons/icon.svg`.

## Develop

```bash
mise run test
```

The tests read hooked's own files (its `EXTENSION_API`, its test fixtures) from a checkout of hooked:
`HOOKED_CHECKOUT`, else `../hooked` next to this repository. CI clones hooked's `main`.

The ignored tests install an extension in a running service: run them against a test service only,
never the one you use, with `HOOKED_URL` and that service's `HOOKED_EXTENSIONS_DIR` set, and
`cargo test -- --ignored`.
