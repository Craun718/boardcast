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

const PAGES: [Page; 5] = [
    Page {
        slug: "",
        title: "Alcyo · the whiteboard that keeps up with your meeting",
        description: "Alcyo listens to a meeting and draws it as you talk: titles, boxes, arrows and to-dos, handwritten on a board. Speech recognition and the board model run on your own computer or iPad. No account, no upload.",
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
];

const UPDATED: &str = "2026-12-02";
/// Where the site is published. Every page names its address there, wherever it is opened from.
const SITE: &str = "https://alcyo.app/";

/// Where each desktop package is downloaded from. One place, so the packages can move to another host.
const DOWNLOADS: [(&str, &str); 3] = [
    ("macos", "https://github.com/HsiangNianian/alcyo/releases/latest"),
    ("windows", "https://github.com/HsiangNianian/alcyo/releases/latest"),
    ("linux", "https://github.com/HsiangNianian/alcyo/releases/latest"),
];

/// The iPad app's App Store listing. Until it exists, Apple's badge is shown without a link, with a note under
/// it; set this at launch and every badge on the site becomes a link to the listing.
const APP_STORE: Option<&str> = None;

/// The figures inlined into the home page: "How it works" from scripts/site-how.py, the rest from
/// scripts/site-figures.py; and the icon sprite every page shares (scripts/site-sprite.py: the app's own icons, three platform logos from Phosphor, Apple's badge).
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

/// The numbers running along the bottom of the opening.
const TICKER: [(&str, &str); 8] = [
    ("0.72 s", "from a finished sentence to its line"),
    ("0 bytes", "of audio uploaded"),
    ("11", "interface languages"),
    ("4", "platforms"),
    ("5", "voice packs"),
    ("8", "voices told apart"),
    ("7", "export formats"),
    ("1.1 s", "to the first draft"),
];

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

fn app_store_badge() -> String {
    let badge = r##"<svg class="badge-art" viewBox="0 0 119.66407 40" role="img" aria-label="Download on the App Store"><use href="#appstore-badge"/></svg>"##;
    match APP_STORE {
        Some(url) => format!(r#"<a class="appstore" href="{url}">{badge}</a>"#),
        None => format!(r#"<span class="appstore soon">{badge}<small>Coming soon to iPad</small></span>"#),
    }
}

/// Fills the shared placeholders: links relative to the page, downloads, figures, the badge and the ticker.
fn fill(page: &Page, text: &str, assets: &Assets) -> String {
    let home = if page.slug.is_empty() { "" } else { "../" };
    let mut out = text.replace("{{ root }}", root(page)).replace("{{ home }}", home);
    for (key, url) in DOWNLOADS {
        out = out.replace(&format!("{{{{ dl:{key} }}}}"), url);
    }
    for (name, svg) in FIGURES {
        out = out.replace(&format!("{{{{ fig:{name} }}}}"), svg.trim());
    }
    let ticker: String = TICKER.iter().map(|(n, what)| format!(r#"<span class="tk"><b>{n}</b><small>{what}</small></span>"#)).collect();
    out = out.replace("{{ ticker }}", &ticker).replace("{{ appstore }}", &app_store_badge());
    fill_sizes(&out, assets)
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

/// The statement's words carry their place, so CSS can fill them in reading order.
fn statement_words(html: &str) -> String {
    let Some(start) = html.find("<p class=\"statement\" data-words>") else { return html.to_owned() };
    let open_end = start + "<p class=\"statement\" data-words>".len();
    let Some(close) = html[open_end..].find("</p>").map(|i| open_end + i) else { return html.to_owned() };
    let words: Vec<&str> = html[open_end..close].split_whitespace().collect();
    let spans: Vec<String> = words.iter().enumerate().map(|(i, w)| format!(r#"<span class="w" style="--i:{i}">{w}</span>"#)).collect();
    format!(r#"{}<p class="statement" style="--n:{}">{}{}"#, &html[..start], words.len(), spans.join(" "), &html[close..])
}

/// A document's summary beside it, with the date it was last updated.
fn dated(page: &Page, content: String) -> String {
    if matches!(page.slug, "" | "demo") {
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
    let document_style = if matches!(page.slug, "" | "demo") { String::new() } else { format!(r#"<link rel="stylesheet" href="{prefix}pages.css">"#) };
    let content = statement_words(&headline_lines(&dated(page, fill(page, page.content, assets))));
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
  <link rel="stylesheet" href="{prefix}site.css">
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
            if !matches!(page.slug, "" | "demo") {
                assert!(!html.contains("type=\"module\""));
                assert!(html.contains(&format!(r#"<p class="updated">Updated {UPDATED}</p></aside>"#)));
            }
        }
        let home = render(&PAGES[0], "", "", &Assets::new());
        assert!(home.contains(r#"favicon.svg" type="image/svg+xml""#) && !home.contains("favicon-32"));
        assert!(home.contains(r#"class="relay" data-relay"#) && home.contains(r#"class="score" data-score"#) && home.contains("how.js"));
        assert_eq!(home.matches("Coming soon to iPad").count(), 3, "the badge waits for the App Store listing");
        assert!(home.contains("href=\"#download\"") && !home.contains("href=\"../#"));
        assert!(render(&PAGES[2], "", "", &Assets::new()).contains("href=\"../#download\""));
        assert!(render(&PAGES[2], "", "", &Assets::new()).contains("<details open>"));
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
        assert_eq!(
            statement_words(r#"<p class="statement" data-words>It draws  itself.</p>"#),
            r#"<p class="statement" style="--n:3"><span class="w" style="--i:0">It</span> <span class="w" style="--i:1">draws</span> <span class="w" style="--i:2">itself.</span></p>"#
        );
        let home = render(&PAGES[0], "", "", &Assets::new());
        assert!(home.contains(r#"<em class="l"><span>keep up with a meeting?</span></em>"#));
        assert!(home.contains(r#"<p class="statement" style="--n:"#) && !home.contains("data-words"));
    }

    #[test]
    fn metadata_is_escaped_for_html_attributes() {
        assert_eq!(
            escape("A & B <\"board\">"),
            "A &amp; B &lt;&quot;board&quot;&gt;"
        );
    }
}
