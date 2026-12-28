# LM Chat

A desktop chat app for LM Studio, Ollama, OpenAI, Z.ai, DeepSeek, OpenRouter and other OpenAI-compatible servers. Built for Windows with Tauri 2, React and TypeScript.

## Features

- Add as many servers as you like and pick the provider and model per chat. Common services can be picked from a list; online ones need an API key
- Streaming replies with their speed, adjustable temperature, and image attachments for models that can see
- Assistants: built-in ones, or your own with a name and system prompt
- Translate: text from one language to another, with a history you can open on the right and a system prompt you can change
- Agents: a built-in image editor, or your own with a system prompt and a choice of tools. They can crop, resize, cover, blur, box, label and recolor a pasted screenshot. Editing happens on your computer
- Agents can also read, search and change files and run PowerShell commands, if you tick those tools. They work in a folder you choose, and you approve every step. A command can reach files outside the folder, so read it before you allow it
- Per task you can let safe steps run without asking (see below)
- Commands are checked before they run: programs that don't exist, `$PATH` instead of `$env:PATH`, variables that are never set, and misspelled names are sent back to the agent with a suggestion
- An agent that keeps repeating a step with the same result is warned, then stopped. A fallback model of your choice can take over instead, once per message
- Estimated costs per reply, chat and month, from a public price list ([models.dev](https://models.dev)) or prices you type in
- A Stop button that keeps what is there so far
- Older messages are dropped automatically when a chat outgrows the model's context window
- Optional fallback: if a provider fails, try your others that have the same model, in the order you choose
- Optional passphrase encryption for chats, translations, system prompts and API keys (AES-256-GCM, Argon2id)

## Safe steps

With "Auto-approve safe steps", these run without asking, in the task's folder only:

- Listing, reading and searching files with the agent's own tools
- Creating new files, except hidden ones and kinds that Windows can start directly
- Commands made up only of ones known to just look, such as `Get-ChildItem`, `Get-Content`, `Select-String` and `git status` in an ordinary repository, and creating folders

Everything else asks: changing or deleting existing files, running programs or scripts, anything outside the folder, and any command that can't be fully understood in advance. LM Chat decides this itself with PowerShell's parser. The model has no say in it.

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

Servers, fallback, prices and encryption are set up in the Settings screen. Data is stored in a local SQLite database, in plaintext unless you turn on encryption. Server addresses, chat titles, assistant names, agents' folder paths, prices and costs are never encrypted.

## License

MIT