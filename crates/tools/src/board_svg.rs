//! Boards drawn as the app draws them (alcyo_export::ink: the same layout and pen as on screen), as SVG with a
//! box over every node, for pages that point at nodes, such as eval/bench/review.py's sheet.
//!
//!   board-svg <root> <boards.json> <out dir>
//!
//! `<boards.json>` is a list of `{"id", "graph"}`, as agent-eval's output is. Each board becomes `<out>/<id>.svg`:
//! the drawn ink, then one transparent `<rect class="node" id="node-<node id>" data-node="<node id>">` per thing
//! that can be pointed at on the board (`Layout::targets`: flow boxes, list rows, topic titles), so a page can
//! highlight and scroll to them. The layout starts from nothing, as for a board first opened.

use alcyo_board::board_layout::StableLayout;
use alcyo_board::glyphs::Glyphs;
use alcyo_board::graph::Graph;
use alcyo_board::sugiyama::first_diagram;
use alcyo_export::ink::{compose_board, svg, Sources};
use anyhow::{Context, Result};
use serde_json::Value;
use std::fmt::Write as _;
use std::path::PathBuf;

pub fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    let root = PathBuf::from(args.next().context("the repository root")?);
    let input = PathBuf::from(args.next().context("boards.json")?);
    let out = PathBuf::from(args.next().context("output folder")?);
    std::fs::create_dir_all(&out)?;
    let mut glyphs = Glyphs::from_checkout(&root)?;
    let rows: Vec<Value> = serde_json::from_slice(&std::fs::read(&input).with_context(|| input.display().to_string())?)?;
    for row in rows {
        let id = row["id"].as_str().context("a board without an id")?.to_string();
        let graph: Graph = serde_json::from_value(row["graph"].clone()).with_context(|| format!("{id}: graph"))?;
        let drawn = compose_board(&graph, &Value::Null, None, &Sources::new(), &mut glyphs).draw();
        let mut page = svg(&drawn, &id);
        // The same layout compose_board made, again, for where each node is.
        let laid = StableLayout::default().layout(&graph, &mut first_diagram);
        let mut boxes = String::from(r#"<g class="nodes" fill="transparent">"#);
        for r in laid.targets() {
            let _ = write!(boxes, r#"<rect class="node" id="node-{0}" data-node="{0}" x="{1:.1}" y="{2:.1}" width="{3:.1}" height="{4:.1}" rx="6"/>"#, r.id, r.x, r.y, r.w, r.h);
        }
        boxes.push_str("</g></svg>");
        page.truncate(page.len() - "</svg>".len());
        page.push_str(&boxes);
        std::fs::write(out.join(format!("{id}.svg")), page)?;
        println!("{id}: {} nodes, {} targets", graph.nodes.len(), laid.targets().len());
    }
    Ok(())
}
