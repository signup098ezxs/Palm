//! What a mod's author writes about each runner, in the README, the mod's page or a file name.
//! Only a plain statement counts: "tested on Vodka", "does not work on LMB". A runner that is
//! merely named, or named with a doubt ("should work", "not tested on"), says nothing, and an
//! author who says both is not taken at either word. Whether files can be installed is never asked.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// The runners Palm knows, by the name `runner::kind` gives them, with PortWatch's id for each.
/// Add a runner here, its spelling in `named`, and its mark in `mark`.
pub const RUNNERS: [(&str, &str); 4] =
    [("Vodka", "vodka"), ("Shadder", "shadder"), (crate::runner::LMB, "larp-more-better"), (crate::runner::SUSPECT, "victory-suspect")];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub runner: String,
    pub yes: bool,
    /// The author's own words, or the file's name.
    pub quote: String,
}

fn re(s: &str) -> Regex {
    Regex::new(s).unwrap()
}

/// In the text below, runners are written as `§V`, `§S`, `§L` and `§C`, so every rule sees one spelling.
fn mark(runner: &str) -> char {
    match runner {
        "Vodka" => 'V',
        "Shadder" => 'S',
        crate::runner::SUSPECT => 'C',
        _ => 'L',
    }
}

static FORKS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bvodka[\s_-]*(?:rdna|biscuit|like|based|compatible)\b|\b(?:vodka|shadder|larp|victory-suspect)[\w-]*\.exe\b|\bvodka(?:['’]s|[\s_-]+(?:folder|patcher|install\w*|log|launcher['’]s))\b"));
static VODKA: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bvodka\b"));
static SHADDER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bshadder\b"));
/// Only by its full name: police mods are full of suspects.
static SUSPECT: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bvictory[\s_-]?suspect\b"));
static LONG_LMB: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\blarp[\s_-]?more[\s_-]?better\b(?:\s*\(LMB\))?"));
static SHORT_LMB: LazyLock<Regex> = LazyLock::new(|| re(r"\bLMB\b"));
/// LMB is also the left mouse button.
static MOUSE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\brmb\b|\bmouse\b|\bclick|\bhold\b|\bdrag|\bpress"));

fn named(clause: &str, lmb: bool) -> String {
    let s = FORKS.replace_all(clause, "fork");
    let s = VODKA.replace_all(&s, "§V");
    let s = SHADDER.replace_all(&s, "§S");
    let s = SUSPECT.replace_all(&s, "§C");
    let s = LONG_LMB.replace_all(&s, "§L").into_owned();
    if (lmb || s.contains('§')) && !MOUSE.is_match(&s) { SHORT_LMB.replace_all(&s, "§L").into_owned() } else { s }
}

/// Runners in a row: "Vodka, Shadder and LMB".
const ROW: &str = r"(?:(?:the\s+)?§[VSLC](?:\s+v?\d[\w.+-]*)?\s*(?:,|/|&|and|or|,\s*and)\s*)*(?:the\s+)?";
static NO: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        re(&format!(r"(?i)\b(?:(?:does|do|will|is|are)\s+not|doesn['’]t|don['’]t|won['’]t|isn['’]t|cannot|can['’]t)\s+(?:currently\s+|yet\s+)?(?:work|run|load|support|supported|compatible|working)\s+(?:(?:on|with|under|in|by)\s+)?{ROW}§([VSLC])")),
        re(r"(?i)§([VSLC])\s*(?:is|are|:|-|–|—)?\s*(?:currently\s+|yet\s+)?(?:not\s+(?:yet\s+|currently\s+)?(?:supported|compatible)|unsupported|incompatible)\b"),
        re(&format!(r"(?i)\b(?:incompatible\s+with|no\s+support\s+for|not\s+(?:compatible\s+with|supported\s+on|for))\s+{ROW}§([VSLC])")),
    ]
});
static YES: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"(?i)\b(?:works?|working|runs|running|played|tested|tried|compatible|compatibility|supports?|supported|confirmed|verified)\b(?:[^§]{{0,80}}\b(?:on|with|under|through|via|by|in|for|across|only|as)\b[^§]{{0,160}}|[\s:(]*{ROW})§[VSLC]|\b(?:supports|supported)\b[^§]{{0,120}}§[VSLC]|§[VSLC][^§]{{0,30}}?\b(?:works|supported|tested|compatible|compatibility|confirmed|verified)\b"
    ))
});
/// "Needs Vodka", "a car loader for the Vodka and LMB launchers": what the mod is made for.
static FOR: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(r"(?i)\b(?:(?:needs?|requires?|(?:made|built|designed|written|mod|mods|loader|plugin|trainer|menu|script|version|build|edition|add-on|addon)\s+for)\s+(?:either\s+)?){ROW}§[VSLC]"))
});
static DOUBT: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\b(?:not|never|no|nor|without|cannot|\w+n['’]t|untested|should|may|might|could|would|expect\w*|except|plan(?:s|ned)?|coming|soon|pending|simulated|outside|if|unless|unverified|conditional|experimental|wip|install(?:er|ers|ing)|repair\w*|select|choose|pick|finds?|setups?|layouts?|looks?\s+for|(?:auto-?)?detect\w*|thanks|credits?|affiliated|contributors?|bugs?|crash\w*|problems?|issues?|fix(?:ed|es)?|later|future|todo|unlike|than|instead|previously|formerly|used\s+to|partial\w*|limited|ask|request\w*)\b|\?")
});
static CELL_YES: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:works?|working|supported|compatible|tested|confirmed|verified)\b"));
static CELL_NO: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:not\s+(?:supported|compatible|working)|unsupported|incompatible|does(?:\s+not|n['’]t)\s+work)\b"));
static STATUS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(?:status|support(?:ed)?|compatib\w+|works|tested)\b"));
static END: LazyLock<Regex> = LazyLock::new(|| re(r"[.!?;]\s+|\s+[·✣]\s+|\s+(?:but|however|while|whereas)\s+|[.!?;]$"));
static MARKUP: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)<!--.*?-->|<[^>]*>|!\[[^\]]*\]\([^)]*\)|[*`]|__"));
static FENCE: LazyLock<Regex> = LazyLock::new(|| re(r"(?m)^\s*(?:```|~~~).*$"));
static LINKS: LazyLock<Regex> = LazyLock::new(|| re(r"\[([^\]]*)\]\([^)]*\)"));
static LIST: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*(?:[-+•>#]+|\d+[.)])\s"));

/// `(runner's mark, works, the words that say so)` of one clause.
fn clause(raw: &str, lmb: bool, out: &mut Vec<(char, bool, String)>) {
    let s = named(raw, lmb);
    if !s.contains('§') {
        return;
    }
    let mut add = |m: char, yes: bool| out.push((m, yes, short(raw)));
    let mut no = false;
    for r in NO.iter() {
        for c in r.captures_iter(&s) {
            no = true;
            // A row before it is refused just the same.
            c[0].match_indices('§').filter_map(|(i, _)| c[0][i..].chars().nth(1)).for_each(|m| add(m, false));
        }
    }
    if no || DOUBT.is_match(&s) || !(FOR.is_match(&s) || YES.is_match(&s)) {
        return;
    }
    s.match_indices('§').filter_map(|(i, _)| s[i..].chars().nth(1)).for_each(|m| add(m, true));
}

fn short(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= 160 { s } else { format!("{}…", s.chars().take(159).collect::<String>().trim_end()) }
}

/// A table row that names one runner first and its status after it.
fn row(cells: &[String], head: &[String], lmb: bool, out: &mut Vec<(char, bool, String)>) {
    let Some(first) = cells.iter().find(|c| !c.is_empty()) else { return };
    let marks: Vec<char> = { let s = named(first, true); s.match_indices('§').filter_map(|(i, _)| s[i..].chars().nth(1)).collect() };
    if marks.is_empty() || !(lmb || first.len() < 60) {
        return;
    }
    for (i, c) in cells.iter().enumerate().filter(|(_, c)| *c != first) {
        let told = head.get(i).is_some_and(|h| STATUS.is_match(h));
        let (tick, cross) = (["✅", "✔", "☑", "🟢"].iter().any(|t| c.starts_with(t)), ["❌", "✖", "✗", "🔴"].iter().any(|t| c.starts_with(t)));
        let bare = c.trim_start_matches(|x: char| !x.is_alphanumeric());
        let yes = if CELL_NO.is_match(bare) || told && (cross || bare.eq_ignore_ascii_case("no")) {
            false
        } else if !DOUBT.is_match(c) && (CELL_YES.is_match(bare) || told && (tick || bare.eq_ignore_ascii_case("yes"))) {
            true
        } else {
            continue;
        };
        marks.iter().for_each(|m| out.push((*m, yes, short(&format!("{first}: {c}")))));
        return;
    }
}

/// What a text by the author says. At most one word per runner.
pub fn read(text: &str) -> Vec<Said> {
    let text = FENCE.replace_all(text, "~~~");
    let text = MARKUP.replace_all(&text, "");
    let text = LINKS.replace_all(&text, "$1");
    let lmb = LONG_LMB.is_match(&text);
    let mut out = vec![];
    let (mut code, mut head, mut para) = (false, vec![], String::new());
    let flush = |para: &mut String, out: &mut Vec<_>| {
        let mut from = 0;
        for m in END.find_iter(para) {
            clause(&para[from..m.start()], lmb, out);
            from = m.end();
        }
        clause(&para[from..], lmb, out);
        para.clear();
    };
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("~~~") {
            code = !code;
        }
        if t.starts_with('|') {
            flush(&mut para, &mut out);
            let cells: Vec<String> = t.trim_matches('|').split('|').map(|c| c.trim().to_string()).collect();
            if head.is_empty() { head = cells } else { row(&cells, &head, lmb, &mut out) }
            continue;
        }
        head.clear();
        // Wrapped lines are one sentence; a list item, a heading or a gap starts a new one.
        if t.is_empty() || code || LIST.is_match(line) {
            flush(&mut para, &mut out);
        }
        if !code {
            para.push_str(t);
            para.push(' ');
        }
        if t.starts_with('#') {
            flush(&mut para, &mut out);
        }
    }
    flush(&mut para, &mut out);
    settle(out)
}

/// Release files named after a runner: the author built that one for it.
pub fn files<'a>(names: impl Iterator<Item = &'a str>) -> Vec<Said> {
    let mut out = vec![];
    for n in names {
        let s = named(&n.replace('_', "-"), true);
        s.match_indices('§').filter_map(|(i, _)| s[i..].chars().nth(1)).for_each(|m| out.push((m, true, n.to_string())));
    }
    settle(out)
}

fn settle(all: Vec<(char, bool, String)>) -> Vec<Said> {
    RUNNERS
        .iter()
        .filter_map(|(name, _)| {
            let mut mine = all.iter().filter(|a| a.0 == mark(name));
            let (_, yes, quote) = mine.next()?;
            mine.all(|a| a.1 == *yes).then(|| Said { runner: (*name).into(), yes: *yes, quote: quote.clone() })
        })
        .collect()
}

/// The text's word first, then the files' for runners it does not mention.
pub fn join(mut text: Vec<Said>, files: Vec<Said>) -> Vec<Said> {
    text.extend(files.into_iter().filter(|f| !text.iter().any(|t| t.runner == f.runner)).collect::<Vec<_>>());
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(text: &str) -> String {
        read(text).iter().map(|s| format!("{}{}", if s.yes { "+" } else { "-" }, mark(&s.runner))).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn only_plain_statements_count() {
        for (text, want) in [
            ("Tested in game on LMB with VISE 0.9.0. Not tested on VODKA yet: feedback welcome.\nlarp-more-better", "+L"),
            ("It works with **VODKA** and **Larp More Better**, and has its own menu.", "+V +L"),
            ("Made and tested under Vodka and larp-more-better.", "+V +L"),
            ("Add-on car loader for the <b>Vodka</b> and <b>LarpMoreBetter</b> launchers.<br>", "+V +L"),
            ("- VODKA 0.7.6+ or larp-more-better 0.6.1+", ""),
            ("Needs VODKA 0.7.6+ or larp-more-better 0.6.1+", "+V +L"),
            ("Does not work on Shadder. Works on Vodka.", "+V -S"),
            ("It doesn't support Vodka or Shadder.", "-V -S"),
            ("LMB is not supported, use Vodka.", "-L"),
            ("Shadder: unsupported", "-S"),
            ("Tested on Vodka, LMB and VIctory Suspect 2.2.1.", "+V +L +C"),
            ("Does not work on victory-suspect.", "-C"),
            ("Works with every suspect you arrest. Tested on Vodka.", "+V"),
            ("Works with: Vodka, LMB", "+V +L"),
            ("Tested on\nVodka 0.8.1 by the author.", "+V"),
            ("Not tested on\nVodka 0.8.1.", ""),
        ] {
            assert_eq!(says(text), want, "{text}");
        }
    }

    #[test]
    fn a_name_or_a_doubt_is_no_word() {
        for text in [
            "The setup auto-detects VODKA, SHADDER and LARP More Better.",
            "It should work on Vodka.",
            "Works on vodka-rdna.",
            "Hold LMB to drag, works with the RMB too.",
            "Thanks to the Vodka team, whose work this supports.",
            "Copy it into the mods folder beside vodka.exe.",
            "Vodka does not support HDR.",
            "Runs without Vodka.",
            "Run Install.bat and select your VODKA folder.",
            "Everything except VODKA is being tested.",
            "Installing on supported LMB setups turns this off. (larp-more-better)",
            "Run harness.exe vodka to check it.",
            "```\ntested on Vodka\n```",
            // Said both ways: neither counts.
            "Works on Vodka.\n\nDoes not work on Vodka.",
        ] {
            assert_eq!(says(text), "", "{text}");
        }
    }

    #[test]
    fn reads_tables_and_file_names() {
        let table = "| Runner | Version | Status |\n|---|---|---|\n| Vodka | 0.8.1 | ✅ |\n| Shadder | 11 | not supported |\n| Larp More Better | 0.6.3 | works |";
        assert_eq!(says(table), "+V -S +L");
        // A tick under some other heading says nothing about the runner.
        assert_eq!(says("| Runner | Needs files |\n|---|---|\n| Vodka | ✅ |\n| Shadder | no |"), "");
        let f = files(["Mod-v1-Vodka-x64.zip", "Mod_v1_larp-more-better.zip", "Mod-vodka-rdna.zip", "Mod-larp.zip"].into_iter());
        assert_eq!(f.iter().map(|s| (s.runner.as_str(), s.quote.as_str())).collect::<Vec<_>>(), [("Vodka", "Mod-v1-Vodka-x64.zip"), ("LMB", "Mod_v1_larp-more-better.zip")]);
        assert_eq!(join(read("Does not work on Vodka."), f).iter().map(|s| s.yes).collect::<Vec<_>>(), [false, true]);
    }
}
