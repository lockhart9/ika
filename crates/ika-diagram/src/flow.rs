//! `flow`: フロー、`state`: 状態遷移図。箱を線でつないだ図で、位置は自動で決める（[`crate::layout`]）。
//! 同じ名前は同じ箱なので、合流・ループは名前を書くだけで描ける。
//!
//! ```text
//! 申請 -> ?承認する？
//!   はい: *反映 -> +完了
//!   いいえ: !差し戻し -> ^申請
//! [通知サービス]
//!   キュー {queue} --> 送信
//! 反映 -[非同期]--> キュー
//! note 反映: 失敗したら 3 回まで
//! ```

use crate::canvas::{Canvas, LINE, SMALL, SMALL_LINE, Stroke, TEXT, Tip, br};
use crate::layout::{self, Dir, End, Graph, Rect};
use crate::text::{block_width, width, wrap};
use crate::{AUTO_WIDTH, Line, ParseError, direction, empty, split_label, split_note};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flow {
    /// 状態遷移図（`state`）。箱の形の既定と、ラベルの書き方が違う
    pub state: bool,
    pub dir: Option<Dir>,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    pub shape: Shape,
    pub name: String,
    /// `名前 | 補足` の補足（箱の中に小さく出す）
    pub note: String,
    pub group: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Plain,
    /// `?` 判断
    Decision,
    /// `*` 主役
    Key,
    /// `+` 成功
    Ok,
    /// `!` 問題
    Problem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// 指定なし（`flow` は四角、`state` は角丸、`?` は両端のとがった箱）
    Auto,
    Round,
    Pill,
    Diamond,
    Hexagon,
    Circle,
    Double,
    Ellipse,
    Database,
    Queue,
    Document,
    Subroutine,
    Io,
    Trapezoid,
    Component,
    Actor,
    /// 分岐・合流の棒
    Bar,
    /// `[*]` 開始
    Start,
    /// `[*]` 終了
    End,
    /// `note` の注記
    Note,
}

/// `名前 {db}` の形の名前
const SHAPES: [(&str, Shape); 18] = [
    ("round", Shape::Round),
    ("pill", Shape::Pill),
    ("diamond", Shape::Diamond),
    ("hex", Shape::Hexagon),
    ("circle", Shape::Circle),
    ("double", Shape::Double),
    ("usecase", Shape::Ellipse),
    ("db", Shape::Database),
    ("queue", Shape::Queue),
    ("doc", Shape::Document),
    ("sub", Shape::Subroutine),
    ("io", Shape::Io),
    ("trap", Shape::Trapezoid),
    ("component", Shape::Component),
    ("actor", Shape::Actor),
    ("fork", Shape::Bar),
    ("join", Shape::Bar),
    ("choice", Shape::Diamond),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub from: Target,
    pub to: Target,
    pub stroke: Stroke,
    pub start: Tip,
    pub end: Tip,
    pub label: String,
}

/// 線のつなぎ先（番号）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Node(usize),
    Group(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// 空なら題なし（並行する領域）
    pub title: String,
    pub parent: Option<usize>,
    /// `---` で分けた、並行する領域
    pub region: bool,
}

/// 線の記号（長い順に試す）と、線の種類・始点と終点の印
const LINKS: [(&str, Stroke, Tip, Tip); 9] = [
    ("<-->", Stroke::Dashed, Tip::Arrow, Tip::Arrow),
    ("<->", Stroke::Solid, Tip::Arrow, Tip::Arrow),
    ("-->", Stroke::Dashed, Tip::None, Tip::Arrow),
    ("->", Stroke::Solid, Tip::None, Tip::Arrow),
    ("=>", Stroke::Bold, Tip::None, Tip::Arrow),
    ("--x", Stroke::Solid, Tip::None, Tip::Cross),
    ("--o", Stroke::Solid, Tip::None, Tip::Circle),
    ("--", Stroke::Solid, Tip::None, Tip::None),
    ("..", Stroke::Dashed, Tip::None, Tip::None),
];

/// 名前の中にも出てくるので、前後に空白があるときだけ線とみなす記号
const SPACED: [&str; 5] = ["=>", "--x", "--o", "--", ".."];

/// 1行を箱と線に分けたもの
struct Chain<'a> {
    nodes: Vec<&'a str>,
    links: Vec<Link>,
    /// 最後の線の記号の終わる位置
    end: usize,
}

#[derive(Clone)]
struct Link {
    stroke: Stroke,
    start: Tip,
    tip: Tip,
    label: String,
}

/// 字下げの入れ子
enum Open {
    Group(usize),
    /// 枝の出どころ（鎖の最後の箱）
    Chain(Option<usize>),
}

#[derive(Default)]
struct Parser {
    flow: Flow,
    /// 箱が、名前で枠を指しているだけか（`[名前]`）。その枠の名前と行
    explicit: Vec<(usize, usize)>,
    /// 枠を書いた行
    group_lines: Vec<usize>,
    /// 戻り（`^名前`）の行・箱
    backs: Vec<(usize, usize)>,
    /// `[*]` の箱・属する枠・開始か
    points: Vec<(usize, Option<usize>, bool)>,
    /// 箱が図の中に宣言されているか（`^名前` だけの箱は false）
    declared: Vec<bool>,
}

pub(crate) fn parse(lines: &[Line], state: bool) -> Result<Flow, Vec<ParseError>> {
    let mut parser = Parser::default();
    parser.flow.state = state;
    let mut errors = Vec::new();
    let mut open: Vec<(usize, Open)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        while open
            .last()
            .is_some_and(|(indent, _)| *indent >= line.indent)
        {
            open.pop();
        }
        let result = if open.is_empty() && line.indented {
            Err("最初の行と、枠・枝の外の行は字下げせずに書きます".to_string())
        } else if let Some(dir) = direction(line.text) {
            dir.map(|d| parser.flow.dir = Some(d))
        } else {
            let deeper = lines.get(i + 1).is_some_and(|l| l.indent > line.indent);
            parser.line(line, deeper, &mut open)
        };
        if let Err(message) = result {
            errors.push(ParseError::new(line.no, message));
        }
    }
    parser.finish(errors)
}

impl Parser {
    fn line(
        &mut self,
        line: &Line,
        deeper: bool,
        open: &mut Vec<(usize, Open)>,
    ) -> Result<(), String> {
        let text = line.text;
        let group = open.iter().rev().find_map(|(_, o)| match o {
            Open::Group(g) => Some(*g),
            Open::Chain(_) => None,
        });
        if let Some(rest) = text.strip_prefix("note ") {
            return self.note(line.no, rest, group);
        }
        if text == "---" {
            let Some((_, Open::Group(current))) = open.last_mut() else {
                return Err("「---」（並行する領域の区切り）は枠の中に書きます".into());
            };
            *current = self.split_region(*current);
            self.group_lines.resize(self.flow.groups.len(), line.no);
            return Ok(());
        }
        if let Some(title) = frame(text) {
            if deeper {
                if self.flow.groups.iter().any(|g| g.title == title) {
                    return Err(format!("枠「{title}」が重複しています"));
                }
                if matches!(open.last(), Some((_, Open::Chain(_)))) {
                    return Err("枝の中に枠は書けません".into());
                }
                open.push((line.indent, Open::Group(self.flow.groups.len())));
                self.group_lines.push(line.no);
                self.flow.groups.push(Group {
                    title: title.to_string(),
                    parent: group,
                    region: false,
                });
                return Ok(());
            }
            return Err(format!(
                "枠「{title}」の中身を、次の行から字下げして書きます"
            ));
        }

        // 枝なら、字下げの浅い行の最後の箱から線を引く
        let branch = match open.last() {
            Some((_, Open::Chain(from))) => Some(from.ok_or("戻り（^）の先に枝は書けません")?),
            _ => None,
        };
        let (label, text, trailing) = self.labels(text, branch.is_some())?;
        let mut chain = chain(text)?;
        if let Some(last) = chain.links.last_mut()
            && !trailing.is_empty()
        {
            last.label = trailing.to_string();
        }
        let count = chain.nodes.len();
        let mut ends = Vec::new();
        for (i, raw) in chain.nodes.iter().enumerate() {
            let last = i + 1 == count;
            let alone = count == 1 && branch.is_none();
            ends.push(self.node(line.no, raw, group, last && !alone, last)?);
        }
        if self.flow.state && count == 1 && !trailing.is_empty() {
            self.flow.nodes[ends[0]].note = trailing.to_string();
        }
        if let Some(from) = branch {
            self.connect(
                from,
                ends[0],
                &Link {
                    stroke: Stroke::Solid,
                    start: Tip::None,
                    tip: Tip::Arrow,
                    label: label.to_string(),
                },
            )?;
        }
        for (pair, link) in ends.windows(2).zip(&chain.links) {
            self.connect(pair[0], pair[1], link)?;
        }
        let back = chain.nodes[count - 1].trim().starts_with('^');
        open.push((line.indent, Open::Chain((!back).then(|| ends[count - 1]))));
        Ok(())
    }

    /// 行を（枝のラベル, 鎖, 最後の線のラベル）に分ける
    fn labels<'a>(
        &self,
        text: &'a str,
        branch: bool,
    ) -> Result<(&'a str, &'a str, &'a str), String> {
        if self.flow.state {
            // 状態遷移図では、最後の矢印のあとの「:」から先が線のラベル
            let end = chain(text)?.end;
            if let Some((name, label)) = split_label(&text[end..]) {
                let chain = &text[..end + text[end..].find(name).unwrap_or(0) + name.len()];
                return Ok(("", chain, label));
            }
        }
        if branch && let Some((label, rest)) = split_label(text) {
            return Ok((label, rest, ""));
        }
        Ok(("", text, ""))
    }

    /// 箱を読み、同じ名前があればその箱を返す
    fn node(
        &mut self,
        no: usize,
        raw: &str,
        group: Option<usize>,
        target: bool,
        last: bool,
    ) -> Result<usize, String> {
        let raw = raw.trim();
        if raw == "[*]" {
            return Ok(self.point(group, !target));
        }
        if let Some(title) = frame(raw) {
            let at = self.named(title, group);
            self.explicit.push((no, at));
            return Ok(at);
        }
        let mut chars = raw.chars();
        let first = chars.next();
        if first == Some('^') {
            let name = chars.as_str().trim();
            if name.is_empty() || name.starts_with('^') {
                return Err("戻り（^）のあとに、戻り先の箱の名前を書きます".into());
            }
            if !last {
                return Err("戻り（^）は鎖の最後にだけ書けます".into());
            }
            let at = self.find(name).unwrap_or_else(|| {
                let at = self.push(name, None);
                self.declared[at] = false;
                at
            });
            self.backs.push((no, at));
            return Ok(at);
        }
        let kind = match first {
            Some('?') => NodeKind::Decision,
            Some('*') => NodeKind::Key,
            Some('+') => NodeKind::Ok,
            Some('!') => NodeKind::Problem,
            _ => NodeKind::Plain,
        };
        let rest = if kind == NodeKind::Plain {
            raw
        } else {
            chars.as_str()
        };
        let (name, note) = split_note(rest);
        let (name, shape) = shape(name)?;
        if name.is_empty() {
            return Err("空のノードがあります（-> の前後に名前を書きます）".into());
        }
        let at = self.named(name, group);
        let node = &mut self.flow.nodes[at];
        if node.kind == NodeKind::Plain {
            node.kind = kind;
        }
        if node.shape == Shape::Auto {
            node.shape = shape;
        }
        if !note.is_empty() {
            if !node.note.is_empty() && node.note != note {
                return Err(format!(
                    "同じ名前の箱「{name}」に、違う補足が付いています（同じ名前は同じ箱になります。別の箱なら名前を変えます）"
                ));
            }
            node.note = note.to_string();
        }
        Ok(at)
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.flow.nodes.iter().position(|n| {
            n.name == name && !matches!(n.shape, Shape::Start | Shape::End | Shape::Note)
        })
    }

    fn push(&mut self, name: &str, group: Option<usize>) -> usize {
        self.flow.nodes.push(Node {
            kind: NodeKind::Plain,
            shape: Shape::Auto,
            name: name.to_string(),
            note: String::new(),
            group,
        });
        self.declared.push(true);
        self.flow.nodes.len() - 1
    }

    /// 名前の箱。無ければ作る。枠の中で書いた箱はその枠に入る（別々の枠なら先に書いたほう）
    fn named(&mut self, name: &str, group: Option<usize>) -> usize {
        match self.find(name) {
            Some(at) => {
                self.declared[at] = true;
                // もっと内側の枠で書かれたら、そちらに移す
                let deeper = match (self.flow.nodes[at].group, group) {
                    (Some(old), Some(new)) => self.flow.inside(Some(new), old),
                    (None, _) => true,
                    _ => false,
                };
                if deeper {
                    self.flow.nodes[at].group = group;
                }
                at
            }
            None => self.push(name, group),
        }
    }

    /// `[*]`。線の元なら開始、先なら終了。枠ごとに1つずつ
    fn point(&mut self, group: Option<usize>, start: bool) -> usize {
        let found = self
            .points
            .iter()
            .find(|(_, g, s)| *g == group && *s == start);
        if let Some((at, ..)) = found {
            return *at;
        }
        let at = self.push(if start { "開始" } else { "終了" }, group);
        self.flow.nodes[at].shape = if start { Shape::Start } else { Shape::End };
        self.points.push((at, group, start));
        at
    }

    fn connect(&mut self, from: usize, to: usize, link: &Link) -> Result<(), String> {
        self.flow.edges.push(Edge {
            from: Target::Node(from),
            to: Target::Node(to),
            stroke: link.stroke,
            start: link.start,
            end: link.tip,
            label: link.label.clone(),
        });
        Ok(())
    }

    fn note(&mut self, no: usize, rest: &str, group: Option<usize>) -> Result<(), String> {
        let (name, text) = split_label(rest).ok_or("「note 箱の名前: 文」の形で書きます")?;
        if name.is_empty() || text.is_empty() {
            return Err("「note 箱の名前: 文」の形で書きます".into());
        }
        let to = self.find(name).unwrap_or_else(|| {
            let at = self.push(name, None);
            self.declared[at] = false;
            at
        });
        self.backs.push((no, to));
        let at = self.push(text, self.flow.nodes[to].group.or(group));
        self.flow.nodes[at].shape = Shape::Note;
        self.flow.edges.push(Edge {
            from: Target::Node(to),
            to: Target::Node(at),
            stroke: Stroke::Faint,
            start: Tip::None,
            end: Tip::None,
            label: String::new(),
        });
        Ok(())
    }

    /// 枠を並行する領域に分け、次の領域を返す。最初の区切りで、それまでの中身を1つめの領域に移す
    fn split_region(&mut self, current: usize) -> usize {
        let region = |parent| Group {
            title: String::new(),
            parent: Some(parent),
            region: true,
        };
        let groups = &mut self.flow.groups;
        if !groups[current].region {
            let first = groups.len();
            for group in groups.iter_mut() {
                if group.parent == Some(current) {
                    group.parent = Some(first);
                }
            }
            groups.push(region(current));
            for node in &mut self.flow.nodes {
                if node.group == Some(current) {
                    node.group = Some(first);
                }
            }
            for point in &mut self.points {
                if point.1 == Some(current) {
                    point.1 = Some(first);
                }
            }
            groups.push(region(current));
        } else {
            let parent = groups[current].parent.expect("領域の親");
            groups.push(region(parent));
        }
        groups.len() - 1
    }

    fn finish(mut self, mut errors: Vec<ParseError>) -> Result<Flow, Vec<ParseError>> {
        // 枠と同じ名前の箱は、枠そのものを指す
        let frames: Vec<Option<usize>> = self
            .flow
            .nodes
            .iter()
            .map(|n| {
                self.flow.groups.iter().position(|g| {
                    !g.title.is_empty()
                        && g.title == n.name
                        && !matches!(n.shape, Shape::Start | Shape::End | Shape::Note)
                })
            })
            .collect();
        for &(no, at) in &self.explicit {
            if frames[at].is_none() {
                let name = &self.flow.nodes[at].name;
                errors.push(ParseError::new(no, format!("枠「{name}」がありません")));
            }
        }
        for &(no, at) in &self.backs {
            if !self.declared[at] && frames[at].is_none() {
                let name = &self.flow.nodes[at].name;
                errors.push(ParseError::new(
                    no,
                    format!("「{name}」が図の中にありません（先に出てくる箱の名前を書きます）"),
                ));
            }
        }
        // 枠を指す箱を除いて、番号を詰める
        let mut numbers = Vec::new();
        let mut nodes = Vec::new();
        for (node, frame) in self.flow.nodes.iter().zip(&frames) {
            match frame {
                Some(g) => numbers.push(Target::Group(*g)),
                None => {
                    numbers.push(Target::Node(nodes.len()));
                    nodes.push(node.clone());
                }
            }
        }
        self.flow.nodes = nodes;
        let renumber = |t: Target| match t {
            Target::Node(n) => numbers[n],
            group => group,
        };
        for edge in &mut self.flow.edges {
            edge.from = renumber(edge.from);
            edge.to = renumber(edge.to);
        }
        for (g, group) in self.flow.groups.iter().enumerate() {
            if !self.flow.nodes.iter().any(|n| self.flow.inside(n.group, g)) {
                errors.push(ParseError::new(
                    self.group_lines[g],
                    format!("枠「{}」に箱がありません", group.title),
                ));
            }
        }
        for edge in &self.flow.edges {
            let (group, other) = match (edge.from, edge.to) {
                (Target::Group(g), other) | (other, Target::Group(g)) => (g, other),
                _ => continue,
            };
            let nested = match other {
                Target::Node(n) => self.flow.inside(self.flow.nodes[n].group, group),
                Target::Group(o) => {
                    self.flow.inside(Some(o), group) || self.flow.inside(Some(group), o)
                }
            };
            if nested {
                errors.push(ParseError::new(
                    self.group_lines[group],
                    format!(
                        "枠「{}」とその中の箱は、線でつなげません",
                        self.flow.groups[group].title
                    ),
                ));
            }
        }
        if !errors.is_empty() {
            errors.sort_by_key(|e| e.line);
            return Err(errors);
        }
        if self.flow.nodes.is_empty() {
            return Err(empty("ノード"));
        }
        Ok(self.flow)
    }
}

impl Flow {
    fn inside(&self, mut group: Option<usize>, ancestor: usize) -> bool {
        while let Some(g) = group {
            if g == ancestor {
                return true;
            }
            group = self.groups[g].parent;
        }
        false
    }
}

/// `[名前]` の中身
fn frame(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('[')?.strip_suffix(']')?.trim();
    (!inner.is_empty() && inner != "*" && !inner.contains([']', '['])).then_some(inner)
}

/// 末尾の `{db}` など
fn shape(name: &str) -> Result<(&str, Shape), String> {
    let Some((head, word)) = name
        .strip_suffix('}')
        .and_then(|n| n.rsplit_once('{'))
        .filter(|(head, word)| {
            head.ends_with(char::is_whitespace)
                && !word.is_empty()
                && word.chars().all(|c| c.is_ascii_lowercase())
        })
    else {
        return Ok((name, Shape::Auto));
    };
    match SHAPES.iter().find(|(n, _)| *n == word) {
        Some((_, shape)) => Ok((head.trim(), *shape)),
        None => Err(format!(
            "箱の形「{{{word}}}」はありません（{} のどれか）",
            SHAPES.map(|(n, _)| n).join("・")
        )),
    }
}

fn chain(text: &str) -> Result<Chain<'_>, String> {
    let mut chain = Chain {
        nodes: Vec::new(),
        links: Vec::new(),
        end: 0,
    };
    let mut from = 0;
    while let Some((at, len, link)) = next_link(text, from)? {
        chain.nodes.push(text[from..at].trim());
        chain.links.push(link);
        from = at + len;
        chain.end = from;
    }
    chain.nodes.push(text[from..].trim());
    let bad = |n: &&str| n.is_empty() || n.ends_with(['<', '=']) || n.starts_with('>');
    if chain.links.is_empty() || !chain.nodes.iter().any(bad) {
        return Ok(chain);
    }
    Err(if chain.nodes.iter().any(|n| n.is_empty()) {
        "空のノードがあります（-> の前後に名前を書きます）".into()
    } else {
        "線は ->・-->・=>・<->・--・..・--x・--o のどれかで書きます（ラベルは -[文]-> の形）".into()
    })
}

/// `from` から先で最初の線。位置・長さ・種類
fn next_link(text: &str, from: usize) -> Result<Option<(usize, usize, Link)>, String> {
    for (i, _) in text[from..].char_indices() {
        let at = from + i;
        let rest = &text[at..];
        let after_space = at == 0 || text[..at].ends_with(char::is_whitespace);
        // ラベルつき: `-[文]->`・`=[文]=>`・`<-[文]->`
        if after_space
            && let Some((open, bracket)) = ["<-[", "-[", "=["]
                .iter()
                .find_map(|p| rest.strip_prefix(p).map(|r| (*p, r)))
        {
            let Some(close) = bracket.find(']') else {
                return Err("線のラベルが閉じていません（-[文]-> の形で書きます）".into());
            };
            let tail = &bracket[close + 1..];
            let Some((symbol, stroke, mut start, tip)) = link_at(tail, false) else {
                return Err(
                    "線のラベルのすぐあとに ->・-->・=>・-- などを書きます（-[文]->）".into(),
                );
            };
            if open == "<-[" {
                start = Tip::Arrow;
            }
            return Ok(Some((
                at,
                open.len() + close + 1 + symbol.len(),
                Link {
                    stroke,
                    start,
                    tip,
                    label: bracket[..close].trim().to_string(),
                },
            )));
        }
        if let Some((symbol, stroke, start, tip)) = link_at(rest, true)
            && (!SPACED.contains(&symbol) || after_space)
        {
            return Ok(Some((
                at,
                symbol.len(),
                Link {
                    stroke,
                    start,
                    tip,
                    label: String::new(),
                },
            )));
        }
    }
    Ok(None)
}

fn link_at(text: &str, strict: bool) -> Option<(&'static str, Stroke, Tip, Tip)> {
    LINKS.into_iter().find(|(symbol, ..)| {
        text.strip_prefix(symbol).is_some_and(|rest| {
            let spaced = SPACED.contains(symbol) || !strict;
            !spaced || rest.is_empty() || rest.starts_with(char::is_whitespace)
        })
    })
}

// ---- 描画 ----

/// 箱の文字の折り返し幅
const NAME_WIDTH: f64 = 190.0;
const NOTE_WIDTH: f64 = 200.0;
const LABEL_WIDTH: f64 = 150.0;

struct Text {
    name: Vec<String>,
    note: Vec<String>,
    w: f64,
    h: f64,
}

fn text(node: &Node) -> Text {
    if node.shape == Shape::Note {
        let name = wrap(&node.name, SMALL, NOTE_WIDTH);
        return Text {
            w: block_width(&name, SMALL),
            h: name.len() as f64 * SMALL_LINE,
            name,
            note: Vec::new(),
        };
    }
    // 太字になる箱は少し広い
    let size = if matches!(node.kind, NodeKind::Key | NodeKind::Decision) {
        TEXT * 1.05
    } else {
        TEXT
    };
    let name = wrap(&node.name, size, NAME_WIDTH);
    let note = if node.note.is_empty() {
        Vec::new()
    } else {
        wrap(&node.note, SMALL, NOTE_WIDTH)
    };
    Text {
        w: block_width(&name, size).max(block_width(&note, SMALL)),
        h: name.len() as f64 * LINE + note.len() as f64 * SMALL_LINE,
        name,
        note,
    }
}

fn shape_of(node: &Node, state: bool) -> Shape {
    match (node.shape, node.kind) {
        (Shape::Auto, NodeKind::Decision) => Shape::Hexagon,
        (Shape::Auto, _) if state => Shape::Round,
        (shape, _) => shape,
    }
}

/// 箱の大きさ
fn size(shape: Shape, text: &Text, dir: Dir) -> (f64, f64) {
    let (w, h) = ((text.w + 28.0).max(52.0), text.h + 16.0);
    match shape {
        Shape::Start => (18.0, 18.0),
        Shape::End => (22.0, 22.0),
        Shape::Bar if matches!(dir, Dir::Right | Dir::Left) => (7.0, 64.0),
        Shape::Bar => (84.0, 7.0),
        // 文字の長方形が収まるひし形: 幅と高さを文字の2倍に近づける
        Shape::Diamond => ((text.w * 1.5 + 36.0).max(70.0), text.h * 2.0 + 18.0),
        Shape::Circle | Shape::Double => {
            let extra = if shape == Shape::Double { 26.0 } else { 18.0 };
            let d = text.w.hypot(text.h) + extra;
            (d, d)
        }
        Shape::Ellipse => (text.w * 1.3 + 32.0, text.h * 1.35 + 18.0),
        Shape::Hexagon => (w + 14.0, h),
        Shape::Pill | Shape::Queue | Shape::Io | Shape::Trapezoid | Shape::Subroutine => {
            (w + 12.0, h)
        }
        Shape::Component => (w + 16.0, h + 4.0),
        Shape::Database => (w, h + 16.0),
        Shape::Document => (w, h + 10.0),
        Shape::Actor => (text.w.max(36.0) + 8.0, text.h + 46.0),
        Shape::Note => (text.w + 24.0, text.h + 14.0),
        Shape::Auto | Shape::Round => (w, h),
    }
}

fn graph(flow: &Flow, texts: &[Text], dir: Dir) -> Graph {
    let nodes = flow
        .nodes
        .iter()
        .zip(texts)
        .map(|(node, text)| {
            let shape = shape_of(node, flow.state);
            let (w, h) = size(shape, text, dir);
            let horizontal = matches!(dir, Dir::Right | Dir::Left);
            layout::Node {
                w,
                h,
                group: node.group,
                center_port: matches!(
                    shape,
                    Shape::Diamond | Shape::Circle | Shape::Double | Shape::Start | Shape::End
                ) || (horizontal && shape == Shape::Hexagon),
            }
        })
        .collect();
    let end = |t: Target| match t {
        Target::Node(n) => End::Node(n),
        Target::Group(g) => End::Group(g),
    };
    let edges = flow
        .edges
        .iter()
        .map(|e| {
            let bar = matches!(e.from, Target::Node(n) if flow.nodes[n].shape == Shape::Bar);
            layout::Edge {
                from: end(e.from),
                to: end(e.to),
                label: (!e.label.is_empty()).then(|| label_size(&label_lines(&e.label))),
                end_text: (0.0, 0.0),
                fan: (e.start == Tip::None && !bar).then_some(e.stroke as u8),
            }
        })
        .collect();
    let groups = flow
        .groups
        .iter()
        .map(|g| layout::Group {
            parent: g.parent,
            title: title_size(&g.title),
        })
        .collect();
    Graph {
        nodes,
        edges,
        groups,
        node_gap: 26.0,
        stub: 17.0,
        align_start: false,
    }
}

pub(crate) fn label_lines(label: &str) -> Vec<String> {
    wrap(label, SMALL, LABEL_WIDTH)
}

pub(crate) fn label_size(lines: &[String]) -> (f64, f64) {
    (
        block_width(lines, SMALL) + 8.0,
        lines.len() as f64 * SMALL_LINE + 2.0,
    )
}

/// 枠の題の大きさ
pub(crate) fn title_size(title: &str) -> (f64, f64) {
    if title.is_empty() {
        (0.0, 0.0)
    } else {
        (width(title, SMALL * 1.08), 14.0)
    }
}

/// 枠と題
pub(crate) fn draw_group(canvas: &mut Canvas, r: &Rect, title: &str, region: bool) {
    canvas.rect(
        if region { "ikd-g ikd-region" } else { "ikd-g" },
        r,
        if region { 4.0 } else { 8.0 },
    );
    if !title.is_empty() {
        let r = Rect {
            x: r.x + 10.0,
            y: r.y + 6.0,
            w: title_size(title).0,
            h: SMALL_LINE,
        };
        canvas.text("ikd-gt", &r, &[title.to_string()]);
    }
}

pub(crate) fn draw_label(canvas: &mut Canvas, route: &layout::Route, label: &str) {
    if let Some(r) = &route.label {
        let class = if route.label_in_group {
            "ikd-lb ikd-in"
        } else {
            "ikd-lb"
        };
        canvas.text(class, r, &label_lines(label));
    }
}

pub(crate) fn render(flow: &Flow) -> String {
    let texts: Vec<Text> = flow.nodes.iter().map(text).collect();
    let build = |dir| graph(flow, &texts, dir);
    let (dir, layout) = match flow.dir {
        Some(dir) => (dir, layout::layout(&build(dir), dir)),
        None => layout::auto(build, AUTO_WIDTH),
    };
    let mut canvas = Canvas::default();
    // 外側の枠から順に描く
    let mut order: Vec<usize> = (0..flow.groups.len()).collect();
    order.sort_by_key(|&g| {
        let mut depth = 0;
        let mut parent = flow.groups[g].parent;
        while let Some(p) = parent {
            depth += 1;
            parent = flow.groups[p].parent;
        }
        depth
    });
    for g in order {
        draw_group(
            &mut canvas,
            &layout.groups[g],
            &flow.groups[g].title,
            flow.groups[g].region,
        );
    }
    let horizontal = matches!(dir, Dir::Right | Dir::Left);
    for (edge, route) in flow.edges.iter().zip(&layout.edges) {
        let mut points = route.points.clone();
        // 斜めの縁や丸い縁の図形では、線を縁まで延ばす
        if let Target::Node(n) = edge.from {
            let shape = shape_of(&flow.nodes[n], flow.state);
            extend(&mut points, true, shape, &layout.nodes[n], horizontal);
        }
        if let Target::Node(n) = edge.to {
            let shape = shape_of(&flow.nodes[n], flow.state);
            extend(&mut points, false, shape, &layout.nodes[n], horizontal);
        }
        canvas.line(&points, edge.stroke, edge.start, edge.end);
        draw_label(&mut canvas, route, &edge.label);
    }
    for ((node, text), r) in flow.nodes.iter().zip(&texts).zip(&layout.nodes) {
        draw_node(&mut canvas, node, shape_of(node, flow.state), text, r);
    }
    canvas.finish(layout.w, layout.h)
}

/// 線の端を、外接する四角の縁から図形の縁まで延ばす
fn extend(points: &mut [(f64, f64)], start: bool, shape: Shape, r: &Rect, horizontal: bool) {
    let i = if start { 0 } else { points.len() - 1 };
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let p = points[i];
    // 上下の縁で受ける線の、中央からのずれ（0〜1）
    let off = ((p.0 - cx) / (r.w / 2.0)).abs().min(1.0);
    let inset = match shape {
        Shape::Ellipse if !horizontal => r.h / 2.0 * (1.0 - (1.0 - off * off).sqrt()),
        Shape::Document if !horizontal && p.1 > cy => 7.0,
        Shape::Ellipse => {
            let off = ((p.1 - cy) / (r.h / 2.0)).abs().min(1.0);
            let inset = r.w / 2.0 * (1.0 - (1.0 - off * off).sqrt());
            points[i].0 += if p.0 < cx { inset } else { -inset };
            return;
        }
        Shape::Io | Shape::Trapezoid if horizontal => {
            points[i].0 += if p.0 < cx { 6.0 } else { -6.0 };
            return;
        }
        _ => return,
    };
    points[i].1 += if p.1 < cy { inset } else { -inset };
}

fn draw_node(canvas: &mut Canvas, node: &Node, shape: Shape, text: &Text, r: &Rect) {
    let tone = match node.kind {
        NodeKind::Plain => "",
        NodeKind::Decision => " ikd-q",
        NodeKind::Key => " ikd-key",
        NodeKind::Ok => " ikd-ok",
        NodeKind::Problem => " ikd-bad",
    };
    let class = format!("ikd-s{tone}");
    let thin = format!("ikd-s ikd-nofill{tone}");
    let (x, y, w, h) = (r.x, r.y, r.w, r.h);
    let (right, bottom) = (x + w, y + h);
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    // 文字を置く範囲
    let mut inner = *r;
    match shape {
        Shape::Auto => canvas.rect(&class, r, 5.0),
        Shape::Round => canvas.rect(&class, r, 12.0),
        Shape::Pill => canvas.rect(&class, r, h / 2.0),
        Shape::Hexagon => {
            let side = (h / 2.0).min(14.0);
            canvas.polygon(
                &class,
                &[
                    (x, cy),
                    (x + side, y),
                    (right - side, y),
                    (right, cy),
                    (right - side, bottom),
                    (x + side, bottom),
                ],
            );
        }
        Shape::Diamond => {
            canvas.polygon(&class, &[(cx, y), (right, cy), (cx, bottom), (x, cy)]);
        }
        Shape::Circle => canvas.circle(&class, (cx, cy), w / 2.0),
        Shape::Double => {
            canvas.circle(&class, (cx, cy), w / 2.0);
            canvas.circle(&thin, (cx, cy), w / 2.0 - 4.0);
        }
        Shape::Ellipse => canvas.shape(
            &class,
            &format!(
                "M{x:.1} {cy:.1}A{0:.1} {1:.1} 0 1 1 {right:.1} {cy:.1}A{0:.1} {1:.1} 0 1 1 {x:.1} {cy:.1}Z",
                w / 2.0,
                h / 2.0
            ),
        ),
        Shape::Database => {
            let (top, low, half) = (y + 7.0, bottom - 7.0, w / 2.0);
            canvas.shape(&class, &format!(
                "M{x:.1} {top:.1}A{half:.1} 7 0 0 1 {right:.1} {top:.1}L{right:.1} {low:.1}A{half:.1} 7 0 0 1 {x:.1} {low:.1}Z"
            ));
            canvas.shape(&thin, &format!(
                "M{x:.1} {top:.1}A{half:.1} 7 0 0 0 {right:.1} {top:.1}"
            ));
            inner.y += 12.0;
            inner.h -= 16.0;
        }
        Shape::Queue => {
            let (a, b, half) = (x + 7.0, right - 7.0, h / 2.0);
            canvas.shape(&class, &format!(
                "M{a:.1} {y:.1}L{b:.1} {y:.1}A7 {half:.1} 0 0 1 {b:.1} {bottom:.1}L{a:.1} {bottom:.1}A7 {half:.1} 0 0 1 {a:.1} {y:.1}Z"
            ));
            canvas.shape(&thin, &format!(
                "M{b:.1} {y:.1}A7 {half:.1} 0 0 0 {b:.1} {bottom:.1}"
            ));
            inner.w -= 10.0;
        }
        Shape::Document => {
            let low = bottom - 7.0;
            let quarter = w / 4.0;
            canvas.shape(&class, &format!(
                "M{x:.1} {y:.1}L{right:.1} {y:.1}L{right:.1} {low:.1}Q{0:.1} {1:.1} {cx:.1} {low:.1}T{x:.1} {low:.1}Z",
                right - quarter,
                low - 10.0
            ));
            inner.h -= 10.0;
        }
        Shape::Subroutine => {
            canvas.rect(&class, r, 2.0);
            for at in [x + 6.0, right - 6.0] {
                canvas.shape(&thin, &format!("M{at:.1} {y:.1}L{at:.1} {bottom:.1}"));
            }
        }
        Shape::Io => canvas.polygon(
            &class,
            &[(x + 12.0, y), (right, y), (right - 12.0, bottom), (x, bottom)],
        ),
        Shape::Trapezoid => canvas.polygon(
            &class,
            &[(x + 12.0, y), (right - 12.0, y), (right, bottom), (x, bottom)],
        ),
        Shape::Component => {
            canvas.rect(&class, r, 3.0);
            for at in [cy - 10.0, cy + 3.0] {
                let tab = Rect { x: x - 5.0, y: at, w: 12.0, h: 7.0 };
                canvas.rect(&class, &tab, 1.0);
            }
        }
        Shape::Actor => {
            canvas.circle(&format!("{class} ikd-man"), (cx, y + 9.0), 7.0);
            canvas.shape(&format!("{thin} ikd-man"), &format!(
                "M{cx:.1} {0:.1}L{cx:.1} {1:.1}M{2:.1} {3:.1}L{4:.1} {3:.1}M{5:.1} {6:.1}L{cx:.1} {1:.1}L{7:.1} {6:.1}",
                y + 16.0, y + 29.0, cx - 11.0, y + 21.0, cx + 11.0, cx - 9.0, y + 40.0, cx + 9.0
            ));
            inner.y += 42.0;
            inner.h -= 42.0;
        }
        Shape::Bar | Shape::Start => {
            canvas.rect("ikd-solid", r, if shape == Shape::Bar { 2.0 } else { w / 2.0 });
            return;
        }
        Shape::End => {
            canvas.circle("ikd-s ikd-ring", (cx, cy), w / 2.0 - 1.0);
            canvas.circle("ikd-solid", (cx, cy), w / 2.0 - 5.5);
            return;
        }
        Shape::Note => {
            draw_note(canvas, r, &text.name);
            return;
        }
    }
    let mut html = br(&text.name);
    if !text.note.is_empty() {
        html.push_str(&format!("<small>{}</small>", br(&text.note)));
    }
    canvas.boxed(
        &format!("ikd-t{tone}"),
        &inner,
        &format!("<span>{html}</span>"),
    );
}

/// 角の折れた注記
pub(crate) fn draw_note(canvas: &mut Canvas, r: &Rect, lines: &[String]) {
    let (right, bottom, fold) = (r.x + r.w, r.y + r.h, 8.0);
    canvas.polygon(
        "ikd-s ikd-memo",
        &[
            (r.x, r.y),
            (right - fold, r.y),
            (right, r.y + fold),
            (right, bottom),
            (r.x, bottom),
        ],
    );
    canvas.polygon(
        "ikd-s ikd-memo",
        &[
            (right - fold, r.y),
            (right, r.y + fold),
            (right - fold, r.y + fold),
        ],
    );
    canvas.text("ikd-memo", r, lines);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines;

    fn flow(src: &str) -> Result<Flow, Vec<ParseError>> {
        parse(&lines(src), false)
    }

    fn state(src: &str) -> Result<Flow, Vec<ParseError>> {
        parse(&lines(src), true)
    }

    fn names(flow: &Flow) -> Vec<&str> {
        flow.nodes.iter().map(|n| n.name.as_str()).collect()
    }

    /// 線を「元 -> 先: ラベル」の文字にする
    fn links(flow: &Flow) -> Vec<String> {
        let name = |t: Target| match t {
            Target::Node(n) => flow.nodes[n].name.clone(),
            Target::Group(g) => format!("[{}]", flow.groups[g].title),
        };
        flow.edges
            .iter()
            .map(|e| format!("{}>{}:{}", name(e.from), name(e.to), e.label))
            .collect()
    }

    #[test]
    fn parses_chain_markers_notes_and_branches() {
        let f = flow(
            "Markdown | kb/ のページ -> 探す -> ?正しい？\n  はい: *展開 -> +HTML\n  いいえ：!止める\n",
        )
        .unwrap();
        assert_eq!(
            names(&f),
            ["Markdown", "探す", "正しい？", "展開", "HTML", "止める"]
        );
        assert_eq!(f.nodes[0].note, "kb/ のページ");
        assert_eq!(f.nodes[2].kind, NodeKind::Decision);
        assert_eq!(f.nodes[4].kind, NodeKind::Ok);
        assert_eq!(
            links(&f),
            [
                "Markdown>探す:",
                "探す>正しい？:",
                "正しい？>展開:はい",
                "展開>HTML:",
                "正しい？>止める:いいえ"
            ]
        );
    }

    #[test]
    fn deeper_branches_leave_from_the_line_above_them() {
        let f =
            flow("a -> ?q\n  はい: b -> ?r\n    はい: c\n    いいえ: d\n  いいえ: e\n").unwrap();
        assert_eq!(
            links(&f),
            [
                "a>q:",
                "q>b:はい",
                "b>r:",
                "r>c:はい",
                "r>d:いいえ",
                "q>e:いいえ"
            ]
        );
    }

    #[test]
    fn the_same_name_is_the_same_box_so_paths_join_and_loop() {
        let f = flow("a -> ?q\n  x: b -> d\n  y: c -> d\n  z: ^a\nd -> +e | 補足").unwrap();
        assert_eq!(names(&f), ["a", "q", "b", "d", "c", "e"]);
        assert_eq!(links(&f)[5..], ["q>a:z", "d>e:"]);
    }

    #[test]
    fn reads_line_kinds_and_labels_but_leaves_options_and_hyphens_in_names() {
        let f = flow("a -[はい]-> b --> c => d <-> e -- f .. g --x h\nsst deploy --stage x -> api-gw <-[双方]-> i =[太]=> j").unwrap();
        assert_eq!(
            links(&f),
            [
                "a>b:はい",
                "b>c:",
                "c>d:",
                "d>e:",
                "e>f:",
                "f>g:",
                "g>h:",
                "sst deploy --stage x>api-gw:",
                "api-gw>i:双方",
                "i>j:太"
            ]
        );
        let kinds: Vec<_> = f.edges.iter().map(|e| (e.stroke, e.start, e.end)).collect();
        assert_eq!(kinds[1], (Stroke::Dashed, Tip::None, Tip::Arrow));
        assert_eq!(kinds[2], (Stroke::Bold, Tip::None, Tip::Arrow));
        assert_eq!(kinds[3], (Stroke::Solid, Tip::Arrow, Tip::Arrow));
        assert_eq!(kinds[4], (Stroke::Solid, Tip::None, Tip::None));
        assert_eq!(kinds[6], (Stroke::Solid, Tip::None, Tip::Cross));
        assert_eq!(kinds[8].1, Tip::Arrow);
    }

    #[test]
    fn reads_shapes_and_keeps_braces_in_paths() {
        let f = flow("DB {db} -> PUT /v1/habits/{id} -> f(id, { a })").unwrap();
        assert_eq!(f.nodes[0].shape, Shape::Database);
        assert_eq!(names(&f), ["DB", "PUT /v1/habits/{id}", "f(id, { a })"]);
        let errors = flow("DB {dbb} -> x").unwrap_err();
        assert!(errors[0].message.contains("{dbb}"), "{errors:?}");
    }

    #[test]
    fn groups_nest_and_lines_can_point_at_them() {
        let f =
            flow("dir: down\n利用者 -> [社内]\n[社内]\n  api -> db\n  [奥]\n    db\n奥 -> 外\n")
                .unwrap();
        assert_eq!(f.dir, Some(Dir::Down));
        assert_eq!(f.groups[1].parent, Some(0));
        // 内側の枠に入る。枠の名前は枠を指す
        assert_eq!(names(&f), ["利用者", "api", "db", "外"]);
        assert_eq!(f.nodes[2].group, Some(1));
        assert_eq!(links(&f), ["利用者>[社内]:", "api>db:", "[奥]>外:"]);
    }

    #[test]
    fn rejects_broken_lines_with_their_numbers() {
        let at =
            |src: &str| -> Vec<usize> { flow(src).unwrap_err().iter().map(|e| e.line).collect() };
        assert_eq!(at("  a -> b"), [1]);
        assert_eq!(at("a -> -> b\nc -> d\ne ->"), [1, 3]);
        assert_eq!(at("a -> ?q\n  x: ^b\n  y: ^a -> c\n  z: ^^a\n"), [2, 3, 4]);
        assert_eq!(at("a -> [無い枠]"), [1]);
        assert_eq!(at("a\n[空]\nb"), [2]);
        assert_eq!(at("a | x -> b\nb -> a | y"), [2]);
        assert_eq!(at("a -[x b"), [1]);
        assert_eq!(at("a\nnote b: x"), [2]);
        assert_eq!(at("dir: ななめ\na"), [1]);
        assert!(!at("[g]\n  a\ng -> a").is_empty());
    }

    #[test]
    fn states_have_points_labels_nesting_and_parallel_regions() {
        let s = state(
            "[*] -> 下書き\n下書き -> 申請中: 申請する [全項目: 入力済み]\n申請中: 承認を待つ\n申請中 -> [*]\n[処理]\n  [*] -> 検証\n  ---\n  [*] -> 計測\nnote 下書き: 期限なし\n",
        )
        .unwrap();
        assert_eq!(links(&s)[1], "下書き>申請中:申請する [全項目: 入力済み]");
        assert_eq!(s.nodes[2].note, "承認を待つ");
        let shapes: Vec<_> = s.nodes.iter().map(|n| n.shape).collect();
        assert_eq!(shapes.iter().filter(|s| **s == Shape::Start).count(), 3);
        assert_eq!(shapes.iter().filter(|s| **s == Shape::End).count(), 1);
        assert_eq!(shapes.last(), Some(&Shape::Note));
        assert!(s.groups[1].region && s.groups[2].region);
        assert_eq!(s.groups[2].parent, Some(0));
        let measure = s.nodes.iter().find(|n| n.name == "計測").unwrap();
        assert_eq!(measure.group, Some(2));
    }

    #[test]
    fn renders_every_shape_and_escapes_text() {
        let src: String = SHAPES
            .iter()
            .enumerate()
            .map(|(i, (name, _))| format!("n{i} | <i> {{x}} -> m{i} {{{name}}}\n"))
            .collect();
        for dir in ["down", "up", "left", "right"] {
            let html = render(&flow(&format!("dir: {dir}\n{src}")).unwrap());
            assert!(
                html.contains("&lt;i&gt;") && !html.contains("<i>"),
                "{html}"
            );
            assert!(!html.contains("NaN") && !html.contains("inf"), "{html}");
        }
    }

    #[test]
    fn long_chains_turn_downwards_to_fit_the_page() {
        let chain = (0..12)
            .map(|i| format!("とても長い名前の手順その{i}"))
            .collect::<Vec<_>>();
        let f = flow(&chain.join(" -> ")).unwrap();
        let html = render(&f);
        let width: f64 = html
            .split("width:")
            .nth(1)
            .and_then(|s| s.split("px").next())
            .and_then(|s| s.parse().ok())
            .unwrap();
        assert!(width < AUTO_WIDTH, "{width}");
    }
}
