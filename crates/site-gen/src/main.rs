//! Trunk bundles the assets first; this renders the pages into its staging directory before publication.
//! The download sizes are read from the latest release, so the page always shows what is really there.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const LATEST: &str = "https://api.github.com/repos/HsiangNianian/alcyo/releases/latest";

/// The latest release's packages, as file name and size in bytes.
type Assets = Vec<(String, u64)>;

fn parse_assets(release: &serde_json::Value) -> Assets {
    release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| Some((a["name"].as_str()?.to_owned(), a["size"].as_u64()?)))
        .collect()
}

/// `trunk serve` runs this on every change, so a fetched release is kept for an hour.
fn cache_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/site-release.json")
}

fn fetch_release() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let mut request = ureq::get(LATEST)
        .timeout(Duration::from_secs(10))
        .set("Accept", "application/vnd.github+json");
    // CI passes its token, so the API's limit for anonymous callers never fails a build.
    if let Ok(token) = env::var("GITHUB_TOKEN") {
        request = request.set("Authorization", &format!("Bearer {token}"));
    }
    Ok(request.call()?.into_json()?)
}

/// The latest release's packages: fresh from the cache, else fetched. Offline, the page goes without sizes,
/// unless `ALCYO_REQUIRE_RELEASE` is set, as it is for the published site.
fn release_assets() -> Result<Assets, Box<dyn std::error::Error>> {
    let cache = cache_path();
    let fresh = fs::metadata(&cache)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < Duration::from_secs(3600));
    if fresh {
        if let Ok(release) = fs::read_to_string(&cache)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
        {
            return Ok(parse_assets(&release));
        }
    }
    match fetch_release() {
        Ok(release) => {
            let _ = fs::write(&cache, release.to_string());
            let assets = parse_assets(&release);
            if assets.is_empty() && env::var_os("ALCYO_REQUIRE_RELEASE").is_some() {
                return Err("the latest release lists no packages".into());
            }
            Ok(assets)
        }
        Err(e) if env::var_os("ALCYO_REQUIRE_RELEASE").is_some() => Err(format!("reading the latest release: {e}").into()),
        Err(e) => {
            eprintln!("alcyo-site-gen: no download sizes, the latest release could not be read: {e}");
            Ok(Assets::new())
        }
    }
}

/// The size of a package, named as the page names it: `linux`, `macos-en`, and so on. Packages for
/// different processors of one system differ by a few megabytes, so the larger is shown.
fn package_size(assets: &Assets, key: &str) -> Option<u64> {
    let (system, variant) = key.split_once('-').map_or((key, ""), |(s, v)| (s, v));
    // The Mac is offered as a disk image since 0.34.0; a release from before has only the zip.
    let exts: &[&str] = match system {
        "linux" => &["tar.gz"],
        "macos" => &["dmg", "zip"],
        _ => &["zip"],
    };
    let variant = if variant.is_empty() { String::new() } else { format!("-{variant}") };
    exts.iter().find_map(|ext| {
        let ending = format!("-{system}{variant}.{ext}");
        assets.iter().filter(|(name, _)| name.starts_with("alcyo-") && name.ends_with(&ending)).map(|&(_, size)| size).max()
    })
}

fn human_size(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{} MB", mb.round().max(1.0))
    }
}

/// Fills each `{{ size:<package> }}` with the package's size, or leaves it empty when it is not known.
fn fill_sizes(content: &str, assets: &Assets) -> String {
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = rest.find("{{ size:") {
        out.push_str(&rest[..start]);
        let Some(len) = rest[start..].find(" }}") else { break };
        let key = &rest[start + 8..start + len];
        out.push_str(&package_size(assets, key).map(human_size).unwrap_or_default());
        rest = &rest[start + len + 3..];
    }
    out.push_str(rest);
    out
}

struct Page {
    slug: &'static str,
    title: &'static str,
    description: &'static str,
    content: &'static str,
}

const PAGES: [Page; 7] = [
    Page {
        slug: "",
        title: "Alcyo · you talk, it draws",
        description: "Alcyo is the whiteboard for meetings. It listens and draws the meeting as you talk: titles, boxes, arrows and to-dos, handwritten on a board, on your own computer. No account, no bot in the call. Free during beta.",
        content: include_str!("../pages/home.html"),
    },
    Page {
        slug: "demo",
        title: "Web demo · Alcyo",
        description: "Two real meetings, replayed with their sound by the board engine the Alcyo app runs, stroke by stroke.",
        content: include_str!("../pages/demo.html"),
    },
    Page {
        slug: "faq",
        title: "FAQ · Alcyo",
        description: "Questions about Alcyo: what it does, what it needs, which voice packs to get, and where your meetings stay.",
        content: include_str!("../pages/faq.html"),
    },
    Page {
        slug: "privacy",
        title: "Privacy · Alcyo",
        description: "What Alcyo keeps, where, and the few times it uses the network.",
        content: include_str!("../pages/privacy.html"),
    },
    Page {
        slug: "terms",
        title: "Terms · Alcyo",
        description: "The terms of using Alcyo, and the third-party models, software and fonts it is built with.",
        content: include_str!("../pages/terms.html"),
    },
    Page {
        slug: "how",
        title: "How it works · Alcyo",
        description: "Follow one sentence from the room to the board: what Alcyo hears, understands and draws, second by second, and where each kind of data can go.",
        content: include_str!("../pages/how.html"),
    },
    Page {
        slug: "compare",
        title: "How Alcyo compares · Alcyo",
        description: "Alcyo against Otter.ai, Fireflies.ai, Granola, Fathom, Laxis and MacWhisper: a live board, speech on your device, accounts, bots, platforms, languages and price, with sources.",
        content: include_str!("../pages/compare.html"),
    },
];

/// The stylesheets' bytes, so a page asks for the version it was built with: they are cached for hours, and
/// an old stylesheet under a new page draws the boards' strokes as black fills.
const SITE_CSS: &[u8] = include_bytes!("../../../landing/site.css");
const PAGES_CSS: &[u8] = include_bytes!("../../../landing/pages.css");

/// A short FNV-1a hash of a file, for its `?v=`.
fn version(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
    format!("{:08x}", hash >> 32)
}

/// The documents: a headline, a summary beside the text with the date it was last updated, and pages.css.
fn is_document(page: &Page) -> bool {
    matches!(page.slug, "faq" | "privacy" | "terms")
}

const UPDATED: &str = "2026-12-02";
/// Where the site is published. Every page names its address there, wherever it is opened from.
const SITE: &str = "https://alcyo.app/";

/// Where each desktop package is downloaded from. One place, so the packages can move to another host.
const DOWNLOADS: [(&str, &str); 3] = [
    ("macos", "https://github.com/HsiangNianian/alcyo/releases/latest"),
    ("windows", "https://github.com/HsiangNianian/alcyo/releases/latest"),
    ("linux", "https://github.com/HsiangNianian/alcyo/releases/latest"),
];

/// The iPad app's App Store listing. Until it exists the site shows where the app is (in TestFlight, the App
/// Store next) and no badge: Apple's guidelines allow its badge only for a live listing. Set this at launch and
/// the iPad section shows Apple's badge, linked to the listing, and the other mentions follow.
const APP_STORE: Option<&str> = None;

/// The default board model's download, as the app's own catalog has it, so the page and the FAQ never
/// disagree with what the first start fetches.
fn board_model_size() -> String {
    let id = alcyo_models::recommended();
    let model = alcyo_models::catalog().into_iter().find(|m| m.id == id).expect("the recommended model is in the catalog");
    format!("{:.1} GB", model.size as f64 / 1e9)
}

/// The figures inlined into the "How it works" page: its two figures from scripts/site-how.py, the result charts and
/// the privacy matrix from scripts/site-figures.py; and the icon sprite every page shares (scripts/site-sprite.py: the app's own icons, three platform logos from Phosphor, Apple's badge).
const FIGURES: [(&str, &str); 8] = [
    ("how-relay", include_str!("../pages/figs/how-relay.html")),
    ("how-score", include_str!("../pages/figs/how-score.html")),
    ("how-sprite", include_str!("../pages/figs/how-sprite.html")),
    ("c-delay", include_str!("../pages/figs/c-delay.svg.html")),
    ("c-people", include_str!("../pages/figs/c-people.svg.html")),
    ("c-words", include_str!("../pages/figs/c-words.svg.html")),
    ("c-board", include_str!("../pages/figs/c-board.svg.html")),
    ("privacy", include_str!("../pages/figs/privacy.svg.html")),
];
const SPRITE: &str = include_str!("../pages/figs/sprite.svg.html");

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn root(page: &Page) -> &'static str {
    if page.slug.is_empty() {
        "./"
    } else {
        "../"
    }
}

/// The iPad section's call: Apple's badge, linked, once there is a listing; until then, an honest status.
fn app_store_badge(listing: Option<&str>) -> String {
    match listing {
        Some(url) => {
            let badge = r##"<svg class="badge-art" viewBox="0 0 119.66407 40" role="img" aria-label="Download on the App Store"><use href="#appstore-badge"/></svg>"##;
            format!(r#"<div class="ipad-get"><a class="appstore" href="{url}">{badge}</a><span class="ipad-req">iPadOS 17 or later</span></div>"#)
        }
        None => r##"<div class="ipad-status"><span class="sq"><svg class="ic"><use href="#i-ipad"/></svg></span><span><b>In TestFlight now · App Store next</b><span>iPadOS 17 or later</span></span></div>
        <ol class="steps" aria-label="Where the iPad app is"><li class="done"><svg class="ic"><use href="#i-check"/></svg>Built</li><li class="now" aria-current="step">TestFlight</li><li>App Store</li></ol>"##
            .to_owned(),
    }
}

/// The short mentions of the iPad app elsewhere on the page: in the opening's fine print, and under the
/// downloads.
fn ipad_mentions(listing: Option<&str>) -> (&'static str, String) {
    match listing {
        Some(url) => ("iPad on the App Store", format!(r#"On iPad? <a href="{url}">Get it on the App Store.</a>"#)),
        None => ("iPad in TestFlight", "On iPad? It’s in TestFlight; the App Store is next.".to_owned()),
    }
}

/// Fills the shared placeholders: links relative to the page, downloads, figures and the badge.
fn fill(page: &Page, text: &str, assets: &Assets) -> String {
    let home = if page.slug.is_empty() { "" } else { "../" };
    let mut out = text.replace("{{ root }}", root(page)).replace("{{ home }}", home);
    for (key, url) in DOWNLOADS {
        out = out.replace(&format!("{{{{ dl:{key} }}}}"), url);
    }
    for (name, svg) in FIGURES {
        out = out.replace(&format!("{{{{ fig:{name} }}}}"), svg.trim());
    }
    out = fill_listing(&out, APP_STORE).replace("{{ board-model }}", &board_model_size());
    fill_sizes(&out, assets)
}

fn fill_listing(text: &str, listing: Option<&str>) -> String {
    let (short, line) = ipad_mentions(listing);
    text.replace("{{ appstore }}", &app_store_badge(listing)).replace("{{ ipad-short }}", short).replace("{{ ipad-line }}", &line)
}

/// The motion's markup, written at build time so the page reads the same without JavaScript. Each line of a
/// display headline gets an inner span that can rise inside its own clip.
fn headline_lines(html: &str) -> String {
    let mut out = String::with_capacity(html.len() + 512);
    let mut rest = html;
    while let Some(start) = rest.find(r#"class="display""#) {
        let Some(open_end) = rest[start..].find('>').map(|i| start + i + 1) else { break };
        let Some(close) = rest[open_end..].find("</h").map(|i| open_end + i) else { break };
        out.push_str(&rest[..open_end]);
        let mut inner = rest[open_end..close].to_owned();
        for tag in ["span", "em"] {
            inner = inner.replace(&format!("<{tag}>"), &format!(r#"<{tag} class="l"><span>"#)).replace(&format!("</{tag}>"), &format!("</span></{tag}>"));
        }
        out.push_str(&inner);
        rest = &rest[close..];
    }
    out.push_str(rest);
    out
}

/// A document's summary beside it, with the date it was last updated.
fn dated(page: &Page, content: String) -> String {
    if !is_document(page) {
        return content;
    }
    content.replacen("</aside>", &format!(r#"<p class="updated">Updated {UPDATED}</p></aside>"#), 1)
}

/// The page's own address on the published site, as `https://alcyo.app/faq/`.
fn canonical(page: &Page) -> String {
    if page.slug.is_empty() {
        SITE.to_owned()
    } else {
        format!("{SITE}{}/", page.slug)
    }
}

/// The page's canonical address, and what a link to it shows when it is shared.
fn social(page: &Page) -> String {
    let url = canonical(page);
    format!(
        r#"<link rel="canonical" href="{url}">
  <meta property="og:type" content="website">
  <meta property="og:site_name" content="Alcyo">
  <meta property="og:url" content="{url}">
  <meta property="og:title" content="{title}">
  <meta property="og:description" content="{description}">
  <meta property="og:image" content="{SITE}og.png">
  <meta property="og:image:width" content="1200">
  <meta property="og:image:height" content="630">
  <meta property="og:image:alt" content="Alcyo: can a whiteboard keep up with a meeting? Words in many languages written in stroke order.">
  <meta name="twitter:card" content="summary_large_image">
  <meta name="twitter:image" content="{SITE}og.png">"#,
        title = escape(page.title),
        description = escape(page.description),
    )
}

fn render(page: &Page, bundled_head: &str, bundled_body: &str, assets: &Assets) -> String {
    let prefix = root(page);
    // Every page opens on a headline in the display face over a line of DM Sans, so those load first.
    let preload = format!(
        r#"<link rel="preload" href="{prefix}fonts/alcyo-display-black.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="preload" href="{prefix}fonts/alcyo-display-italic.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="preload" href="{prefix}fonts/dm-sans-latin-wght-normal.woff2" as="font" type="font/woff2" crossorigin>"#
    );
    let document_style = if is_document(page) { format!(r#"<link rel="stylesheet" href="{prefix}pages.css?v={}">"#, version(PAGES_CSS)) } else { String::new() };
    let css_version = version(SITE_CSS);
    let content = headline_lines(&dated(page, fill(page, page.content, assets)));
    format!(
        r##"<!doctype html>
<!-- Generated by alcyo-site-gen; edit crates/site-gen/pages and its shared Rust layout. -->
<html lang="en">
<head>
  <meta charset="UTF-8">
  <script>(function(c){{c.add('js');if(/[?&]t=/.test(location.search))c.add('still')}})(document.documentElement.classList)</script>
  <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
  <title>{title}</title>
  <meta name="description" content="{description}">
  {social}
  <meta name="theme-color" content="#f5f3ee">
  <link rel="icon" href="{prefix}favicon.ico" sizes="48x48">
  <link rel="icon" href="{prefix}favicon.svg" type="image/svg+xml">
  <link rel="apple-touch-icon" href="{prefix}apple-touch-icon.png">
  {preload}
  <link rel="stylesheet" href="{prefix}site.css?v={css_version}">
  {document_style}
  {bundled_head}
</head>
<body class="page-{kind}">
{SPRITE}
{nav}
{content}
{footer}
<script>(function(){{var n=document.getElementById('nav'),f=function(){{n.classList.toggle('solid',scrollY>24)}};f();addEventListener('scroll',f,{{passive:true}})}})()</script>
{bundled_body}
</body>
</html>
"##,
        title = escape(page.title),
        description = escape(page.description),
        social = social(page),
        kind = if page.slug.is_empty() { "home" } else { page.slug },
        nav = fill(page, include_str!("../pages/nav.html"), assets),
        footer = fill(page, include_str!("../pages/footer.html"), assets),
    )
}

fn contents<'a>(html: &'a str, tag: &str) -> io::Result<&'a str> {
    html.split_once(&format!("<{tag}>"))
        .and_then(|(_, rest)| rest.split_once(&format!("</{tag}>")))
        .map(|(content, _)| content)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Trunk output has no complete {tag} element"),
            )
        })
}

fn generate(staging: &Path, entry: &Path, assets: &Assets) -> io::Result<()> {
    let page = if entry.ends_with("demo/index.html") {
        &PAGES[1]
    } else {
        &PAGES[0]
    };
    let index = staging.join("index.html");
    let bundle = fs::read_to_string(&index)?;
    // Preserve hashed asset URLs, integrity attributes and Trunk's development reload script verbatim.
    let html = render(page, contents(&bundle, "head")?, contents(&bundle, "body")?, assets);
    fs::write(index, html)?;
    if page.slug.is_empty() {
        for page in &PAGES[2..] {
            let dir = staging.join(page.slug);
            fs::create_dir_all(&dir)?;
            fs::write(dir.join("index.html"), render(page, "", "", assets))?;
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let staging = env::var("TRUNK_STAGING_DIR")?;
    let entry = env::var("TRUNK_HTML_FILE")?;
    let entry = Path::new(&entry);
    // Only the home page shows the downloads.
    let assets = if entry.ends_with("demo/index.html") { Assets::new() } else { release_assets()? };
    generate(Path::new(&staging), entry, &assets)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_have_complete_static_content_and_relative_navigation() {
        for page in &PAGES {
            let html = render(page, "", "", &Assets::new());
            assert!(html.contains(&format!("<title>{}</title>", escape(page.title))));
            assert!(html.contains("<h1"), "{} has a heading", page.slug);
            assert!(!html.contains("{{ ") && !html.contains(" }}"), "{} has every placeholder filled", page.slug);
            assert_eq!(html.matches("<html lang=\"en\">").count(), 1);
            assert!(html.contains(r#"<header class="nav" id="nav">"#) && html.contains(r#"<footer class="foot">"#));
            assert!(html.contains(r#"<symbol id="appstore-badge""#));
            let url = if page.slug.is_empty() { "https://alcyo.app/".to_owned() } else { format!("https://alcyo.app/{}/", page.slug) };
            assert!(html.contains(&format!(r#"<link rel="canonical" href="{url}">"#)));
            assert!(html.contains(&format!(r#"<meta property="og:url" content="{url}">"#)));
            assert!(html.contains(r#"<meta property="og:image" content="https://alcyo.app/og.png">"#));
            assert!(html.contains(r#"<meta name="twitter:image" content="https://alcyo.app/og.png">"#) && html.contains(r#"og:image:width" content="1200""#));
            assert!(html.contains(&format!("href=\"{}privacy/\"", root(page))));
            // Alcyo is not presented as open source: no repository, issues, changelog or license of its own.
            for gone in ["/issues", "CHANGELOG", "MIT license", "HsiangNianian/alcyo/blob", "github.com/HsiangNianian/alcyo\"", "works offline", "gmail.com"] {
                assert!(!html.contains(gone), "{} mentions {gone}", page.slug);
            }
            // Only the home page and the demo run the WebAssembly; nothing else may wait on it to appear.
            if !matches!(page.slug, "" | "demo") {
                assert!(!html.contains("type=\"module\"") && !html.contains("data-reveal"), "{} is complete without scripts", page.slug);
            }
            if is_document(page) {
                assert!(html.contains(&format!(r#"<p class="updated">Updated {UPDATED}</p></aside>"#)));
            }
            assert!(html.contains(&format!("href=\"{}how/\"", root(page))) && html.contains(&format!("href=\"{}compare/\"", root(page))));
            // One price everywhere it is named.
            assert!(!html.contains("Free to download") && !html.contains("free to download") || page.slug == "terms", "{} names another price", page.slug);
        }
        let page = |slug: &str| render(PAGES.iter().find(|p| p.slug == slug).unwrap(), "", "", &Assets::new());
        let home = page("");
        assert!(home.contains(r#"favicon.svg" type="image/svg+xml""#) && !home.contains("favicon-32"));
        // No App Store badge without a listing (Apple allows it only for a live one): the status instead.
        assert!(!home.contains("Coming soon") && !home.contains(r##"<use href="#appstore-badge"/>"##));
        assert!(home.contains("In TestFlight now · App Store next") && home.contains("iPadOS 17 or later") && home.contains("Free during beta · iPad in TestFlight"));
        assert!(home.contains("On iPad? It’s in TestFlight; the App Store is next.") && !home.contains("testflight.apple.com"));
        // One number for the board model, from the app's catalog, on the home page and in the FAQ.
        assert_eq!(board_model_size(), "2.5 GB");
        assert!(home.contains("The board model, 2.5 GB, once") && home.contains("the default board model is 2.5 GB."));
        assert!(home.contains(r##"href="#features">What it does</a>"##) && home.contains(r#"<section class="sec does-sec" id="features">"#) && !home.contains(">Features<"));
        assert!(home.contains(">Try it in your browser</a>") && home.contains("Bring it to") && home.contains("Download Alcyo."));
        for os in ["macos", "windows", "linux"] {
            assert!(home.contains(&format!(r#"<article class="dl-card" data-os="{os}" data-reveal>"#)), "a card for {os}");
        }
        assert!(home.contains("href=\"#download\"") && !home.contains("href=\"../#"));
        assert!(home.contains("Free during beta") && !home.contains("class=\"facts\""));
        assert_eq!(home.matches(r#"<svg class="bfig" data-board=""#).count(), 6, "three scenes, two features and the languages' board, for the page's script to draw");
        // The languages the page names are the ones the app hears: a sentence SenseVoice writes in Hangul is read
        // again as Chinese, or left out (crates/audio), so Korean is not offered.
        assert!(home.contains(r#"id="languages""#) && home.contains("粵語") && !home.contains("한국어") && !home.contains("Korean"));
        assert!(!home.contains("data-relay") && !home.contains("how.js"));
        // How it works lives on its own page now, with its two figures, the result charts and the privacy matrix.
        let how = page("how");
        assert!(how.contains(r#"class="relay" data-relay"#) && how.contains(r#"class="score" data-score"#) && how.contains("../how.js"));
        assert!(how.contains(r#"class="fig-priv""#) && how.matches(r#"class="chart"#).count() >= 4);
        let compare = page("compare");
        assert!(compare.contains(r#"<table class="cmp cmp-full">"#) && compare.contains("href=\"../#download\"") && !compare.contains("Bold marks"));
        let faq = page("faq");
        assert!(faq.contains("href=\"../#download\"") && faq.contains("<details open>") && faq.contains("free during beta"));
        assert!(faq.contains("the default board model is a 2.5 GB download."));
    }

    #[test]
    fn the_app_store_badge_appears_with_a_listing() {
        let home = include_str!("../pages/home.html");
        let waiting = fill_listing(home, None);
        assert!(!waiting.contains("appstore-badge") && waiting.contains(r#"<ol class="steps""#) && waiting.contains("iPad in TestFlight"));
        let url = "https://apps.apple.com/app/alcyo/id0000000000";
        let listed = fill_listing(home, Some(url));
        assert!(listed.contains(&format!(r##"<a class="appstore" href="{url}"><svg class="badge-art""##)) && listed.contains(r##"<use href="#appstore-badge"/>"##));
        assert!(!listed.contains("TestFlight") && listed.contains("iPad on the App Store") && listed.contains(&format!(r#"<a href="{url}">Get it on the App Store.</a>"#)));
    }

    #[test]
    fn trunk_assets_and_reload_script_survive_rendering() {
        let bundle = r#"<!doctype html><html><head><link rel="stylesheet" href="./style-hash.css" integrity="sha384-test"><script type="module">import './demo-hash.js';</script></head><body><script>window.reloadTest = true;</script></body></html>"#;
        for page in &PAGES[..2] {
            let html = render(
                page,
                contents(bundle, "head").unwrap(),
                contents(bundle, "body").unwrap(),
                &Assets::new(),
            );
            assert!(html.contains(contents(bundle, "head").unwrap()));
            assert!(html.contains(contents(bundle, "body").unwrap()));
            assert_eq!(html.matches("<head>").count(), 1);
            assert_eq!(html.matches("<body").count(), 1);
        }
        assert!(contents("<head>unfinished", "head").is_err());
    }

    #[test]
    fn download_sizes_come_from_the_release_packages() {
        let release = serde_json::json!({ "assets": [
            { "name": "alcyo-0.27.0-arm64-macos.zip", "size": 845_000_000u64 },
            { "name": "alcyo-0.27.0-x86_64-macos.zip", "size": 847_000_000u64 },
            { "name": "alcyo-0.27.0-x86_64-macos-none.zip", "size": 70_000_000u64 },
            { "name": "alcyo-0.27.0-x86_64-linux.tar.gz", "size": 876_246_171u64 },
            { "name": "alcyo-0.27.0-x86_64-linux-en.tar.gz", "size": 1_200_000_000u64 },
            { "name": "manifest.json", "size": 900u64 },
        ]});
        let assets = parse_assets(&release);
        assert_eq!(package_size(&assets, "macos"), Some(847_000_000));
        assert_eq!(package_size(&assets, "macos-none"), Some(70_000_000));
        let with_dmg: Assets = vec![("alcyo-0.34.0-arm64-macos.zip".into(), 845_000_000), ("alcyo-0.34.0-arm64-macos.dmg".into(), 830_000_000)];
        assert_eq!(package_size(&with_dmg, "macos"), Some(830_000_000), "the disk image is what the page offers");
        assert_eq!(package_size(&assets, "linux"), Some(876_246_171));
        assert_eq!(package_size(&assets, "windows"), None);
        assert_eq!(human_size(876_246_171), "836 MB");
        assert_eq!(human_size(1_200_000_000), "1.1 GB");
        assert_eq!(
            fill_sizes("<em>{{ size:linux }}</em><em>{{ size:windows-ja }}</em>", &assets),
            "<em>836 MB</em><em></em>"
        );
        let home = render(&PAGES[0], "", "", &assets);
        assert!(home.contains("<small>808 MB</small>") && !home.contains("{{ size:"));
    }

    #[test]
    fn motion_markup_is_written_at_build_time() {
        assert_eq!(
            headline_lines(r#"<h2 class="display" data-x><span>One,</span><em>two.</em></h2><span>left</span>"#),
            r#"<h2 class="display" data-x><span class="l"><span>One,</span></span><em class="l"><span>two.</span></em></h2><span>left</span>"#
        );
        let home = render(&PAGES[0], "", "", &Assets::new());
        assert!(home.contains(r#"<h1 class="display"><span class="l"><span>You talk.</span></span><em class="l"><span>It draws the meeting.</span></em></h1>"#));
    }

    #[test]
    fn metadata_is_escaped_for_html_attributes() {
        assert_eq!(
            escape("A & B <\"board\">"),
            "A &amp; B &lt;&quot;board&quot;&gt;"
        );
    }
}
