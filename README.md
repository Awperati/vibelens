# VibeLens

VibeLens turns your game's code into short, plain sentences in your own language. It is for people who make games with AI and have never learned to read code.

![A game file shown as plain sentences](docs/window.png)

Open a file and the AI you chose translates it, block by block. The code stays hidden until you ask for it. When something should change, flag the sentence and say what you want in your own words, like a comment in Word. The AI suggests a change, and you see it in plain words before you accept it.

## Start

There is no installer yet. You need [Rust](https://rustup.rs) 1.95 or newer and a C compiler.

```bash
cargo install --git https://github.com/Awperati/vibelens
```

```bash
vibelens
```

The first screen asks which AI should explain your code. Then open your game's folder, or try the small example game that comes with it.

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

## Flags

Point at any sentence and press "Flag this". A flag is a draft until you send it. You can:

- ask your chosen AI right there, or
- leave it for an AI app that is connected through MCP.

Suggestions show what happens now and what would happen after the change. Nothing in your files changes until you press "Use this change".

## Connecting an AI app (MCP)

MCP is how AI apps use other programs. VibeLens is an MCP server, so any app that supports MCP can read your flags, suggest changes and write translations. Press "Connect an AI app" to get the right text to copy. For Claude Code it looks like this:

```bash
claude mcp add vibelens -- vibelens mcp /path/to/your/game
```

Then tell it: "Work on my VibeLens flags."

| Tool | What it does |
| --- | --- |
| `list_flags`, `get_flag` | Read the flags you sent |
| `propose_change` | Suggest new code for a flag. You still decide. |
| `reply_to_flag`, `finish_flag` | Answer, or mark as finished |
| `list_files`, `read_in_plain_words` | See the project the way you see it |
| `get_translation_task`, `save_translation` | Translate a file without using another AI |

## Languages

Buttons and built-in sentences exist in English, Spanish, Portuguese, French, German, Chinese and Japanese. They were written by an AI and have not been checked by native speakers, so corrections are welcome in [`locales/`](locales). For any other language, type its name and your AI writes the sentences in it.

It reads GDScript (Godot), C# (Unity), C++ (Unreal), JavaScript, TypeScript, Python, Lua, Rust, and scripts inside HTML pages.

## Accounts

You do not need one. A local account is only a name that keeps your choices apart from other people's on the same computer. You can also sign in with Hugging Face, which gives you its AI models too, or with GitHub. GitHub sign-in is off until a copy is built with an app ID, see [docs/sign-in.md](docs/sign-in.md).

## Good to know

- The code of each file you open is sent to the AI you chose. With a local AI it stays on your computer.
- Translations can be wrong. If a sentence matters, press "Show the code" and ask someone, or ask your AI with a flag.
- Translations and flags are kept in a `.vibelens` folder inside your game. You can commit it to share them, or delete it.
- Keys are kept in a settings file in your user folder. On Linux and macOS only you can read it. It is not encrypted.

## What has been tried

On Linux: translating with Claude Code, the window from first launch to an accepted change, and the MCP server. The sign-ins and the other AIs have been tested against pretend servers or not at all. Windows and macOS builds are only checked by automatic tests.

## Building

```bash
cargo test
```

## License

[CC-BY-4.0](LICENSE). Use it, change it and share it, also commercially, as long as you give credit. The Noto Sans fonts in [`assets/fonts`](assets/fonts) are under the [SIL Open Font License](assets/fonts/OFL.txt).
