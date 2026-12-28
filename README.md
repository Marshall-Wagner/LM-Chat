# LM Chat

A desktop chat app for LM Studio, Ollama, OpenAI, Z.ai, DeepSeek, OpenRouter and other OpenAI-compatible servers. Built for Windows with Tauri 2, React and TypeScript.

## Features

- Add as many servers as you like and pick the provider and model per chat. Common services can be picked from a list; online ones need an API key
- Streaming replies with formatting (headings, lists, tables, code blocks) and their speed, adjustable temperature, and image attachments for models that can see
- Links in replies show their full address and open in your browser when you click them. LM Chat never opens one by itself
- Assistants: built-in ones, or your own with a name and system prompt
- Translate: text from one language to another, with a history you can open on the right and a system prompt you can change
- Import your chats and translations from Cherry Studio 2 (see below)
- Agents: a built-in image editor and coder, or your own with a system prompt and a choice of tools. They can crop, resize, cover, blur, box, label and recolor a pasted screenshot. Editing happens on your computer
- Agents can also read, search and change files and run PowerShell commands, if you tick those tools. They work in a folder you choose, and you approve every step. A command can reach files outside the folder, so read it before you allow it
- Plan and Act: an agent first writes a plan without changing anything, then carries it out. Each mode can use its own provider and model (see below)
- Slash commands such as `/review`, and your own (see below)
- Per task you can let safe steps run without asking (see below)
- Commands run in the newest PowerShell 7 (or later) on the computer, or in Windows PowerShell 5.1 if there is none
- Commands are checked before they run: programs that don't exist, `$PATH` instead of `$env:PATH`, variables that are never set, and misspelled names are sent back to the agent with a suggestion
- An agent that keeps repeating a step with the same result is warned, then stopped. A fallback model of your choice can take over instead, once per message
- Estimated costs per reply, chat and month, from a public price list ([models.dev](https://models.dev)) or prices you type in
- A Stop button that keeps what is there so far
- Older messages are dropped automatically when a chat outgrows the model's context window
- Optional fallback: if a provider fails, try your others that have the same model, in the order you choose
- Optional passphrase encryption for chats, translations, system prompts, your commands and API keys (AES-256-GCM, Argon2id)

## Plan and Act

Agents that work with files have a switch between Plan and Act. Each remembers the provider and model you pick while it is on, so a small model at home can do one and a large online one the other. Until you pick a model for Plan, both use the same one.

In Plan mode LM Chat only offers the model tools for listing, reading and searching files, and refuses every command that is not known to just look. Click "Carry out this plan" to switch to Act and start. The other model then gets the chat, including the plan.

## Slash commands

Type `/` in an agent task to see them. What you type after the name is passed on.

| Command | What it does |
| --- | --- |
| `/review` | A quick look for bugs in uncommitted changes, or in what you name. Changes nothing |
| `/code-review` | A thorough review of the same. The agent is told to read whole files and double-check each finding, so it takes longer and uses more tokens. Changes nothing |
| `/security-review` | Looks for security holes in uncommitted changes, or in what you name. Changes nothing |
| `/explain` | Explains the project, or what you name. Changes nothing |
| `/fix` | Fixes what you describe, or what was found earlier in the chat |
| `/test` | Runs the tests and fixes what fails |
| `/plan` | Switches to Plan and makes a plan |
| `/act` | Switches to Act and carries out the plan |

"+ New command" in the list adds your own.

## Safe steps

With "Auto-approve safe steps", these run without asking, in the task's folder only:

- Listing, reading and searching files with the agent's own tools
- Creating new files, except hidden ones and kinds that Windows can start directly
- Commands made up only of ones known to just look, such as `Get-ChildItem`, `Get-Content`, `Select-String` and `git status` in an ordinary repository, and creating folders

Everything else asks: changing or deleting existing files, running programs or scripts, anything outside the folder, and any command that can't be fully understood in advance. LM Chat decides this itself with PowerShell's parser. The model has no say in it.

## Import from Cherry Studio

LM Chat asks once whether to import if it finds Cherry Studio 2 on the computer. You can do it later, or again, under Settings.

- Copied: chats with their titles, dates and pictures, and the translation history. If a message has several answers, only the one Cherry Studio shows
- Not copied: thinking, tool steps, attached files other than pictures, agents, knowledge bases, notes, servers and API keys
- Cherry Studio's data is only read. Importing again adds what is new since the last time. Chats you imported before are not updated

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

Servers, fallback, prices and encryption are set up in the Settings screen. Data is stored in a local SQLite database, in plaintext unless you turn on encryption. Server addresses, model names, chat titles, names of assistants and commands, agents' folder paths, prices and costs are never encrypted.

## License

MIT