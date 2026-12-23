//! 人が最初に読む「まとめ」（文書の先頭の `## まとめ`。表か箇条書きで3項目まで）の点検。
//! 無くても検証は失敗にせず、`ika check` と書き込みの直後に注意として知らせる

use std::path::Path;

use crate::frontmatter;
use crate::kb::cat::headings;

/// 節の名前
pub const TITLE: &str = "まとめ";
/// この日より前の日付の文書には求めない（決まりができる前に書いたもの。次に直すときに足す）
const SINCE: &str = "2026-12-22";
/// 項目の数の上限
const ITEMS: usize = 3;
/// 1項目の字数の上限（リンク先は数えない）
const CHARS: usize = 120;

/// 直したほうがよいところ。無ければ `None`。
/// 知見は「知見」の節がまとめを兼ね、取り込んだ資料と history.md は写しなので対象にしない
pub fn notice(rel: &Path, text: &str) -> Option<String> {
    let fields = frontmatter::parse(text).ok().flatten()?;
    let field = |key: &str| fields.get(key).map_or("", String::as_str);
    if !matches!(
        field("type"),
        "note" | "decision" | "spec" | "project" | "design"
    ) || field("date") < SINCE
        || rel.ends_with("history.md")
    {
        return None;
    }
    let heads = headings(text);
    let Some(head) = heads
        .iter()
        .find(|h| h.level == 2)
        .filter(|h| h.title == TITLE)
    else {
        return Some(format!("最初の節に「## {TITLE}」がありません"));
    };
    let section: Vec<&str> = text
        .lines()
        .skip(head.line)
        .take(head.end - head.line)
        .collect();
    // 表（項目 | 内容）でも箇条書き（- 結論: …）でも書ける。表は見出し行と区切り行を数えない
    let mut items: Vec<&str> = section
        .iter()
        .filter_map(|line| line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")))
        .filter(|item| !is_blank(item))
        .collect();
    let mut blank = section
        .iter()
        .filter_map(|line| line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")))
        .any(is_blank);
    for row in crate::shape::table_rows(&section) {
        match row.last().filter(|_| row.len() > 1) {
            Some(value) if !value.is_empty() => items.push(value),
            _ => blank = true,
        }
    }
    if blank || items.is_empty() {
        return Some(format!("「{TITLE}」に書いていない項目があります"));
    }
    if items.len() > ITEMS {
        return Some(format!(
            "「{TITLE}」が {} 項目あります（{ITEMS} 項目まで）",
            items.len()
        ));
    }
    let longest = items.iter().map(|item| visible_chars(item)).max()?;
    (longest > CHARS)
        .then(|| format!("「{TITLE}」に {longest} 字の項目があります（1項目 {CHARS} 字まで）"))
}

/// `結論:` のように、名前だけで中身が無い
fn is_blank(item: &str) -> bool {
    let item = item.trim();
    item.is_empty() || item.ends_with([':', '：'])
}

/// 画面に出る字数。`[文](リンク先)` のリンク先を除く
pub(crate) fn visible_chars(item: &str) -> usize {
    let mut count = 0;
    let mut rest = item.trim();
    while let Some(at) = rest.find("](") {
        count += rest[..at].chars().count();
        rest = rest[at..].find(')').map_or("", |end| &rest[at + end + 1..]);
    }
    count + rest.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(kind: &str, date: &str, body: &str) -> Option<String> {
        let text = format!("---\ntitle: t\ntype: {kind}\ndate: {date}\n---\n\n{body}");
        notice(Path::new("kb/tech/x.md"), &text)
    }

    #[test]
    fn accepts_a_short_summary_as_the_first_section() {
        let body = "一行説明\n\n## まとめ\n\n- 結論: A にする\n- 今: 実装済み\n- あなたがすること: なし\n\n## 背景\n\n- 1\n- 2\n- 3\n- 4\n";
        for kind in ["note", "decision", "spec", "project"] {
            assert_eq!(check(kind, "2026-12-22", body), None, "{kind}");
        }
        // リンク先は字数に入れない
        let link = format!("## まとめ\n\n- 結論: [根拠]({})\n", "a/".repeat(100));
        assert_eq!(check("note", "2026-12-22", &link), None);
    }

    #[test]
    fn reports_missing_blank_and_long_summaries() {
        let say = |body: &str| check("note", "2026-12-22", body).unwrap_or_default();
        assert!(say("## 要点\n\n- a\n").contains("ありません"));
        assert!(say("## 背景\n\na\n\n## まとめ\n\n- 結論: b\n").contains("ありません"));
        assert!(say("## まとめ\n\n- 結論:\n- 今: a\n").contains("書いていない"));
        assert!(say("## まとめ\n\n## 詳細\n\n- a\n").contains("書いていない"));
        assert!(say("## まとめ\n\n- a\n- b\n- c\n- d\n").contains("4 項目"));
        assert!(say(&format!("## まとめ\n\n- {}\n", "あ".repeat(121))).contains("121 字"));
    }

    #[test]
    fn skips_old_documents_and_other_kinds() {
        assert_eq!(check("note", "2026-12-21", "## 要点\n"), None);
        assert_eq!(check("insight", "2026-12-22", "## 知見\n"), None);
        assert_eq!(check("source", "2026-12-22", "# 原本\n"), None);
        let text = "---\ntype: note\ndate: 2026-12-22\n---\n\n## 現状\n";
        assert_eq!(notice(Path::new("kb/projects/a/history.md"), text), None);
    }
}
