//! 表と図で読める形になっているかの点検: 箇条書きの多すぎ・長いセル・説明のない画像と、
//! 要件書・設計書の書き漏れ（ひな形の節が無い・空・表の欄が空）。
//! 無くても検証は失敗にせず、`ika check` と書き込みの直後に注意として知らせる

use std::path::Path;

use crate::frontmatter;
use crate::kb::cat::headings;
use crate::templates;

/// この日より前の日付の文書には求めない（決まりができる前に書いたもの）
const SINCE: &str = "2026-12-23";
/// 1つの節に置く箇条書きの上限（一番上の階層）
const ITEMS: usize = 5;
/// 表の1セルの字数の上限（リンク先は数えない）
const CELL_CHARS: usize = 60;
/// 箇条書きが多くてよい節。README の2つは CLI が行として扱い、残りはリンクの一覧
const LISTS: &[&str] = &["現状", "課題・次の打ち手", "関連", "出典"];
/// 書き方の案内の行。残っていても中身には数えない
const GUIDE: &str = "（記入:";
/// 要件書が実装されるまで空でよい節
const RECORD: &str = "実装の記録";

/// 直したほうがよいところ。無ければ空
pub fn notices(rel: &Path, text: &str) -> Vec<String> {
    let Some(fields) = frontmatter::parse(text).ok().flatten() else {
        return Vec::new();
    };
    let field = |key: &str| fields.get(key).map_or("", String::as_str);
    let kind = field("type");
    if !matches!(kind, "note" | "decision" | "spec" | "project" | "design")
        || field("date") < SINCE
        || field("status") == "dropped"
        || rel.ends_with("history.md")
    {
        return Vec::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut found = prose(&lines, frontmatter::head(text).lines().count());
    if matches!(kind, "spec" | "design") {
        found.extend(missing(kind, field("status"), text, &lines));
    }
    found
}

/// 箇条書きの数・セルの長さ・画像の説明。コードブロックの中は見ない
fn prose(lines: &[&str], skip: usize) -> Vec<String> {
    let mut found = Vec::new();
    let mut long_cells = Vec::new();
    let mut fenced = false;
    let mut section = "";
    let (mut items, mut first) = (0, 0);
    let mut close = |section: &str, items: &mut usize, first: usize| {
        if *items > ITEMS && !LISTS.contains(&section) {
            found.push(format!(
                "{first}行目: 箇条書きが {items} 項目あります（1節 {ITEMS} 項目まで。表か図にする）"
            ));
        }
        *items = 0;
    };
    let mut images = Vec::new();
    for (index, line) in lines.iter().enumerate().skip(skip) {
        let number = index + 1;
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if line.starts_with('#') {
            close(section, &mut items, first);
            // 「関連」の下の小見出しは、親の節の扱いを引き継ぐ
            if let Some(title) = line.strip_prefix("## ") {
                section = title.trim();
            }
            continue;
        }
        if is_item(line) {
            if items == 0 {
                first = number;
            }
            items += 1;
        }
        if line.contains("![](") {
            images.push(format!(
                "{number}行目: 画像に代替文がありません（`![何の画像か](...)`。AI は画像の中身を読めない）"
            ));
        }
        // 「まとめ」の字数は summary が見る
        if section != crate::summary::TITLE
            && line.starts_with('|')
            && cells(line)
                .iter()
                .any(|c| crate::summary::visible_chars(c) > CELL_CHARS)
        {
            long_cells.push(number);
        }
    }
    close(section, &mut items, first);
    if let Some(number) = long_cells.first() {
        found.push(format!(
            "{number}行目: 表に {CELL_CHARS} 字を超えるセルがあります（{} 行。1セルに1つの事実）",
            long_cells.len()
        ));
    }
    found.extend(images);
    found
}

/// 要件書・設計書の書き漏れ。求める節はひな形の `##` の見出し
fn missing(kind: &str, status: &str, text: &str, lines: &[&str]) -> Vec<String> {
    let template = templates::get(kind).expect("埋め込み済みのひな形");
    let sections = headings(text);
    let mut found = Vec::new();
    for required in headings(template).iter().filter(|h| h.level == 2) {
        let title = required.title.as_str();
        // 「まとめ」は summary が見る
        if title == crate::summary::TITLE || (title == RECORD && status != "done") {
            continue;
        }
        let Some(head) = sections.iter().find(|h| h.level == 2 && h.title == title) else {
            found.push(format!(
                "節「{title}」がありません（該当しなければ「なし: 理由」と書く）"
            ));
            continue;
        };
        let body = &lines[head.line..head.end];
        let rows = table_rows(body);
        let written = body.iter().any(|line| {
            let line = line.trim();
            !(line.is_empty()
                || line.starts_with('#')
                || line.starts_with('|')
                || line.starts_with(GUIDE)
                || line == "-")
        }) || rows
            .iter()
            .any(|row| row.iter().skip(1).any(|c| !c.is_empty()));
        if !written {
            found.push(format!(
                "節「{title}」が空です（該当しなければ「なし: 理由」と書く）"
            ));
        } else if rows.iter().any(|row| row.iter().any(|c| c.is_empty())) {
            found.push(format!("節「{title}」の表に空の欄があります"));
        }
    }
    found
}

/// 一番上の階層の箇条書き（`- `・`* `・`1. `）
fn is_item(line: &str) -> bool {
    let numbered = line
        .split_once(". ")
        .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    line.starts_with("- ") || line.starts_with("* ") || numbered
}

/// 表の本体の行（見出し行と区切り行を除く）を、セルに分けて返す
pub(crate) fn table_rows<'a>(lines: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut rows = Vec::new();
    let mut body = false;
    for line in lines {
        if !line.starts_with('|') {
            body = false;
        } else if body {
            rows.push(cells(line));
        } else {
            body = line.contains("---") && line.chars().all(|c| "|-: \t".contains(c));
        }
    }
    rows
}

/// `| a | b |` をセルに分ける。`\|` は区切りにしない
fn cells(line: &str) -> Vec<&str> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    let mut cells = Vec::new();
    let (mut start, mut escaped) = (0, false);
    for (at, c) in line.char_indices() {
        if c == '|' && !escaped {
            cells.push(line[start..at].trim());
            start = at + 1;
        }
        escaped = c == '\\' && !escaped;
    }
    cells.push(line[start..].trim());
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(body: &str) -> Vec<String> {
        let text = format!("---\ntype: note\ndate: 2026-12-23\n---\n\n{body}");
        notices(Path::new("kb/tech/x.md"), &text)
    }

    #[test]
    fn reports_long_lists_long_cells_and_images_without_text() {
        assert!(note(&format!("## a\n\n{}", "- x\n".repeat(5))).is_empty());
        assert!(note(&format!("## a\n\n{}", "- x\n".repeat(6)))[0].contains("8行目: 箇条書きが 6"));
        assert!(note(&format!("## a\n\n{}", "1. x\n".repeat(6)))[0].contains("6 項目"));
        for allowed in ["現状", "課題・次の打ち手", "関連"] {
            let body = format!("## {allowed}\n\n{}", "- x\n".repeat(9));
            assert!(note(&body).is_empty(), "{allowed}");
        }
        // コードブロックと子の行は数えない
        assert!(note(&format!("## a\n\n```\n{}```\n", "- x\n".repeat(9))).is_empty());
        assert!(note(&format!("## a\n\n- x\n{}", "  - y\n".repeat(9))).is_empty());

        let cell = |n| format!("## a\n\n| h |\n|---|\n| {} |\n", "あ".repeat(n));
        assert!(note(&cell(60)).is_empty());
        assert!(note(&cell(61))[0].contains("60 字を超えるセル"));
        assert!(note("![](a.png)\n")[0].contains("代替文"));
        assert!(note("![画面](a.png)\n").is_empty());
    }

    #[test]
    fn skips_older_documents() {
        let text = format!(
            "---\ntype: spec\ndate: 2026-12-22\n---\n\n## a\n\n{}",
            "- x\n".repeat(9)
        );
        assert!(notices(Path::new("kb/x.md"), &text).is_empty());
    }

    #[test]
    fn reports_missing_empty_and_half_filled_sections() {
        let spec = |status: &str, text: &str| {
            let body = frontmatter::body(text);
            let text = format!("---\ntype: spec\ndate: 2026-12-23\nstatus: {status}\n---\n{body}");
            notices(Path::new("kb/projects/a/specs/b.md"), &text)
        };
        let template = templates::get("spec").unwrap();
        let blank = spec("draft", template);
        for title in ["背景と目的", "利用の流れ", "状態と例外", "非機能", "要件"]
        {
            assert!(
                blank
                    .iter()
                    .any(|n| n.contains(&format!("「{title}」が空"))),
                "{title}: {blank:?}"
            );
        }
        // 実装の記録は done になってから求める
        assert!(!blank.iter().any(|n| n.contains(RECORD)));
        assert!(spec("done", template).iter().any(|n| n.contains(RECORD)));
        assert!(spec("dropped", template).is_empty());

        let half = spec(
            "draft",
            "## 状態と例外\n\n| 場面 | 起きること |\n|---|---|\n| 空 | a |\n| 上限 | |\n",
        );
        assert!(
            half.iter()
                .any(|n| n.contains("「状態と例外」の表に空の欄"))
        );
        assert!(half.iter().any(|n| n.contains("「要件」がありません")));
        let none = spec("draft", "## 画面\n\nなし: CLI だけ\n");
        assert!(!none.iter().any(|n| n.contains("「画面」")));
    }
}
