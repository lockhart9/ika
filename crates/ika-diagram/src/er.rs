//! `er`: ER 図。字下げしない行がエンティティ（`表示名 英名`）、字下げした行が属性
//! （`*名前: 型 {FK} // コメント`。`*` は主キー）、`A 多重度 -- 多重度 B: 関係名` が関係。
//! 線の端はカラスの足で描き、位置は自動で決める。`--` は依存する関係（実線）、`..` は依存しない関係（破線）。
//!
//! ```text
//! プロダクト Project
//!   *name: string
//! ノート Note
//!   *path: string
//!   project: string {FK} // 登録簿の name
//! プロダクト 1 -- 0..* ノート: 属する
//! ```

use crate::canvas::{Canvas, SMALL, SMALL_LINE, Stroke, Tip};
use crate::entity::{self, Row};
use crate::flow::{draw_label, label_lines, label_size};
use crate::layout::{self, Dir, End, Graph};
use crate::text::width;
use crate::{AUTO_WIDTH, Line, ParseError, direction, empty, split_label};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Er {
    pub dir: Option<Dir>,
    pub entities: Vec<Entity>,
    pub relations: Vec<Relation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entity {
    pub name: String,
    /// 英名（省略可）
    pub english: String,
    pub attrs: Vec<Attr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    pub name: String,
    pub ty: String,
    /// `PK`・`FK`・`UK`
    pub keys: Vec<String>,
    pub comment: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    /// エンティティの番号
    pub from: usize,
    pub to: usize,
    pub from_mult: String,
    pub to_mult: String,
    pub name: String,
    /// `..`（依存しない関係）
    pub dashed: bool,
}

const SHAPE: &str =
    "関係は「A 1 -- 0..* B: 関係名」の形で書きます（依存しない関係は -- の代わりに ..）";

pub(crate) fn parse(lines: &[Line]) -> Result<Er, Vec<ParseError>> {
    let mut er = Er::default();
    let mut errors = Vec::new();
    // 関係はエンティティを全部読んでから結ぶ（後ろで宣言したエンティティも引ける）
    let mut pending = Vec::new();
    for line in lines {
        let result = if line.indented {
            attr(line.text).and_then(|attr| match er.entities.last_mut() {
                Some(entity) => {
                    entity.attrs.push(attr);
                    Ok(())
                }
                None => Err("属性の前にエンティティを書きます".into()),
            })
        } else if let Some(dir) = direction(line.text) {
            dir.map(|d| er.dir = Some(d))
        } else if line.text.contains("--") || line.text.contains(" .. ") {
            pending.push(line);
            Ok(())
        } else {
            entity(line.text, &er.entities).map(|e| er.entities.push(e))
        };
        if let Err(message) = result {
            errors.push(ParseError::new(line.no, message));
        }
    }
    for line in pending {
        match relation(line.text, &er.entities) {
            Ok(relation) => er.relations.push(relation),
            Err(message) => errors.push(ParseError::new(line.no, message)),
        }
    }
    if !errors.is_empty() {
        errors.sort_by_key(|e| e.line);
        return Err(errors);
    }
    if er.entities.is_empty() {
        return Err(empty("エンティティ"));
    }
    Ok(er)
}

fn entity(text: &str, existing: &[Entity]) -> Result<Entity, String> {
    let words: Vec<_> = text.split_whitespace().collect();
    let (name, english) = match words.split_last() {
        Some((last, rest)) if !rest.is_empty() && is_ident(last) => (rest.join(" "), *last),
        _ => (words.join(" "), ""),
    };
    if existing
        .iter()
        .any(|e| e.name == name || (!english.is_empty() && e.english == english))
    {
        return Err(format!("エンティティ「{name}」が重複しています"));
    }
    Ok(Entity {
        name,
        english: english.to_string(),
        attrs: Vec::new(),
    })
}

fn is_ident(word: &str) -> bool {
    word.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn attr(text: &str) -> Result<Attr, String> {
    let (text, comment) = match text.split_once(" // ") {
        Some((text, comment)) => (text.trim(), comment.trim()),
        None => (text, ""),
    };
    let mut keys = Vec::new();
    let text = match text.strip_prefix('*') {
        Some(rest) => {
            keys.push("PK".to_string());
            rest.trim()
        }
        None => text,
    };
    // 末尾の `{FK}`・`{PK, FK}`。型の `{ url, title }` などはそのまま残す
    let tags = text
        .strip_suffix('}')
        .and_then(|t| t.rsplit_once('{'))
        .map(|(head, tags)| (head, tags.split(',').map(str::trim).collect::<Vec<_>>()))
        .filter(|(_, tags)| tags.iter().all(|t| matches!(*t, "PK" | "FK" | "UK")));
    let text = match tags {
        Some((head, tags)) => {
            for tag in tags {
                if !keys.iter().any(|k| k == tag) {
                    keys.push(tag.to_string());
                }
            }
            head.trim()
        }
        None => text,
    };
    let (name, ty) = split_label(text).unwrap_or((text, ""));
    if name.is_empty() {
        return Err("属性の名前を書きます（「名前: 型」）".into());
    }
    Ok(Attr {
        name: name.to_string(),
        ty: ty.to_string(),
        keys,
        comment: comment.to_string(),
    })
}

fn relation(text: &str, entities: &[Entity]) -> Result<Relation, String> {
    let (head, name) = split_label(text).unwrap_or((text, ""));
    let dashed = !head.contains("--");
    let (left, right) = head
        .split_once(if dashed { " .. " } else { "--" })
        .ok_or(SHAPE)?;
    let (from, from_mult) = left.trim().rsplit_once(char::is_whitespace).ok_or(SHAPE)?;
    let (to_mult, to) = right.trim().split_once(char::is_whitespace).ok_or(SHAPE)?;
    let find = |name: &str| {
        let name = name.trim();
        entities
            .iter()
            .position(|e| e.name == name || e.english == name)
            .ok_or_else(|| format!("エンティティ「{name}」がありません"))
    };
    for mult in [from_mult, to_mult] {
        if !is_multiplicity(mult) {
            return Err(format!(
                "多重度は 1・0..1・0..*・1..* などで書きます: {mult}"
            ));
        }
    }
    Ok(Relation {
        from: find(from)?,
        to: find(to)?,
        from_mult: from_mult.to_string(),
        to_mult: to_mult.to_string(),
        name: name.to_string(),
        dashed,
    })
}

pub(crate) fn is_multiplicity(text: &str) -> bool {
    !text.is_empty()
        && text.split("..").count() <= 2
        && text
            .split("..")
            .all(|part| part == "*" || part == "n" || part == "m" || part.parse::<u32>().is_ok())
}

/// 多重度のカラスの足
fn tip(mult: &str) -> Tip {
    let (low, high) = mult.split_once("..").unwrap_or((
        match mult {
            "*" | "n" | "m" => "0",
            other => other,
        },
        mult,
    ));
    match (low == "0", high == "1") {
        (true, true) => Tip::ZeroOrOne,
        (false, true) => Tip::One,
        (true, false) => Tip::ZeroOrMore,
        (false, false) => Tip::OneOrMore,
    }
}

/// 線の端に添える文字の大きさ（両端の大きいほう）
pub(crate) fn end_size(a: &str, b: &str) -> (f64, f64) {
    let w = width(a, SMALL).max(width(b, SMALL));
    if w > 0.0 {
        (w + 6.0, SMALL_LINE)
    } else {
        (0.0, 0.0)
    }
}

pub(crate) fn render(er: &Er) -> String {
    let boxes: Vec<entity::Entity> = er
        .entities
        .iter()
        .map(|e| entity::Entity {
            title: &e.name,
            sub: e.english.clone(),
            italic: false,
            parts: vec![
                e.attrs
                    .iter()
                    .map(|a| Row {
                        keys: &a.keys,
                        name: &a.name,
                        ty: &a.ty,
                        comment: &a.comment,
                        class: "",
                    })
                    .collect(),
            ],
        })
        .collect();
    let build = |_| Graph {
        nodes: boxes
            .iter()
            .map(|b| {
                let (w, h) = b.size();
                layout::Node {
                    w,
                    h,
                    group: None,
                    center_port: false,
                }
            })
            .collect(),
        edges: er
            .relations
            .iter()
            .map(|r| layout::Edge {
                from: End::Node(r.from),
                to: End::Node(r.to),
                label: (!r.name.is_empty()).then(|| label_size(&label_lines(&r.name))),
                end_text: end_size(&r.from_mult, &r.to_mult),
                fan: None,
            })
            .collect(),
        groups: Vec::new(),
        node_gap: 36.0,
        stub: 24.0,
        align_start: false,
    };
    let layout = match er.dir {
        Some(dir) => layout::layout(&build(dir), dir),
        None => layout::auto(build, AUTO_WIDTH).1,
    };
    let mut canvas = Canvas::default();
    for (relation, route) in er.relations.iter().zip(&layout.edges) {
        let stroke = if relation.dashed {
            Stroke::Dashed
        } else {
            Stroke::Solid
        };
        canvas.line(
            &route.points,
            stroke,
            tip(&relation.from_mult),
            tip(&relation.to_mult),
        );
        draw_label(&mut canvas, route, &relation.name);
        canvas.end_text(&route.points, true, &relation.from_mult);
        canvas.end_text(&route.points, false, &relation.to_mult);
    }
    for (b, r) in boxes.iter().zip(&layout.nodes) {
        b.draw(&mut canvas, r);
    }
    canvas.finish(layout.w, layout.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines;

    fn parse_src(src: &str) -> Result<Er, Vec<ParseError>> {
        parse(&lines(src))
    }

    const SAMPLE: &str = "プロダクト Project\n  *name: string\n  status: enum\nノート Note\n  *path: string\nタグ Tag\n  *name: string\n\nプロダクト 1 -- 0..* ノート: 属する\nTag 0..* -- 0..* Note: 付ける\nプロダクト 1 .. 0..1 タグ\n";

    #[test]
    fn parses_entities_attributes_and_relations_by_either_name() {
        let er = parse_src(SAMPLE).unwrap();
        assert_eq!(er.entities.len(), 3);
        assert_eq!(er.entities[0].name, "プロダクト");
        assert_eq!(er.entities[0].english, "Project");
        assert_eq!(er.entities[0].attrs[0].keys, ["PK"]);
        assert_eq!(er.entities[0].attrs[1].ty, "enum");
        assert_eq!(
            er.relations[1],
            Relation {
                from: 2,
                to: 1,
                from_mult: "0..*".into(),
                to_mult: "0..*".into(),
                name: "付ける".into(),
                dashed: false,
            }
        );
        assert!(er.relations[2].dashed);
    }

    #[test]
    fn parses_keys_and_comments_without_touching_types() {
        let er = parse_src(
            "A\n  *id: Id {FK}\n  link: {url, title} | null\n  mail: string {UK} // 小文字にそろえる\n",
        )
        .unwrap();
        let attrs = &er.entities[0].attrs;
        assert_eq!(attrs[0].keys, ["PK", "FK"]);
        assert_eq!(attrs[1].ty, "{url, title} | null");
        assert!(attrs[1].keys.is_empty());
        assert_eq!(
            (attrs[2].ty.as_str(), attrs[2].comment.as_str()),
            ("string", "小文字にそろえる")
        );
    }

    #[test]
    fn rejects_unknown_entities_bad_multiplicities_and_orphan_attributes() {
        let errors = parse_src("  id: int\nA\nA\nA 1 -- 0..* B\nA x -- 1 A\nA -- A\n").unwrap_err();
        let lines: Vec<_> = errors.iter().map(|e| e.line).collect();
        assert_eq!(lines, [1, 3, 4, 5, 6], "{errors:?}");
    }

    #[test]
    fn draws_every_relation_including_to_itself() {
        let html = render(&parse_src(&format!("{SAMPLE}ノート 0..1 -- * ノート: 親\n")).unwrap());
        assert_eq!(html.matches("<path class=\"ikd-e").count(), 4, "{html}");
        assert_eq!(html.matches("class=\"ikd-e ikd-dash\"").count(), 1);
        assert!(html.contains("<li><span><u>PK</u>name</span><i>string</i></li>"));
        for text in ["属する", "付ける", "親", "0..1"] {
            assert!(
                html.contains(&format!("<span>{text}</span>")),
                "{text}: {html}"
            );
        }
    }

    #[test]
    fn multiplicities_become_crow_feet() {
        let got = ["1", "0..1", "*", "0..*", "1..*", "n", "2..5"].map(tip);
        use Tip::*;
        assert_eq!(
            got,
            [
                One, ZeroOrOne, ZeroOrMore, ZeroOrMore, OneOrMore, ZeroOrMore, OneOrMore
            ]
        );
    }
}
