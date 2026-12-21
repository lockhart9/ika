//! 文字の幅の見積もりと折り返し。図の箱は描く前に大きさが要るが、フォントは読む側で決まるので、
//! 少し大きめに見積もり、余りは箱の余白に吸わせる（足りなくても文字は切れず、余白に食い込むだけ）。

/// 1行の幅（px）
pub(crate) fn width(text: &str, size: f64) -> f64 {
    text.chars().map(em).sum::<f64>() * size
}

/// 等幅フォントの1行の幅（px）
pub(crate) fn mono_width(text: &str, size: f64) -> f64 {
    text.chars()
        .map(|c| if is_wide(c) { 1.0 } else { 0.62 })
        .sum::<f64>()
        * size
}

fn em(c: char) -> f64 {
    match c {
        _ if is_wide(c) => 1.0,
        'i' | 'j' | 'l' | '\'' | '|' | '.' | ',' | ':' | ';' | '!' | 'I' => 0.34,
        ' ' | 'f' | 't' | 'r' | '(' | ')' | '[' | ']' | '{' | '}' | '/' | '-' => 0.42,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.95,
        'A'..='Z' | '&' | '#' | '+' | '=' | '<' | '>' => 0.74,
        _ => 0.62,
    }
}

/// 全角の幅で描かれる文字（日本語・全角記号・絵文字など。欧文以外は広いほうに倒す）
fn is_wide(c: char) -> bool {
    c >= '\u{2010}'
}

/// 行の頭に置かない文字（前の文字に付ける）
fn sticks_to_previous(c: char) -> bool {
    "、。，．・：；？！）」』】〕］｝〉》ーぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮ々…%％,.:;?!)]}"
        .contains(c)
}

/// 行の終わりに置かない文字（次の文字に付ける）
fn sticks_to_next(c: char) -> bool {
    "（「『【〔［｛〈《([{".contains(c)
}

/// `max`（px）に収まるよう折り返す。日本語は文字のあいだ、欧文は空白で切る。
/// 行数を増やさない範囲で行の長さをそろえ、最後の行に数文字だけ残るのを避ける
pub(crate) fn wrap(text: &str, size: f64, max: f64) -> Vec<String> {
    let units = units(text);
    let lines = fill(&units, size, max);
    if lines.len() < 2 {
        return lines;
    }
    let (mut low, mut high) = (max / lines.len() as f64, max);
    for _ in 0..7 {
        let middle = (low + high) / 2.0;
        if fill(&units, size, middle).len() > lines.len() {
            low = middle;
        } else {
            high = middle;
        }
    }
    fill(&units, size, high)
}

/// 折り返した行の幅の最大
pub(crate) fn block_width(lines: &[String], size: f64) -> f64 {
    lines.iter().map(|l| width(l, size)).fold(0.0, f64::max)
}

/// 途中で切らない単位に分ける
fn units(text: &str) -> Vec<String> {
    let mut units: Vec<String> = Vec::new();
    // 次の文字を、いまの単位に続けるか
    let mut glue = false;
    for c in text.trim().chars() {
        let previous = units.last().and_then(|u| u.chars().last());
        let joins = previous.is_some_and(|p| {
            glue || sticks_to_previous(c) || (!is_wide(p) && p != ' ' && !is_wide(c)) || c == ' '
        });
        match units.last_mut() {
            Some(unit) if joins => unit.push(c),
            _ => units.push(c.to_string()),
        }
        glue = sticks_to_next(c);
    }
    units
}

fn fill(units: &[String], size: f64, max: f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for unit in units {
        if !line.is_empty() && width(&line, size) + width(unit.trim_end(), size) > max {
            lines.push(std::mem::take(&mut line).trim_end().to_string());
        }
        // 1単位だけで長すぎるとき（URL など）は文字で切る
        if width(unit.trim_end(), size) > max {
            for c in unit.chars() {
                if !line.is_empty() && width(&line, size) + width(&c.to_string(), size) > max {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(c);
            }
        } else {
            line.push_str(unit);
        }
    }
    lines.push(line.trim_end().to_string());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_without_losing_text_and_balances_lines() {
        let text = "申請を取り下げたいときは、承認の前なら自分で取り消せる";
        let lines = wrap(text, 10.0, 200.0);
        assert_eq!(lines.concat(), text);
        assert_eq!(lines.len(), 2);
        assert!(block_width(&lines, 10.0) <= 200.0);
        assert!(lines[1].chars().count() > 8, "{lines:?}");
    }

    #[test]
    fn keeps_words_and_punctuation_together() {
        let lines = wrap("PUT request body を送る（確認）。", 10.0, 70.0);
        assert!(
            lines.iter().all(|l| !l.starts_with(['）', '。'])),
            "{lines:?}"
        );
        assert!(lines.iter().all(|l| !l.ends_with('（')), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("request")), "{lines:?}");
    }

    #[test]
    fn breaks_a_word_longer_than_the_line() {
        let lines = wrap("https://example.test/a/very/long/path", 10.0, 60.0);
        assert!(lines.len() > 2);
        assert_eq!(lines.concat(), "https://example.test/a/very/long/path");
    }

    #[test]
    fn empty_text_is_one_empty_line() {
        assert_eq!(wrap("", 10.0, 60.0), [""]);
    }
}
