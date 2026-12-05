<div align="center">

# Alcyo

**You talk. It draws the meeting.**

[![Latest release](https://img.shields.io/github/v/release/HsiangNianian/alcyo?style=flat-square&color=c74432)](https://github.com/HsiangNianian/alcyo/releases/latest) [![Eval](https://github.com/HsiangNianian/alcyo/actions/workflows/eval.yml/badge.svg)](https://github.com/HsiangNianian/alcyo/actions/workflows/eval.yml) [![MIT](https://img.shields.io/badge/license-MIT-24292f?style=flat-square)](LICENSE)

**English** · [中文](README.zh.md) · [Website](https://alcyo.app/) · [Changelog](CHANGELOG.md)

<img src="docs/readme/hero.gif" width="860" alt="The Alcyo window drawing a launch plan while three people talk: a flow from Beta to Feedback to Launch, two to-dos with owners, and Launch circled in red, beside the live transcript">

**[macOS](https://github.com/HsiangNianian/alcyo/releases/latest)** · **[Windows](https://github.com/HsiangNianian/alcyo/releases/latest)** · **[Linux](https://github.com/HsiangNianian/alcyo/releases/latest)** · iPad: in TestFlight, App Store next

<sub>Free during beta · No account · No bot in the call · Audio stays on your computer</sub>

</div>

## Draws as you talk

<img src="docs/readme/draws-en.gif" width="720" alt="A board written stroke by stroke: the title Sign-in flow, two to-dos with owners, Passwords struck out, a red question, and a flow from Phone number to Text a code to Signed in, with Signed in circled">

Each finished sentence becomes a title, a box, an arrow or a to-do. Dropped ideas are struck out; open questions turn red.

## Circle, then say it

<img src="docs/readme/circle.webp" width="420" alt="Two hand-drawn boxes, Beta and Launch, joined by an arrow, with Launch circled in red and the words: circle, then say it">

Loop the things you mean, then say what should happen: connect them, star them, rename them, or move them to a new board.

## Who said what

<img src="docs/readme/speakers-en.webp" width="720" alt="A pricing review board beside the Speakers tab: two people recognised by voice, two new speakers to save, and one expected person not heard yet">

Voices are told apart, and known by name once saved. Hover a speaker to see their part of the board.

## Replay and redraw

<img src="docs/readme/replay.webp" width="620" alt="A weekly sync board above a replay bar with a waveform, the time 1:04 of 3:12 and a New board from here button">

Play the meeting back with its sound while the board redraws in step, and start a new board from any moment.

## Import a document and discuss it

<img src="docs/readme/import-en.webp" width="860" alt="An imported design document with its goal highlighted, a table row circled and the open questions underlined, the options table cut out as a card, and handwritten notes beside the page">

Bring in a PDF, an arXiv paper or a screenshot. Mark it up, cut a table or a paragraph out as a card, and talk it through.

## Export and share

<img src="docs/readme/export.webp" width="620" alt="Export formats Markdown, PNG, SVG, GIF, Video, PDF and HTML above a local network address with an access code">

Markdown, PNG, SVG, a GIF or video of the board being written, a whole-meeting PDF or a one-file replay page. Or let the room follow along in a browser on your network.

## iPad

<img src="docs/readme/ipad.webp" width="620" alt="Alcyo on iPad: the pen rail on the left, a pricing review board with pen marks, and the transcript panel">

Speech is heard on the tablet, and the board model runs there too on an iPad with 8 GB of memory (others use a remote model you set up). Write with Apple Pencil where the model draws. iPadOS 17 or later; in TestFlight now, the App Store next.

More in the [user guide](docs/guide.md): installing, voice packs, cropping, every export format, sharing, and listening to online calls.

## Privacy

Local-first: no account, no bot in your call, and audio is recognised on your device and stays there. A remote model is optional; if you set one up, it gets text only (lines, speaker names, board text), never audio. See [models and privacy](docs/models-and-privacy.md).

## Languages

Voice packs for Chinese, English and Japanese; the Chinese pack also hears Korean and Cantonese. On Mac and iPad, Apple's own recognizer works too. The interface comes in 11 languages ([more](docs/guide.md#languages)).

## Shortcuts

On macOS, use `Cmd` for `Ctrl`. All of them: [guide](docs/guide.md#shortcuts).

| Key | Action | Key | Action |
|---|---|---|---|
| `Space` | Start or stop listening | `Ctrl+Shift+R` | Replay |
| `/` | Type a line | `Ctrl+N` | New meeting |
| `Esc` | Clear circles or selection | `Ctrl+Shift+N` | New board |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo | `Ctrl+K` | Search meetings |
| `Ctrl+=` / `-` / `0` | Zoom in / out / fit | `Ctrl+B` | Sidebar |
| `M` | Map of the board | `Ctrl+,` | Settings |

## Development

```sh
git clone https://github.com/HsiangNianian/alcyo.git && cd alcyo
cargo run --release -p alcyo-ui      # the desktop app
cargo test --workspace
cd landing && trunk serve            # the website
```

Linux packages, evaluation and releases: [docs/development.md](docs/development.md). What each crate does: [crates/README.md](crates/README.md).

## License

Code under [MIT](LICENSE). Fonts, stroke data and models have their own licenses: [fonts and credits](docs/fonts-and-credits.md). Report problems or send a PR in [Issues](https://github.com/HsiangNianian/alcyo/issues).
