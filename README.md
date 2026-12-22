# LM Chat

A lightweight, secure Windows AI chat client built with **Tauri 2 + React/TypeScript**. Works with any OpenAI-compatible server — LM Studio, Ollama, OpenRouter, OpenAI, DeepSeek, and more.

## Features

- 🔌 **Multi-provider** — add as many servers as you like (LM Studio first-class); nothing hard-coded, all typed in by you
- 🔁 **Fallback chain** — ordered provider/model list with automatic failover on errors or timeouts
- 🧠 **Context engine** — auto-detects model context size, smart history trimming for small windows (32k etc.), HTTP 400 auto-retry
- 💬 **Chat UI** — streaming responses, conversation sidebar, per-chat system prompt & temperature, image attach
- 👤 **Assistant presets** — reusable personas with your own system prompts; translator mode included
- 🛠️ **Agent mode** — tool-calling loop with local photo-editing tools (crop, filters, resize, watermark…) via the Rust `image` crate
- 🔐 **Encryption at rest** — API keys and chat messages encrypted with AES-256-GCM; data key wrapped by Windows DPAPI

## Prerequisites

- [Node.js LTS](https://nodejs.org)
- [Rust](https://rustup.rs) (`rustup`)
- Visual Studio C++ Build Tools (Windows)
- WebView2 (pre-installed on Windows 10/11)

## Development

```bash
npm install
npm run tauri dev
```

## Build installer

```bash
npm run tauri build
```

The Windows installer is produced under `src-tauri/target/release/bundle/`.

## Configuration

Everything is configured in the app's **Settings** screen: server base URL, API token, models, fallback order. Secrets are encrypted before being written to the local SQLite database — only ciphertext lands on disk.

## License

MIT