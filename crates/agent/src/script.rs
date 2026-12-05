//! Keeps the board in its meeting's script. A 4B model asked in Chinese drew an English import's
//! "come back later in the day" as 「return in下午」 and "on the right" as 「room on右」. A word in Chinese
//! characters, kana or Hangul on an English board is kept only if the meeting has it: someone said it, the
//! glossary or a saved person writes it so, or it is on the board already. In a Chinese meeting the same holds
//! for kana and Hangul, unless the meeting speaks them. Anything else is asked for once more, then dropped.

use alcyo_board::graph::{foreign_runs, Graph, Utterance};

use crate::sound::Glossary;

/// Everything a word on the board may come from, one entry a line: what was said and by whom, the glossary, the
/// people, and the board's labels, other names, edge labels and groups.
pub fn grounding(graph: &Graph, recent: &[Utterance], next: &Utterance, glossary: &Glossary) -> String {
    let mut out: Vec<&str> = vec![];
    for u in recent.iter().chain([next]) {
        out.push(&u.text);
        out.extend(u.speaker.as_deref());
    }
    for t in &glossary.terms {
        out.push(&t.text);
        out.extend(t.heard.iter().map(String::as_str));
    }
    for p in &glossary.people {
        out.push(&p.name);
        out.extend(p.aliases.iter().map(|a| a.text.as_str()));
    }
    for n in graph.nodes.iter() {
        out.push(&n.label);
        out.extend(n.aliases.iter().map(String::as_str));
    }
    out.extend(graph.edges.iter().filter_map(|e| e.label.as_deref()));
    out.extend(graph.groups.iter().map(|g| g.label.as_str()));
    out.join("\n")
}

/// The words in another script the meeting has, each whole, for the grammar of an English turn.
pub fn kept_words(grounding: &str, english: bool) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for run in foreign_runs(grounding, english) {
        if !out.contains(&run) {
            out.push(run);
        }
    }
    out
}

fn kana(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F)
}

fn hangul(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF)
}

/// Whether a word in another script is foreign to this meeting: never in an English meeting when the meeting has
/// it; in a Chinese one, kana or Hangul unless the meeting speaks that script at all, as a Japanese meeting does.
fn stray(run: &str, english: bool, grounding: &str) -> bool {
    if grounding.contains(run) {
        return false;
    }
    if english {
        return true;
    }
    let script: fn(char) -> bool = if run.chars().any(kana) { kana } else { hangul };
    !grounding.chars().any(script)
}

/// The quoted parts of one command line, as byte ranges of the text inside each 「」.
fn quotes(line: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(open) = line[from..].find('「').map(|i| from + i + '「'.len_utf8()) {
        let Some(close) = line[open..].find('」').map(|i| open + i) else { break };
        out.push(open..close);
        from = close + '」'.len_utf8();
    }
    out
}

/// The words the model wrote on the board, inside 「」, that are foreign to the meeting, in order, each once.
/// The command words outside the quotes (圈出, 待办 and the like) are the command language, not board text.
pub fn stray_words(ops: &str, english: bool, grounding: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for line in ops.lines() {
        for q in quotes(line) {
            for run in foreign_runs(&line[q], english) {
                if stray(&run, english, grounding) && !out.contains(&run) {
                    out.push(run);
                }
            }
        }
    }
    out
}

/// `ops` without the words of [`stray_words`]: each is taken out of its quote and the spacing around it tidied.
/// A quote left empty goes with what introduces it; the line stays if it still says something (a mark without
/// its caption, an edge without its label) and goes if not (an item without its words).
pub fn drop_stray(ops: &str, english: bool, grounding: &str) -> String {
    let words = stray_words(ops, english, grounding);
    if words.is_empty() {
        return ops.to_string();
    }
    let open = '「'.len_utf8();
    let mut kept = vec![];
    for line in ops.lines() {
        let mut out = String::new();
        let mut at = 0;
        let mut emptied = false;
        for q in quotes(line) {
            let mut text = line[q.clone()].to_string();
            for w in &words {
                text = text.replace(w.as_str(), " ");
            }
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let text = text.trim_matches(|c: char| c.is_whitespace() || ",;:，；：、".contains(c)).to_string();
            if text.is_empty() {
                emptied = true;
                out.push_str(line[at..q.start - open].trim_end());
                // What only leads into the quote goes with it: an edge label's colon, a mark's 句 or 注.
                for lead in [" :", " 句", " 注"] {
                    if let Some(rest) = out.strip_suffix(lead) {
                        out = rest.to_string();
                    }
                }
            } else {
                out.push_str(&line[at..q.start]);
                out.push_str(&text);
            }
            at = if text.is_empty() { q.end + '」'.len_utf8() } else { q.end };
        }
        out.push_str(&line[at..]);
        if !emptied || !alcyo_board::graph::parse_ops(&out).is_empty() {
            kept.push(out);
        }
    }
    kept.join("\n")
}

/// Said first in the turn asked again, naming what was written.
pub fn ask_again(words: &[String], english: bool) -> String {
    let quoted: Vec<String> = words.iter().map(|w| format!("「{w}」")).collect();
    if english {
        format!(
            "Your last reply wrote {} on the board, which is not English and was not said in this meeting. Write every word on the board in English, as the speakers said it.",
            quoted.join(", ")
        )
    } else {
        format!("上一次回复在板上写了{}，这场会里没有人这样说。板上只用会上的说法，不要换成别的语言。", quoted.join("、"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alcyo_board::graph::parse_ops;

    fn said(speaker: &str, text: &str) -> Utterance {
        Utterance { speaker: Some(speaker.into()), text: text.into(), pointing: vec![] }
    }

    #[test]
    fn chinese_words_the_english_meeting_never_said_are_found_and_dropped() {
        // As the English import drew them.
        let ops = "T 「Discussion concepts」\nL n22 「Discuss concepts; go off over lunch; return in下午」\nM n23 圈出 「go off over lunch」\nK n23 「One room has two doors; C: three-person room on右」";
        let next = said("C", "Person room on the right, yeah.");
        let ground = grounding(&Graph::default(), &[said("A", "go off and think about it over lunch and then come back later in the day")], &next, &Glossary::default());
        assert_eq!(stray_words(ops, true, &ground), ["下午", "右"], "the command word 圈出 is not board text");
        assert_eq!(
            drop_stray(ops, true, &ground),
            "T 「Discussion concepts」\nL n22 「Discuss concepts; go off over lunch; return in」\nM n23 圈出 「go off over lunch」\nK n23 「One room has two doors; C: three-person room on」"
        );
        // A label that was nothing but the stray word goes with it; a mark or an edge only loses its words.
        assert_eq!(drop_stray("L n1 「下午」\nT 「Plan」", true, &ground), "T 「Plan」");
        assert_eq!(drop_stray("M n2 圈出 注 「右」\nE n1 -> n2 : 「右」\nC n3 「右」", true, &ground), "M n2 圈出\nE n1 -> n2\nC n3");
        assert_eq!(parse_ops(&drop_stray(ops, true, &ground)).len(), 4);
    }

    #[test]
    fn a_name_or_term_the_meeting_has_in_chinese_characters_stays() {
        let mut glossary = Glossary::parse("飞书");
        glossary.people.push(crate::people::Person { id: "p1".into(), name: "周敏".into(), ..Default::default() });
        let mut board = Graph::default();
        board.apply(&parse_ops("T 「王芳's plan」"));
        let next = said("B", "Zhou Min and 李翔 will move the docs to Feishu.");
        let ground = grounding(&board, &[], &next, &glossary);
        let ops = "L n1 「周敏 and 李翔 move docs to 飞书」\nK n1 「王芳 agrees」\nK n1 「明天 done」";
        assert_eq!(stray_words(ops, true, &ground), ["明天"]);
        assert_eq!(kept_words(&ground, true), ["李翔", "飞书", "周敏", "王芳"]);
    }

    #[test]
    fn a_chinese_meeting_keeps_its_characters_but_not_stray_kana_or_hangul() {
        let next = said("A", "下周把发布清单过一遍");
        let ground = grounding(&Graph::default(), &[], &next, &Glossary::default());
        assert!(stray_words("L 「发布清单」 「下周过一遍」", false, &ground).is_empty());
        assert_eq!(stray_words("T 「リリース清单」\nK n1 「확인 하기」", false, &ground), ["リリース", "확인", "하기"]);
        // A meeting that speaks Japanese keeps its kana.
        let jp = grounding(&Graph::default(), &[], &said("A", "リリースは来週です"), &Glossary::default());
        assert!(stray_words("T 「リリース計画」\nL n1 「来週にする」", false, &jp).is_empty());
    }

    #[test]
    fn asking_again_names_the_words_in_the_meetings_language() {
        let words = ["下午".to_string()];
        assert!(ask_again(&words, true).starts_with("Your last reply wrote 「下午」"));
        assert!(!ask_again(&words, true).chars().filter(|c| !"「」下午".contains(*c)).any(alcyo_board::graph::is_han));
        assert!(ask_again(&words, false).contains("「下午」"));
    }
}
