# IndusMukta

A lightweight cross-platform desktop AI chat and coding assistant for Windows, macOS and Linux by IndusRouter, forked from [Monolith](https://github.com/amine123max/Monolith).

## Getting started

Install Node.js, Rust (stable), and the Tauri 2 prerequisites for your operating system. Then:

```sh
cd apps/monolith-desktop
npm ci
npm test
npm run build
npm run tauri dev
npm run tauri build
```

### Platform builds

The default Tauri bundle configuration produces:

- Windows: NSIS installer (`.exe`)
- macOS: disk image (`.dmg`)
- Linux: Debian package (`.deb`) and AppImage (`.AppImage`)

GitHub Actions builds these native packages on Windows, macOS and Ubuntu runners.
Linux development also requires Tauri's GTK/WebKit packages. On Ubuntu:

```sh
sudo apt-get update
sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev librsvg2-dev libayatana-appindicator3-dev
```

Configure an inference route in **Settings → Model configuration** before sending a message.

| Route | Authentication | Use |
| --- | --- | --- |
| Indus Varna (IndusFree upstream) | None; explicit consent | Text chat only; provider limits apply |
| IndusRouter | Your own valid API key from the dashboard | Chat and coding with a tool-capable model |


Free inference is a third-party service, not a guaranteed allocation. Check provider terms and privacy policy; text and responses may be retained or used for training. Do not send confidential content. Free routing does not spoof identities, rotate addresses, share keys, or bypass upstream limits.

## Local functionality

- React, TypeScript, Vite and Tauri 2 desktop UI.
- Rust and SQLite conversation storage under `~/.IndusFree`.
- Monaco file editor, workspace tree, terminal, git and chat history, inherited from Monolith.
- Coding agent uses file and shell tools in a selected workspace. Risky model tool calls retain Monolith's approval gate; shell commands are not an OS sandbox and can access files as the desktop user.
- No bundled llama.cpp, GGUF downloads or local inference UI. No automatic MCP startup or team scheduler. Some upstream legacy source and IPC remain for future cleanup; these are not a security sandbox.

The gateway API key is stored through the inherited encrypted credential store. The application is not a billing or identity provider; usage is governed by the chosen account and endpoint.

## License

MIT. Original copyright and permission notice are retained in [LICENSE](LICENSE). IndusMukta is a modified fork of Monolith, not an official Monolith release.
