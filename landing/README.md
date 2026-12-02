# Alcyo website

A standalone static page, separate from the desktop app. It is English only. The page and its styles are here;
what fills and animates them is Rust compiled to WebAssembly, in `crates/site`. [Trunk](https://trunkrs.dev) builds
both, and fetches the matching wasm-bindgen itself.

```bash
rustup target add wasm32-unknown-unknown   # or your distribution's Rust WebAssembly package
cd landing
trunk serve            # http://localhost:1430, rebuilt when landing/ or crates/site changes
trunk build --release  # → landing/dist/, with relative paths, so it opens under any subpath
```

The web demo under `/demo/` is a page of its own. To open it locally, run a second server for it; the first passes
`/demo/` on to it:

```bash
cd landing/demo
trunk serve            # on port 1431, behind http://localhost:1430/demo/
```

GitHub Pages serves this page at the root; `pages.yml` builds it on pull requests and publishes it from main.

## The page

One page about the product, then the documents. crates/site-gen renders every page at build time, so all of the
content and its metadata are in the HTML without JavaScript; the WebAssembly only animates what is already there.

1. **Opening** — the headline in the display face with its red italic second line, the downloads and the App
   Store badge, over the stroke field: short words in the languages Alcyo hears, writing themselves in stroke order
   (`crates/site/src/field.rs`): a few sharp words in front, softer ones blurred behind, all clear of the text. A row of
   real numbers sits along its foot, on the same column as the navigation, the text and the window below.
2. **The live board** — the app's window drawing a six-sentence meeting with its transcript (`board.rs`).
3. **Features**, **in use** (stacked cards with real screenshots), **how it works** (two figures that follow one
   sentence: "Relay", its path through six stops, and "Score", the same sentence against the clock; then the
   result charts), **iPad**, **privacy**, **downloads**, **FAQ** and a closing frame with a second stroke field.

Everything that moves runs only while it is on screen, and holds still under reduced motion. `?t=<seconds>` holds
the page at a moment, for screenshots.

## Files

| File | What it does |
|---|---|
| `site.css` | The look every page shares: tokens, type, buttons, navigation, footer, and the home page |
| `pages.css` | FAQ, privacy and terms |
| `demo/demo.css` | The web demo's window, in the same look |
| `crates/site-gen/pages/*.html` | Each page's content; `nav.html` and `footer.html` are shared |
| `crates/site-gen/pages/figs/` | Generated markup: `scripts/site-how.py` (the two "how it works" figures, which also writes `how.js` and their block of `site.css`), `scripts/site-figures.py` (result charts, privacy), `scripts/site-sprite.py` (icons) |
| `how.js` | The "how it works" figures' play, pause, scrubbing and pointing; generated |
| `field-words.bin` | The stroke field's words, fetched after the first paint; generated |
| `public/favicon.*`, `public/apple-touch-icon.png` | The nav's pen mark, by `scripts/site-favicon.sh` |
| `crates/site-gen/src/main.rs` | The shared layout, and the constants: download addresses (`DOWNLOADS`) and the App Store listing (`APP_STORE`) |
| `crates/site/src/field.rs` | The stroke field |
| `crates/site/src/board.rs` | The live board and the small "circle, then say it" figure |
| `crates/site/src/pen.rs` | Text as Excalifont centerlines |

The App Store badge is Apple's own artwork, unmodified (`crates/site-gen/pages/icons/app-store-badge.svg`). Until
the iPad app is listed it is shown without a link, with "Coming soon to iPad" under it; set `APP_STORE` and every
badge becomes a link to the listing.

## Other pages

`demo/` is the web demo, built from `crates/demo`: the app's own board code replaying the sample meetings with
their recordings. `faq/`, `privacy/` and `terms/` are documents styled by `pages.css`. The Rust crates listed in the
terms are generated: run `python3 scripts/site-licenses.py` after dependencies change.

Every page names its address on https://alcyo.app/ as canonical. `public/og.png` is the 1200×630 picture a shared
link shows: the opening's headline beside a slice of the stroke field.

## Fonts

The headlines are a Latin subset of Playfair Display, renamed "Alcyo Display" as its Reserved Font Name asks;
the text is DM Sans and the small labels JetBrains Mono, the Latin files from Fontsource. The board's handwriting
is an unmodified Latin subset of Excalifont (`fonts/excalifont-latin.woff2`), and the pens on the home page write
along the same strokes (`crates/site/src/excalifont.json`, written by `scripts/excalifont-strokes.py`). The stroke
field writes short words in the languages Alcyo hears: English, German, French, Spanish and Italian (the last four
through Apple's recognizer), Japanese, Korean and Chinese, about 45 : 20 : 20 : 15. `scripts/site-field-words.py`
lays them out in stroke order from the app's own handwriting data (Excalifont, KanjiVG, Xiaolai Hangul and
hanzi-writer-data) into `field-words.bin`: about 500 words, so none needs to show twice at once, each glyph stored
once, about 46 KB (39 KB compressed). All the fonts are under the SIL OFL; their licenses are
in `public/licenses/`.
