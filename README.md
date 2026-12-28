# LM Chat

A Windows desktop app for chatting with language models, translating, and letting agents work on your files and screenshots. It connects to local servers such as LM Studio and Ollama, and to online ones such as OpenAI, Z.ai, DeepSeek and OpenRouter.

The backend is written in Rust with [Tauri 2](https://tauri.app), the interface in React and TypeScript.

![A chat with a formatted reply that has a table, a code block and a link](docs/screenshots/chat.png)

> **Status:** early version (0.1.0), developed and tested on Windows 11. The encryption and the safety checks for agents have tests, but no outside expert has reviewed them. The screenshots show the real app with made-up content, replies included.

[What it does](#what-it-does) | [How it is built](#how-it-is-built) | [Getting started](#getting-started) | [Details](#details) | [Known limits](#known-limits)

## What it does

### Agents that ask first

An agent can read, search and change files and run PowerShell commands in a folder you choose. Before each step it shows what it wants to do, and nothing happens until you allow it. If you like, [safe steps](#safe-steps) run without asking.

![An agent asks before it changes a line of code, with the old and the new line](docs/screenshots/approval.png)

### Plan with one model, act with another

In Plan mode an agent looks around and writes a plan without changing anything. "Carry out this plan" hands it over to Act mode, which can use a different model on a different server.

![A numbered plan with a button to carry it out](docs/screenshots/plan.png)

### Editing screenshots

Paste a screenshot and say what to change. The model picks the tools, such as crop, cover, blur, box and label. The editing itself happens on your computer.

![A screenshot in which an agent covered an email address and a phone number and marked a button](docs/screenshots/image.png)

### Translating

A separate screen translates between two languages and keeps a history.

![The translation screen with the history open on the right](docs/screenshots/translate.png)

### And also

- Your own assistants, agents and slash commands, each with its own instructions
- Estimated costs per reply, chat and month, from a public price list ([models.dev](https://models.dev)) or prices you type in
- Optional passphrase encryption for chats, translations, instructions and API keys
- Two kinds of fallback, both optional: another provider if one fails, and another model if an agent gets stuck
- Import of chats and translations from [Cherry Studio 2](#import-from-cherry-studio)
- Speed of each reply, adjustable temperature, image attachments, quoting, and a Stop button that keeps what is there so far

## How it is built

The interface never talks to a server or the database itself. It calls the Rust side, which also runs the agents and passes replies on as they arrive.

| Part | Where |
| --- | --- |
| Interface | [src/components](src/components), [src/lib](src/lib) |
| Commands the interface can call | [lib.rs](src-tauri/src/lib.rs) |
| Servers and streaming | [providers.rs](src-tauri/src/providers.rs), [responses.rs](src-tauri/src/responses.rs) |
| Agent loop and its tools | [agent.rs](src-tauri/src/agent.rs), [folder_tools.rs](src-tauri/src/folder_tools.rs), [agent_tools.rs](src-tauri/src/agent_tools.rs) |
| Storage (SQLite) and encryption | [db.rs](src-tauri/src/db.rs), [vault.rs](src-tauri/src/vault.rs), [crypto.rs](src-tauri/src/crypto.rs) |

Some parts that may be worth a look:

- **Checking a command before it runs** ([inspect.rs](src-tauri/src/inspect.rs), [inspect.ps1](src-tauri/src/inspect.ps1)). PowerShell's own parser takes the command apart without running it. Only commands that are known to just look count as safe, and anything unclear is left to the user. Mistakes such as `$PATH` instead of `$env:PATH`, or a program that doesn't exist, go back to the model with a suggestion.
- **Staying inside the folder** ([folder_tools.rs](src-tauri/src/folder_tools.rs)). Paths come from the model, so they are resolved first, links included, and refused if they lead outside. Device names like `NUL` and hidden streams are refused too.
- **Ending what a command started** ([terminal.rs](src-tauri/src/terminal.rs)). Every command runs in a Windows job object. When it is stopped or takes too long, the programs it started end with it.
- **Noticing that an agent is stuck** ([repeats.rs](src-tauri/src/repeats.rs)). The same step with the same result gets a warning the second time and stops the agent the third time. Real progress in between resets the count.
- **Encryption** ([crypto.rs](src-tauri/src/crypto.rs)). Argon2id turns the passphrase into key material, and HKDF derives two separate values from it: one to check the passphrase, which is stored, and the AES-256-GCM key, which is not.
- **Formatting without HTML** ([markdown.ts](src/lib/markdown.ts)). Replies are untrusted text. A small parser turns them into React elements, so no HTML from a model reaches the page. Links show their full address and only open when clicked.
- **Surviving a crash of the web view** ([recovery.rs](src-tauri/src/recovery.rs)). If the process that draws the window crashes, the app reloads it or opens a new window, and an unlocked vault stays unlocked.

## Getting started

You need:

- [Node.js LTS](https://nodejs.org)
- [Rust](https://rustup.rs) (`rustup`)
- Visual Studio C++ Build Tools
- WebView2, which Windows 11 already has

In the project folder:

```bash
npm install
npm run tauri dev
```

Then add a server under Settings. Common ones can be picked from a list. Online ones need an API key.

To run the tests (93 for the Rust side):

```bash
cd src-tauri
cargo test
```

To build the installer, which ends up under `src-tauri/target/release/bundle/`:

```bash
npm run tauri build
```

## Details

### Safe steps

By default you approve every step. With "Auto-approve safe steps", these run without asking, in the task's folder only:

- Listing, reading and searching files with the agent's own tools
- Creating new files, except hidden ones and kinds that Windows can start directly
- Commands made up only of ones known to just look, such as `Get-ChildItem`, `Get-Content`, `Select-String` and `git status` in an ordinary repository, and creating folders

Everything else asks: changing or deleting existing files, running programs or scripts, anything outside the folder, and any command that can't be fully understood in advance. LM Chat decides this itself with PowerShell's parser. The model has no say in it.

Commands run in the newest PowerShell 7 (or later) on the computer, or in Windows PowerShell 5.1 if there is none.

### Plan and Act

Each mode remembers the provider and model you pick while it is on, so a small model at home can do one and a large online one the other. Until you pick a model for Plan, both use the same one.

In Plan mode LM Chat only offers the model tools for listing, reading and searching files, and refuses every command that is not known to just look. Click "Carry out this plan" to switch to Act and start. The other model then gets the chat, including the plan.

### Slash commands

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

### Import from Cherry Studio

LM Chat asks once whether to import if it finds Cherry Studio 2 on the computer. You can do it later, or again, under Settings.

- Copied: chats with their titles, dates and pictures, and the translation history. If a message has several answers, only the one Cherry Studio shows
- Not copied: thinking, tool steps, attached files other than pictures, agents, knowledge bases, notes, servers and API keys
- Cherry Studio's data is only read. Importing again adds what is new since the last time. Chats you imported before are not updated

### Your data

Everything is stored in a SQLite database on your computer, in plaintext unless you turn on encryption under Settings. Server addresses, model names, chat titles, names of assistants and commands, agents' folder paths, prices and costs are never encrypted.

LM Chat has no account and no usage tracking. It connects to the servers you add, and to models.dev when you load the price list. Commands you allow an agent to run can connect to anything.

## Known limits

- Windows only
- File changes made by an agent can't be undone in the app, so use it in a folder with version control
- A command you allow can reach files outside the folder. Read it before you allow it
- Older messages are left out when a chat outgrows the model's context window
- Overlay programs such as RivaTuner Statistics Server can crash the web view. LM Chat recovers, and gives up after several crashes in a minute
- The installer is not signed, so Windows may warn about it

## License

[MIT](LICENSE). LM Chat is an independent project and is not connected to LM Studio or Cherry Studio.
