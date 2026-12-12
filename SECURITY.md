# Security policy

## Supported versions

Security fixes are made against the latest commit on `main` (and the latest
release once releases are published).

## Reporting a vulnerability

Please use GitHub's **Report a vulnerability** feature on this repository so the
report is sent privately. Do not put exploit details in a public issue.

Never include your bridge's application key, client key or `bridge.toml` in a
report or issue.

## What Glint trusts and stores

- The daemon runs as your user. It talks only to your Hue bridge on the local
  network: HTTPS (CLIP v2) for setup and DTLS-PSK (UDP 2100) for the stream.
- The bridge certificate is pinned (SHA-256) when you pair; a different
  certificate is refused before the key is sent.
- Credentials live in `~/.config/glint/bridge.toml`, mode 0600, and are never
  printed or written to the status files.
- The status and catalog files in `$XDG_RUNTIME_DIR/glint/` contain no secrets.
- Screen pixels never leave the process: only averaged channel colours are sent
  to the bridge.
