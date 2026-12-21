//! `class`: クラス図。字下げしない行がクラス（`名前 : 親 <<abstract>>`）、字下げした行が属性・操作で、
//! `--` で区画を分ける。クラスどうしの関係は、UML の線を文字で書く。
//!
//! ```text
//! 図形 <<abstract>>
//!   + 面積(): 数 {abstract}
//! 円 : 図形
//! 描画できる <<interface>>
//! 円 ..|> 描画できる
//! 画面 1 *-- 0..* 図形: 並べる
//! [保存]
//!   倉庫
//! 画面 ..> 倉庫: 使う
//! ```

use crate::canvas::{Canvas, LINE, SMALL, SMALL_LINE, Stroke, Tip};
use crate::entity::{self, Row};
use crate::er::{end_size, is_multiplicity};
use crate::flow::{draw_group, draw_label, draw_note, label_lines, label_size, title_size};
use crate::layout::{self, Dir, End, Graph};
use crate::text::{block_width, wrap};
use crate::{Line, ParseError, direction, empty, split_label};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Classes {
    pub dir: Option<Dir>,
    pub classes: Vec<Class>,
    pub links: Vec<Link>,
    pub packages: Vec<Package>,
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Class {
    pub name: String,
    /// `<<...>>` の中身（`abstract` なら名前を斜体にする）
    pub stereotype: String,
    /// `--` で分けた区画。ふつうは属性・操作の2つ
    pub compartments: Vec<Vec<Member>>,
    pub package: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// `+ parse()` のような、型を除いた部分
    pub text: String,
    pub ty: String,
    /// `{abstract}`
    pub is_abstract: bool,
    /// `{static}`
    pub is_static: bool,
}

/// クラスどうしの関係。`from`・`to` は書いた順の左・右（クラスの番号）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub start: Tip,
    pub end: Tip,
    /// 点線（実現・依存）
    pub dashed: bool,
    pub from_mult: String,
    pub to_mult: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub title: String,
    pub parent: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub class: usize,
    pub text: String,
}

const LINK: &str = "関係は「A <|-- B」「A 1 *-- 0..* B: 名前」の形で書きます（線は -- か ..、端は <|・|>・<・>・*・o）";

enum Open {
    Class(usize),
    Package(usize),
}

pub(crate) fn parse(lines: &[Line]) -> Result<Classes, Vec<ParseError>> {
    let mut out = Classes::default();
    // 名前で引くものは、クラスを全部読んでから結ぶ（後ろで宣言したクラスも書ける）
    let mut parents: Vec<(usize, usize, String)> = Vec::new();
    let mut links = Vec::new();
    let mut notes = Vec::new();
    let mut errors = Vec::new();
    let mut open: Vec<(usize, Open)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        while open
            .last()
            .is_some_and(|(indent, _)| *indent >= line.indent)
        {
            open.pop();
        }
        let text = line.text;
        let mut fail = |message: String| errors.push(ParseError::new(line.no, message));
        if let Some((_, Open::Class(at))) = open.last() {
            let compartments = &mut out.classes[*at].compartments;
            if text == "--" {
                compartments.push(Vec::new());
            } else {
                compartments
                    .last_mut()
                    .expect("1つは必ずある")
                    .push(member(text));
            }
            continue;
        }
        if open.is_empty() && line.indented {
            fail("属性・操作の前にクラスを書きます".into());
            continue;
        }
        let package = match open.last() {
            Some((_, Open::Package(p))) => Some(*p),
            _ => None,
        };
        if let Some(dir) = direction(text) {
            match dir {
                Ok(dir) => out.dir = Some(dir),
                Err(message) => fail(message),
            }
        } else if let Some(title) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
            if lines.get(i + 1).is_some_and(|l| l.indent > line.indent) {
                open.push((line.indent, Open::Package(out.packages.len())));
                out.packages.push(Package {
                    title: title.trim().to_string(),
                    parent: package,
                });
            } else {
                fail(format!(
                    "枠「{title}」の中身を、次の行から字下げして書きます"
                ));
            }
        } else if let Some(rest) = text.strip_prefix("note ") {
            match split_label(rest) {
                Some((name, body)) if !name.is_empty() && !body.is_empty() => {
                    notes.push((line.no, name.to_string(), body.to_string()));
                }
                _ => fail("「note クラス: 文」の形で書きます".into()),
            }
        } else if is_link(text) {
            links.push(line);
        } else {
            match header(text, &out.classes) {
                Ok((mut class, found)) => {
                    class.package = package;
                    let at = out.classes.len();
                    parents.extend(found.into_iter().map(|p| (line.no, at, p)));
                    out.classes.push(class);
                    open.push((line.indent, Open::Class(at)));
                }
                Err(message) => fail(message),
            }
        }
    }
    let classes = &out.classes;
    let find = |name: &str| classes.iter().position(|c| c.name == name);
    for (no, child, parent) in parents {
        match find(&parent) {
            Some(p) if p == child => {
                errors.push(ParseError::new(no, "自分自身は継承できません"));
            }
            Some(p) => out.links.push(inherit(p, child)),
            None => errors.push(ParseError::new(
                no,
                format!("親クラス「{parent}」がありません"),
            )),
        }
    }
    for line in links {
        match link(line.text, &find) {
            Ok(link) => out.links.push(link),
            Err(message) => errors.push(ParseError::new(line.no, message)),
        }
    }
    for (no, name, text) in notes {
        match find(&name) {
            Some(class) => out.notes.push(Note { class, text }),
            None => errors.push(ParseError::new(no, format!("クラス「{name}」がありません"))),
        }
    }
    if errors.is_empty() && inheritance_loops(&out) {
        errors.push(ParseError::new(1, "継承が循環しています"));
    }
    for (p, package) in out.packages.iter().enumerate() {
        let used = |mut at: Option<usize>| {
            while let Some(i) = at {
                if i == p {
                    return true;
                }
                at = out.packages[i].parent;
            }
            false
        };
        if errors.is_empty() && !out.classes.iter().any(|c| used(c.package)) {
            errors.push(ParseError::new(
                1,
                format!("枠「{}」にクラスがありません", package.title),
            ));
        }
    }
    if !errors.is_empty() {
        errors.sort_by_key(|e| e.line);
        return Err(errors);
    }
    if out.classes.is_empty() {
        return Err(empty("クラス"));
    }
    Ok(out)
}

fn inherit(parent: usize, child: usize) -> Link {
    Link {
        from: parent,
        to: child,
        start: Tip::Triangle,
        end: Tip::None,
        dashed: false,
        from_mult: String::new(),
        to_mult: String::new(),
        name: String::new(),
    }
}

/// 継承・実現の三角がある側を親として、たどって元に戻るか
fn inheritance_loops(classes: &Classes) -> bool {
    let up: Vec<(usize, usize)> = classes
        .links
        .iter()
        .filter_map(|l| match (l.start, l.end) {
            (Tip::Triangle, _) => Some((l.to, l.from)),
            (_, Tip::Triangle) => Some((l.from, l.to)),
            _ => None,
        })
        .collect();
    // 親のいないものから順に外し、残れば循環
    let mut left: Vec<usize> = (0..classes.classes.len()).collect();
    loop {
        let before = left.len();
        let still = left.clone();
        left.retain(|&c| up.iter().any(|(a, b)| *a == c && still.contains(b)));
        if left.is_empty() {
            return false;
        }
        if left.len() == before {
            return true;
        }
    }
}

/// `<|--`・`*--`・`..>` など、空白で区切られた線の記号
fn symbol(word: &str) -> Option<(Tip, bool, Tip)> {
    let (start, rest) = [
        ("<|", Tip::Triangle),
        ("<", Tip::Open),
        ("*", Tip::Diamond),
        ("o", Tip::HollowDiamond),
    ]
    .iter()
    .find_map(|(p, tip)| word.strip_prefix(p).map(|r| (*tip, r)))
    .unwrap_or((Tip::None, word));
    let (dashed, rest) = match (rest.strip_prefix("--"), rest.strip_prefix("..")) {
        (Some(rest), _) => (false, rest),
        (_, Some(rest)) => (true, rest),
        _ => return None,
    };
    let end = match rest {
        "" => Tip::None,
        "|>" => Tip::Triangle,
        ">" => Tip::Open,
        "*" => Tip::Diamond,
        "o" => Tip::HollowDiamond,
        _ => return None,
    };
    Some((start, dashed, end))
}

fn is_link(text: &str) -> bool {
    text.split_whitespace().any(|w| symbol(w).is_some())
}

fn link(text: &str, find: &dyn Fn(&str) -> Option<usize>) -> Result<Link, String> {
    let (head, name) = split_label(text).unwrap_or((text, ""));
    let words: Vec<&str> = head.split_whitespace().collect();
    let at = words.iter().position(|w| symbol(w).is_some()).ok_or(LINK)?;
    let (start, dashed, end) = symbol(words[at]).expect("found");
    let (mut left, mut right) = (&words[..at], &words[at + 1..]);
    let mut from_mult = "";
    let mut to_mult = "";
    if let [rest @ .., mult] = left
        && !rest.is_empty()
        && is_multiplicity(mult)
    {
        (left, from_mult) = (rest, mult);
    }
    if let [mult, rest @ ..] = right
        && !rest.is_empty()
        && is_multiplicity(mult)
    {
        (right, to_mult) = (rest, mult);
    }
    if left.is_empty() || right.is_empty() {
        return Err(LINK.into());
    }
    let class = |words: &[&str]| {
        let name = words.join(" ");
        find(&name)
            .ok_or_else(|| format!("クラス「{name}」がありません（先に名前だけの行で書きます）"))
    };
    Ok(Link {
        from: class(left)?,
        to: class(right)?,
        start,
        end,
        dashed,
        from_mult: from_mult.to_string(),
        to_mult: to_mult.to_string(),
        name: name.to_string(),
    })
}

fn header(text: &str, existing: &[Class]) -> Result<(Class, Vec<String>), String> {
    let (text, stereotype) = match (text.find("<<"), text.find(">>")) {
        (Some(open), Some(close)) if open < close => (
            format!("{}{}", &text[..open], &text[close + 2..]),
            text[open + 2..close].trim().to_string(),
        ),
        (None, _) => (text.to_string(), String::new()),
        _ => return Err("ステレオタイプは <<abstract>> のように書きます".into()),
    };
    let (name, parents) = match split_label(&text) {
        Some((_, "")) => return Err("「:」のあとに親クラスを書きます".into()),
        Some((name, parents)) => (name.to_string(), split_names(parents)),
        None => (text.trim().to_string(), Vec::new()),
    };
    if name.is_empty() {
        return Err("クラス名を書きます".into());
    }
    if existing.iter().any(|c| c.name == name) {
        return Err(format!("クラス「{name}」が重複しています"));
    }
    Ok((
        Class {
            name,
            stereotype,
            compartments: vec![Vec::new()],
            package: None,
        },
        parents,
    ))
}

/// `,` で分ける。`Map<K, V>` のような総称型の中では分けない
fn split_names(text: &str) -> Vec<String> {
    let mut names = vec![String::new()];
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ => {}
        }
        if matches!(c, ',' | '、') && depth == 0 {
            names.push(String::new());
        } else {
            names.last_mut().expect("1つは必ずある").push(c);
        }
    }
    names.iter().map(|n| n.trim().to_string()).collect()
}

/// 型は最後の `:` のあと（`+ parse(): Result` の `Result`）
fn member(text: &str) -> Member {
    let mut text = text;
    let (mut is_abstract, mut is_static) = (false, false);
    loop {
        if let Some(rest) = text.strip_suffix("{abstract}") {
            is_abstract = true;
            text = rest.trim_end();
        } else if let Some(rest) = text.strip_suffix("{static}") {
            is_static = true;
            text = rest.trim_end();
        } else {
            break;
        }
    }
    // 引数の中の `:` は型の区切りにしない
    let arguments = text.rfind(')').map_or(0, |at| at + 1);
    let (text, ty) = match text[arguments..].rfind([':', '：']) {
        Some(at) => {
            let at = arguments + at;
            let sep = text[at..].chars().next().expect("found").len_utf8();
            (text[..at].trim(), text[at + sep..].trim())
        }
        None => (text, ""),
    };
    Member {
        text: text.to_string(),
        ty: ty.to_string(),
        is_abstract,
        is_static,
    }
}

const NOTE_WIDTH: f64 = 200.0;

pub(crate) fn render(classes: &Classes) -> String {
    let boxes: Vec<entity::Entity> = classes
        .classes
        .iter()
        .map(|c| entity::Entity {
            title: &c.name,
            sub: match c.stereotype.as_str() {
                "" => String::new(),
                "abstract" => "abstract".into(),
                other => format!("«{other}»"),
            },
            italic: c.stereotype == "abstract",
            parts: c
                .compartments
                .iter()
                .map(|members| {
                    members
                        .iter()
                        .map(|m| Row {
                            keys: &[],
                            name: &m.text,
                            ty: &m.ty,
                            comment: "",
                            class: match (m.is_abstract, m.is_static) {
                                (true, _) => "ikd-abs",
                                (_, true) => "ikd-static",
                                _ => "",
                            },
                        })
                        .collect()
                })
                .collect(),
        })
        .collect();
    let notes: Vec<Vec<String>> = classes
        .notes
        .iter()
        .map(|n| wrap(&n.text, SMALL, NOTE_WIDTH))
        .collect();
    let mut nodes: Vec<layout::Node> = boxes
        .iter()
        .zip(&classes.classes)
        .map(|(b, c)| {
            let (w, h) = b.size();
            layout::Node {
                w,
                h,
                group: c.package,
                center_port: false,
            }
        })
        .collect();
    let mut edges = Vec::new();
    // 親を上に置く。右側に三角がある線は、左右を入れ替えて配置する
    let flipped: Vec<bool> = classes
        .links
        .iter()
        .map(|l| l.end == Tip::Triangle && l.start != Tip::Triangle)
        .collect();
    for (link, flip) in classes.links.iter().zip(&flipped) {
        let (from, to) = if *flip {
            (link.to, link.from)
        } else {
            (link.from, link.to)
        };
        let tree = (link.start == Tip::Triangle || *flip)
            && link.from_mult.is_empty()
            && link.to_mult.is_empty();
        edges.push(layout::Edge {
            from: End::Node(from),
            to: End::Node(to),
            label: (!link.name.is_empty()).then(|| label_size(&label_lines(&link.name))),
            end_text: end_size(&link.from_mult, &link.to_mult),
            // 同じ親への三角は1つにまとめる
            fan: tree.then_some(u8::from(link.dashed)),
        });
    }
    for (note, lines) in classes.notes.iter().zip(&notes) {
        edges.push(layout::Edge {
            from: End::Node(note.class),
            to: End::Node(nodes.len()),
            label: None,
            end_text: (0.0, 0.0),
            fan: None,
        });
        nodes.push(layout::Node {
            w: block_width(lines, SMALL) + 24.0,
            h: lines.len() as f64 * SMALL_LINE + 14.0,
            group: classes.classes[note.class].package,
            center_port: false,
        });
    }
    let graph = Graph {
        nodes,
        edges,
        groups: classes
            .packages
            .iter()
            .map(|p| layout::Group {
                parent: p.parent,
                title: title_size(&p.title),
            })
            .collect(),
        node_gap: 32.0,
        stub: LINE + 3.0,
        align_start: true,
    };
    let layout = layout::layout(&graph, classes.dir.unwrap_or(Dir::Down));
    let mut canvas = Canvas::default();
    // 枠は親を先に宣言するので、番号の順で外側から描ける
    for (package, r) in classes.packages.iter().zip(&layout.groups) {
        draw_group(&mut canvas, r, &package.title, false);
    }
    for ((link, flip), route) in classes.links.iter().zip(&flipped).zip(&layout.edges) {
        let mut points = route.points.clone();
        if *flip {
            points.reverse();
        }
        let stroke = if link.dashed {
            Stroke::Dashed
        } else {
            Stroke::Solid
        };
        canvas.line(&points, stroke, link.start, link.end);
        draw_label(&mut canvas, route, &link.name);
        canvas.end_text(&points, true, &link.from_mult);
        canvas.end_text(&points, false, &link.to_mult);
    }
    for route in &layout.edges[classes.links.len()..] {
        canvas.line(&route.points, Stroke::Faint, Tip::None, Tip::None);
    }
    for (b, r) in boxes.iter().zip(&layout.nodes) {
        b.draw(&mut canvas, r);
    }
    for (lines, r) in notes.iter().zip(&layout.nodes[boxes.len()..]) {
        draw_note(&mut canvas, r, lines);
    }
    canvas.finish(layout.w, layout.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines;

    fn parse_src(src: &str) -> Result<Classes, Vec<ParseError>> {
        parse(&lines(src))
    }

    #[test]
    fn parses_inheritance_stereotypes_and_compartments() {
        let c = parse_src(
            "Seq : Diagram, 描画 <<x>>\n  - actors: Vec {static}\nDiagram <<abstract>>\n  + source: String\n  --\n  + parse(a: B): Result {abstract}\n描画\n",
        )
        .unwrap();
        assert_eq!(c.links, [inherit(1, 0), inherit(2, 0)]);
        assert_eq!(c.classes[1].stereotype, "abstract");
        assert!(c.classes[0].compartments[0][0].is_static);
        let operation = &c.classes[1].compartments[1][0];
        assert_eq!(
            (operation.text.as_str(), operation.ty.as_str()),
            ("+ parse(a: B)", "Result")
        );
        assert!(operation.is_abstract);
    }

    #[test]
    fn parses_every_kind_of_relation() {
        let c = parse_src(
            "A\nB\nA <|-- B\nA 1 *-- 0..* B: 持つ\nA o-- B\nA --> B\nA -- B\nB ..> A\nB ..|> A\nA .. B\nMap<K, V> : A\n",
        )
        .unwrap();
        let kinds: Vec<_> = c.links[1..]
            .iter()
            .map(|l| (l.start, l.dashed, l.end))
            .collect();
        use Tip::*;
        assert_eq!(
            kinds,
            [
                (Triangle, false, None),
                (Diamond, false, None),
                (HollowDiamond, false, None),
                (None, false, Open),
                (None, false, None),
                (None, true, Open),
                (None, true, Triangle),
                (None, true, None),
            ]
        );
        let owns = &c.links[2];
        assert_eq!(
            (
                owns.from_mult.as_str(),
                owns.to_mult.as_str(),
                owns.name.as_str()
            ),
            ("1", "0..*", "持つ")
        );
        assert_eq!(c.classes[2].name, "Map<K, V>");
    }

    #[test]
    fn packages_nest_and_notes_attach() {
        let c = parse_src("[外]\n  A\n    + x\n  [内]\n    B\nnote A: 注\n").unwrap();
        assert_eq!(c.classes[0].package, Some(0));
        assert_eq!(c.classes[1].package, Some(1));
        assert_eq!(c.packages[1].parent, Some(0));
        assert_eq!(c.classes[0].compartments[0].len(), 1);
        assert_eq!(c.notes[0].class, 0);
    }

    #[test]
    fn rejects_missing_parents_cycles_and_duplicates() {
        let errors = parse_src("A : B").unwrap_err();
        assert!(errors[0].message.contains("「B」がありません"));
        let errors = parse_src("A : B\nB : A").unwrap_err();
        assert!(errors[0].message.contains("循環"));
        let errors = parse_src("  x\nA\nA\nC : C\nD <<x\nA --> Z\nnote Z: x\n[空]").unwrap_err();
        let lines: Vec<_> = errors.iter().map(|e| e.line).collect();
        assert_eq!(lines, [1, 3, 4, 5, 6, 7, 8], "{errors:?}");
    }

    #[test]
    fn parents_sit_above_children_and_share_one_triangle() {
        let html = render(&parse_src("A <<abstract>>\nB : A\nC : A\nC ..|> D\nD").unwrap());
        assert!(
            html.contains("<h4 class=\"ikd-abs\">A<em>abstract</em></h4>"),
            "{html}"
        );
        let triangle = |html: &str| -> Vec<String> {
            html.split("class=\"ikd-hh\" d=\"")
                .skip(1)
                .map(|s| s.split('"').next().unwrap().to_string())
                .collect()
        };
        let drawn = triangle(&html);
        assert_eq!(drawn.len(), 3);
        assert_eq!(drawn[0], drawn[1], "同じ場所に重なる");
        let top = |name: &str| -> f64 {
            let at = html.find(&format!(">{name}<")).unwrap();
            let style = html[..at].rfind("top:").unwrap();
            html[style + 4..]
                .split("px")
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        assert!(top("A") < top("B") && top("D") < top("C"));
    }
}
