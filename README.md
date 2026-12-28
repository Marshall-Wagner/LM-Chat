# LM Chat

A desktop chat app for LM Studio, Ollama, OpenRouter, OpenAI and other OpenAI-compatible servers. Built for Windows with Tauri 2, React and TypeScript.

## Features

- Add as many servers as you like and pick the provider and model per chat
- Streaming replies with their speed, adjustable temperature, and image attachments for models that can see
- Assistants: built-in ones, or your own with a name and system prompt
- Translate: text from one language to another, with a history you can open on the right and a system prompt you can change
- Agents: a built-in image editor, or your own with a system prompt and a choice of tools. They can crop, resize, cover, blur, box, label and recolor a pasted screenshot. Editing happens on your computer
- Agents can also read, search and change files and run PowerShell commands, if you tick those tools. They work in a folder you choose, and you approve every change and command. A command can reach files outside the folder, so read it before you allow it
- A Stop button that keeps what is there so far
- Older messages are dropped automatically when a chat outgrows the model's context window
- Optional fallback: if a provider fails, try your others that have the same model, in the order you choose
- Optional passphrase encryption for chats, translations, system prompts and API keys (AES-256-GCM, Argon2id)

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

Servers, fallback and encryption are set up in the Settings screen. Data is stored in a local SQLite database, in plaintext unless you turn on encryption. Server addresses, chat titles, assistant names and agents' folder paths are never encrypted.

## License

MIT