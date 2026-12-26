<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo/vibelens-wide-dark.png">
  <img alt="VibeLens" src="assets/logo/vibelens-wide.png" width="420">
</picture>

VibeLens turns your code into short, plain sentences in your own language. It is for people who make apps, websites, games and other software with AI and have never learned to read code.

![A game file shown as plain sentences](docs/window.png)

Open a file and the AI you chose translates it, block by block. The code stays hidden until you ask for it. When something should change, flag the sentence and say what you want in your own words, like a comment in Word. The AI suggests a change, and you see it in plain words before you accept it.

## Download

Get the newest version from the [release page](https://github.com/Awperati/vibelens/releases/latest).

| You have | File | How to start it |
| --- | --- | --- |
| Windows 10 or 11 | `VibeLens-windows-x86_64.exe` | Double-click it. There is nothing to install. |
| Linux | `VibeLens-linux-x86_64.AppImage` | Allow it to run (right-click, Properties, "Executable"), then double-click it. |
| Android 8 or newer | `VibeLens-android.apk` | Open it on your phone. It needs VibeLens on a computer too, see [On your phone](#on-your-phone). |

Windows may say "Windows protected your PC", because the program is not signed with a paid certificate. Press "More info", then "Run anyway". Android asks whether your browser may install apps.

The first screen asks which AI should explain your code. Then open your project's folder, or try the small example game that comes with it.

On a Mac you can [build it yourself](#building).

On Windows and Linux, VibeLens updates itself. It looks for a new [release](https://github.com/Awperati/vibelens/releases) when it starts and every six hours, and uses it from the next start. It only accepts files signed with a key that is kept off GitHub. Untick "Update by itself" on the first page to stop that. Version 0.1.0 cannot do this yet, so get the next one by hand. On Android you install new versions yourself.

## Choosing an AI

| AI | How it connects |
| --- | --- |
| OpenRouter | One click in the browser, or a key |
| OpenCode | The OpenCode program if you have it, or a key |
| DeepSeek | A key |
| Local | Ollama, LM Studio and similar programs that are already running |
| Hugging Face | One click in the browser, or a key |
| Claude, ChatGPT, Gemini | Claude Code, Codex or Gemini CLI if you have it, or a key |
| Another service | Any OpenAI-style address |
| A program of your own | Reads the question on standard input, prints the answer |

Each one has numbered steps on screen. If you would rather not do it yourself, press "Let Claude Code set it up" (or OpenCode, Codex, Gemini CLI). A terminal opens and that AI walks you through it, using `vibelens setup`.

You can also go on without an AI. VibeLens then uses simple built-in sentences, which need no internet.

## Projects on GitHub and GitLab

The first screen has a search box for GitHub and [GitLab](https://gitlab.com). Type part of a name, or paste an address, and pick a project. It opens straight from there, without being downloaded. To get back to that screen, press the project's name at the top left.

- Public projects need no sign-in.
- Private projects on GitHub appear if this computer is already signed in to GitHub through the [GitHub CLI](https://cli.github.com) or Git. If not, press "Include my private projects" and follow the three steps.
- On GitLab, only public projects on gitlab.com are found. A company's own GitLab server is not searched yet.
- Files are fetched when you open them and kept in memory only. To find what is connected, the map reads all the code once, also in memory. Your flags, the translations and the list of files are kept in VibeLens's settings folder.
- The project is downloaded only when you save a change or accept one, because the changed file needs a place. This needs [Git](https://git-scm.com/downloads). It goes to `VibeLens/owner/name` in your user folder, or to `VibeLens/gitlab.com/group/name`, in its latest version and without its history. From then on VibeLens uses that copy and does not update it.
- Changes you accept stay on your computer. VibeLens never uploads anything to GitHub or GitLab.
- At most 5,000 files of a project are shown.

## Finding your way around

A project opens as a map. Your AI sorts the files into topics such as "What you see" or "Signing in", and lines show which topics use each other. Drag to move, scroll to zoom. Press a topic to see its files, and a file to see what it uses and what uses it.

The arrow at the top left goes one step back: from a file to the map, from a topic to the whole map, and from there to your other projects. Alt and the left arrow key do the same, and so does the back button on a mouse.

The first page and the map let you choose the graphics. "Performance" is calm and draws only what you need. "Quality" adds glowing lines, more detail and gentle movement, and uses more of your graphics card. The light on a line runs from the file that uses something to the file it uses.

The list on the left has the same topics. Files get plain names, with the real name underneath. Untick "Plain names" to see folders and files as they really are.

- Topics and names are guesses from the file names, not from the code inside.
- Lines come from the code: a file that names another one is connected to it. Links that only happen while the program runs are missed.
- A topic shows up to 48 files on the map, the most connected first. The list has all of them.
- Without an AI, the folders are the topics.

## Flags

Point at any sentence and press "Flag this". A flag is a draft until you send it. You can:

- ask your chosen AI right there, or
- leave it for an AI app that is connected through MCP.

Suggestions show what happens now and what would happen after the change. Nothing in your files changes until you press "Use this change".

## On your phone

The Android app shows the project that is open on your computer. From the sofa or the bus you can read files in plain words, flag sentences, ask your AI and accept its changes. The files stay on your computer, and your computer is the one that asks the AI.

1. On the computer, press "Phone", then "Let my phone connect".
2. Open VibeLens on the phone and scan the code on the screen.

The computer must be on, with VibeLens open. The code works once, so nobody can use it again later. You can remove a phone at any time.

The phone and the computer find each other through [iroh](https://www.iroh.computer). Everything between them is encrypted. When they cannot reach each other directly, the encrypted data passes through public relay servers run by the makers of iroh. These cannot read it, but they can see that two devices are talking, and from which internet addresses. While phones are switched off, VibeLens does not contact them.

## Connecting an AI app (MCP)

MCP is how AI apps use other programs. VibeLens is an MCP server, so any app that supports MCP can read your flags, suggest changes and write translations. Press "Connect an AI app" to get the right text to copy. For Claude Code it looks like this:

```bash
claude mcp add vibelens -- /path/to/vibelens mcp /path/to/your/project
```

Then tell it: "Work on my VibeLens flags."

| Tool | What it does |
| --- | --- |
| `list_flags`, `get_flag` | Read the flags you sent |
| `propose_change` | Suggest new code for a flag. You still decide. |
| `reply_to_flag`, `finish_flag` | Answer, or mark as finished |
| `list_files`, `read_file`, `read_in_plain_words` | See the project the way you see it, also when it is only online |
| `get_translation_task`, `save_translation` | Translate a file without using another AI |

## Languages

Buttons and built-in sentences exist in English, Spanish, Portuguese, French, German, Chinese and Japanese. They were written by an AI and have not been checked by native speakers, so corrections are welcome in [`locales/`](locales). For any other language, type its name and your AI writes the sentences in it.

It reads code in two ways:

- **With grammar rules:** JavaScript, TypeScript, Python, C#, C and C++, Rust, Lua, GDScript, and scripts inside HTML pages. These also have built-in sentences, so they work without an AI.
- **By layout:** Java, Kotlin, Swift, Go, PHP, Ruby, Dart, shell scripts, SQL, CSS, Vue, Svelte and [over 25 more](src/lang.rs). VibeLens splits these into blocks and steps, and your AI writes every sentence. Without an AI you mostly see the code.

Files such as JSON, YAML and Markdown are shown as they are.

## Accounts

You do not need one. A local account is only a name that keeps your choices apart from other people's on the same computer. You can also sign in with Hugging Face, which gives you its AI models too, or with GitHub. GitHub sign-in is off until a copy is built with an app ID, see [docs/sign-in.md](docs/sign-in.md).

## Good to know

- What you type into the search box is sent to GitHub and GitLab. Your GitHub key is never sent to GitLab.
- Looking for updates asks GitHub for the newest release. Nothing about you or your projects is sent.
- With "Plain names" ticked, the file names of a project are sent to the AI you chose when you open it.
- The code of each file you open is sent to the AI you chose. With a local AI it stays on your computer.
- Translations can be wrong. If a sentence matters, press "Show the code" and ask someone, or ask your AI with a flag.
- Translations and flags are kept in a `.vibelens` folder inside your project. You can commit it to share them, or delete it.
- Keys are kept in a settings file in your user folder. On Linux and macOS only you can read it. It is not encrypted.

## How accurate it is

In December 2026, Claude Haiku translated four new game scripts of 71 to 86 lines, one each in GDScript, C#, JavaScript and Lua. Another AI then compared every sentence with the code.

| | Sentences | Correct | Misleading | Wrong |
| --- | --- | --- | --- | --- |
| Translated by Claude Haiku | 245 | 240 | 5 | 0 |
| Built-in sentences, without an AI | 241 | 240 | 1 | 0 |

The built-in sentences are exact but stiff: about a third would not mean much to someone who has never coded. This was a small test. A first round had two wrong sentences, which led to better instructions for the AI, and the table shows the same scripts after that. Other AIs, longer files and messier code may do worse. The instructions have since been widened from games to all software, and the table has not been measured again.

## What has been tried

On Linux: translating with Claude Code, the window from first launch to an accepted change, and the MCP server. The Android app: linking by camera, reading, flagging and accepting a change, on a virtual phone and over the internet. It has not been tried on a real phone yet. The sign-ins and the other AIs have been tested against pretend servers or not at all. Windows and macOS builds are only checked by automatic tests.

## Building

You need [Rust](https://rustup.rs) 1.95 or newer and a C compiler.

```bash
cargo install --git https://github.com/Awperati/vibelens
```

For the Android app, see the top of [`android/build.sh`](android/build.sh). To see how well your own AI translates a file, with code and words side by side:

```bash
cargo run --example translate -- path/to/project player.gd
```

## License

[CC-BY-4.0](LICENSE). Use it, change it and share it, also commercially, as long as you give credit. The Noto Sans fonts in [`assets/fonts`](assets/fonts) are under the [SIL Open Font License](assets/fonts/OFL.txt).
