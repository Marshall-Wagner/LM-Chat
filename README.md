# LM Chat

A Windows desktop app for chatting with language models, translating, and letting agents work on your files and screenshots. It connects to local servers such as LM Studio and Ollama, and to online ones such as OpenAI, Z.ai, DeepSeek and OpenRouter.

The backend is written in Rust with [Tauri 2](https://tauri.app), the interface in React and TypeScript. There is also an [Android app](#on-android), written in Kotlin and Java.

![A chat with a formatted reply that has a table, a code block and a link](docs/screenshots/chat.png)

## Why I made it

Cherry Studio doesn't encrypt chats on disk, and I wanted a similar app that does. It should also connect to LM Studio servers without trouble, have extra safeguards, and cope with small context sizes such as 32k, which is what self-hosted models often run with. Context detection and compaction are where I ran into strange problems before.

So LM Chat can encrypt your messages with a passphrase, agents ask before each step unless you allow the safe ones, and the app checks how much context the loaded model really has.

This is an early version (0.1.0), made for and tested on Windows 11. A Linux version is in the works and has hardly been tested yet. The Android app is new as well and has only been tried on one phone and on a virtual phone with Android 16 so far. No outside expert has reviewed the encryption or the safety checks yet. The screenshots show the real app with made-up chats.

[What it does](#what-it-does) | [How it is built](#how-it-is-built) | [Getting started](#getting-started) | [Details](#details) | [Known limits](#known-limits)

## What it does

### Agents that ask first

An agent can read, search and change files and run commands in a folder you choose. Before each step it shows what it wants to do, and nothing happens until you allow it. If you like, [safe steps](#safe-steps) run without asking.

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

### On Android

The Android app chats and translates with the same servers. It has assistants, pictures, a history and optional encryption, but no agents.

![The list of chats, a reply with code and a table, and a translation, on a phone](docs/screenshots/android.png)

### Other things it can do

- Your own assistants, agents and slash commands, each with its own instructions
- Estimated costs per reply, chat and month, from a public price list ([models.dev](https://models.dev)) or prices you type in
- Optional passphrase encryption for chats, translations, instructions and API keys, with a Lock button and a lock after some idle time
- If you want, another provider takes over when one fails, and another model when an agent gets stuck
- Import of chats and translations from [Cherry Studio 2](#import-from-cherry-studio)
- Speed of each reply, adjustable temperature, image attachments, quoting, and a Stop button that keeps what is there so far

## How it is built

The interface ([src/components](src/components), [src/lib](src/lib)) never talks to a server or the database itself. It calls the commands in [lib.rs](src-tauri/src/lib.rs), and the Rust side does the rest: [providers.rs](src-tauri/src/providers.rs) streams replies from the servers, [agent.rs](src-tauri/src/agent.rs) runs the agents, and [db.rs](src-tauri/src/db.rs) stores everything in SQLite.

### Context

LM Studio only knows how much context a model gets once it has loaded it, and that is usually less than the model could handle. LM Chat asks again after every reply. When a chat gets too long, the oldest messages are left out, and some room is kept free for the reply. It doesn't write summaries. The code for this is short and in [context.rs](src-tauri/src/context.rs).

### Encryption

Argon2id turns the passphrase into a key for AES-256-GCM. The database also needs something to check the passphrase against, and that must not give the key away, so HKDF makes two unrelated values out of the Argon2id result. Only the one for checking is saved. See [crypto.rs](src-tauri/src/crypto.rs) and [vault.rs](src-tauri/src/vault.rs).

The Argon2id settings and the minimum passphrase length follow the OWASP cheat sheets on [password storage](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html) and [authentication](https://cheatsheetseries.owasp.org/cheatsheets/Authentication_Cheat_Sheet.html). That is not a certification, and no outside expert has reviewed LM Chat.

Locking wipes the key from memory and loads the window again without your chats. Text you had typed but not sent is kept encrypted until you unlock.

Without a passphrase, API keys are still not saved as plain text. Windows encrypts them for your user account, and on Linux they are encrypted with a key from the keyring of the desktop ([keychain.rs](src-tauri/src/keychain.rs)). That helps if someone gets a copy of the database. It doesn't stop other programs that run under your account.

### Agents

A lot of the Rust code is there to keep agents in check. Before a command runs, [inspect.rs](src-tauri/src/inspect.rs) looks at what it would do. On Windows, PowerShell's own parser takes it apart. Bash can't do that, so on Linux [bash.rs](src-tauri/src/inspect/bash.rs) reads the command itself, and a test compares it with the real Bash on thousands of random commands. If a command isn't clearly harmless, you are asked. Mistakes like `$PATH` where `$env:PATH` was meant go straight back to the model.

File paths come from the model too, so [folder_tools.rs](src-tauri/src/folder_tools.rs) follows them to where they really lead, links included, and refuses anything outside the folder. Stopping a command also stops whatever it started ([terminal.rs](src-tauri/src/terminal.rs)). Windows has job objects for that. On Linux, every program a command starts carries a mark by which it is found again.

Small models like to repeat themselves. If the same step gives the same result three times, [repeats.rs](src-tauri/src/repeats.rs) stops the agent.

### The window

Replies can contain anything, so [markdown.ts](src/lib/markdown.ts) turns them into React elements and never into HTML. And because overlay programs can crash the web view, [recovery.rs](src-tauri/src/recovery.rs) brings the window back when that happens.

### The Android app

It is an app of its own in the [android](android) folder. The parts that don't depend on Android are in Java: [encryption](android/app/src/main/java/com/lmchat/mobile/crypto), [server addresses and streamed replies](android/app/src/main/java/com/lmchat/mobile/net), and [context sizes](android/app/src/main/java/com/lmchat/mobile/chat/ContextWindow.java). Kotlin takes care of the database, the network and, with Jetpack Compose, the [screens](android/app/src/main/kotlin/com/lmchat/mobile/ui).

Encryption works as on the desktop, and a [test](android/app/src/test/java/com/lmchat/mobile/crypto/CryptoTest.java) makes sure that the Java code gets the same results as the Rust code. Chat titles, names of assistants, and the names and addresses of servers are encrypted as well. API keys are always encrypted. Without a passphrase, the key for that is in the Android Keystore.

Android soon cuts off apps that aren't on the screen. While you wait for a reply, [ReplyService.java](android/app/src/main/java/com/lmchat/mobile/ReplyService.java) keeps the app running.

## Getting started

### Desktop

You need:

- [Node.js LTS](https://nodejs.org)
- [Rust](https://rustup.rs) (`rustup`)
- On Windows: Visual Studio C++ Build Tools, and WebView2, which Windows 11 already has
- On Ubuntu: `sudo apt install build-essential libwebkit2gtk-4.1-dev librsvg2-dev libxdo-dev patchelf`

In the project folder:

```bash
npm install
npm run tauri dev
```

Then add a server under Settings. Common ones can be picked from a list. Online ones need an API key.

To run the tests of the Rust side:

```bash
cd src-tauri
cargo test
```

To build the installer, or on Linux the .deb, .rpm and AppImage packages, which end up under `src-tauri/target/release/bundle/`:

```bash
npm run tauri build
```

### Android

Open the `android` folder in Android Studio and run it. Or, with a JDK (17 or newer) and the Android SDK:

```bash
cd android
./gradlew assembleDebug
```

The app ends up in `android/app/build/outputs/apk/debug/` and needs Android 9 or newer.

To use LM Studio on your computer, turn on "Serve on Local Network" in the settings of its server. In the app, enter the address of the computer, for example `http://192.168.1.20:1234`. `localhost` would be the phone itself.

There are two sets of tests. The second one needs a phone or an emulator and deletes the data of the debug version on it:

```bash
./gradlew testDebugUnitTest
./gradlew connectedDebugAndroidTest
```

For a signed release, put `storeFile`, `storePassword`, `keyAlias` and `keyPassword` into `android/keystore.properties`, which Git ignores, and run `./gradlew assembleRelease`.

## Details

This part is about the desktop app.

### Safe steps

By default you approve every step. With "Auto-approve safe steps", these run without asking, in the task's folder only:

- Listing, reading and searching files with the agent's own tools
- Creating new files, except hidden ones and kinds that the system can start directly
- Commands made up only of ones known to just look, such as `Get-ChildItem`, `Get-Content` and `Select-String` on Windows, and `ls`, `cat` and `grep` on Linux, and creating folders

Everything else asks: changing or deleting existing files, running programs or scripts, anything outside the folder, and any command that can't be fully understood in advance. The model can't influence this.

Two things have rules of their own:

- **Git:** every git command asks, even `git status`. "Auto-approve safe git commands" is a separate setting next to the other one, and off by default. It lets git commands that only look, such as `status`, `log`, `diff` and `show`, run without asking in an ordinary repository. `add`, `commit`, `reset`, `push` and all others still ask.
- **`PATH`:** a command that reads or changes `PATH` always asks, whatever the settings. The question says which of the two it does, and whether the change could stay for good.

On Windows, commands run in the newest PowerShell 7 (or later) on the computer, or in Windows PowerShell 5.1 if there is none. On Linux they run in Bash.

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

Everything is stored in a SQLite database on your computer. Unless you turn on encryption under Settings, all of it except the API keys is plaintext. If a Linux system has no keyring, the API keys are too, and Settings tells you so.

The passphrase needs at least 15 characters. Once it is set, LM Chat locks itself after 15 minutes without input, which you can change or turn off. Server addresses, model names, chat titles, names of assistants and commands, agents' folder paths, prices and costs are never encrypted.

Connections use HTTPS if the server's address starts with `https://`. LM Chat warns about `http://` addresses outside your home network, because others could read chats and the API key on the way.

LM Chat has no account and no usage tracking. It connects to the servers you add, and to models.dev when you load the price list. Commands you allow an agent to run can connect to anything.

## Known limits

- The Linux version is new and little tested
- The Android app has no agents, no fallback and no cost estimates, and can't take over chats from the desktop app
- File changes made by an agent can't be undone in the app, so use it in a folder with version control
- A command you allow can reach files outside the folder. Read it before you allow it
- Long chats lose their oldest messages. There is no summary of them
- If a server doesn't say how much context a model has and LM Chat doesn't know the model either, it assumes 8k. Click the number at the top to change it
- On Windows, overlay programs such as RivaTuner Statistics Server can crash the web view. LM Chat recovers, and gives up after several crashes in a minute
- Locking ends a running agent that waits for your approval. What it did so far stays in the chat
- The installer is not signed, so Windows may warn about it

## License

[MIT](LICENSE). LM Chat is an independent project and is not connected to LM Studio or Cherry Studio.
