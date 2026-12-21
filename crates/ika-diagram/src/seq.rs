//! `seq`: シーケンス図。参加者は登場した順に左から並べ、1行が1メッセージ（または注記）の行になる。
//! 条件・繰り返しなどのまとまりは、見出しの行の下に字下げして書く。
//!
//! ```text
//! actor 利用者
//! 利用者 -> +API: 申請する
//! loop 3 回まで
//!   API ->> キュー: 積む
//! alt 残高あり
//!   API --> 利用者: 受け付けた
//! else 残高なし
//!   API --x 利用者: 断る
//! API -> API: 記録する
//! deactivate API
//! note 利用者, API: ここまで 1 秒
//! ```

use crate::canvas::{Canvas, LINE, SMALL, SMALL_LINE, Stroke, TEXT, Tip};
use crate::flow::draw_note;
use crate::layout::Rect;
use crate::text::{block_width, width, wrap};
use crate::{Line, ParseError, empty, split_label};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seq {
    pub participants: Vec<Participant>,
    pub boxes: Vec<String>,
    /// メッセージに番号を振る
    pub numbered: bool,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// 記法の中で使う名前
    pub name: String,
    /// 図に出す名前
    pub label: String,
    /// 人型で描く
    pub actor: bool,
    /// 囲み（`box`）の番号
    pub boxed: Option<usize>,
}

/// 参加者は番号で持つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Message(Message),
    Note {
        from: usize,
        to: usize,
        side: Side,
        text: String,
    },
    /// まとまりの始まり（`alt`・`loop` など）
    Open {
        kind: String,
        text: String,
    },
    /// まとまりの中の区切り（`else`・`and`・`option`）
    Else {
        text: String,
    },
    Close,
    Activate(usize),
    Deactivate(usize),
    /// 次のメッセージで現れる
    Create(usize),
    /// ここで消える
    Destroy(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub from: usize,
    pub to: usize,
    pub stroke: Stroke,
    pub start: Tip,
    pub end: Tip,
    pub text: String,
    /// 受け手の処理が始まる（`-> +B`）
    pub activate: bool,
    /// 送り手の処理が終わる（`--> -B`）
    pub deactivate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Over,
    Left,
    Right,
}

const ARROWS: [(&str, Stroke, Tip, Tip); 11] = [
    ("<-->", Stroke::Dashed, Tip::Arrow, Tip::Arrow),
    ("<->", Stroke::Solid, Tip::Arrow, Tip::Arrow),
    ("-->>", Stroke::Dashed, Tip::None, Tip::Open),
    ("->>", Stroke::Solid, Tip::None, Tip::Open),
    ("-->", Stroke::Dashed, Tip::None, Tip::Arrow),
    ("->", Stroke::Solid, Tip::None, Tip::Arrow),
    ("=>", Stroke::Bold, Tip::None, Tip::Arrow),
    ("--x", Stroke::Dashed, Tip::None, Tip::Cross),
    ("-x", Stroke::Solid, Tip::None, Tip::Cross),
    ("--", Stroke::Dashed, Tip::None, Tip::None),
    ("-", Stroke::Solid, Tip::None, Tip::None),
];

/// 名前の中にも出てくるので、前後に空白があるときだけ矢印とみなす記号
const SPACED: [&str; 4] = ["--x", "-x", "--", "-"];

const SHAPE: &str =
    "「A -> B: 文」の形で書きます（矢印は ->・-->・=>・->>・-->>・<->・-x・--x・-・-- のどれか）";

/// まとまりの種類と、その中の区切りの語
const BLOCKS: [(&str, &str); 7] = [
    ("alt", "else"),
    ("opt", ""),
    ("loop", ""),
    ("par", "and"),
    ("critical", "option"),
    ("break", ""),
    ("group", ""),
];

pub(crate) fn parse(lines: &[Line]) -> Result<Seq, Vec<ParseError>> {
    let mut seq = Seq::default();
    let mut errors = Vec::new();
    // 開いているまとまり: 字下げ・種類
    let mut open: Vec<(usize, &str)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let (word, rest) = line
            .text
            .split_once(char::is_whitespace)
            .unwrap_or((line.text, ""));
        let mut separator = false;
        while let Some(&(indent, kind)) = open.last() {
            if line.indent > indent {
                break;
            }
            let own = BLOCKS.iter().find(|(k, _)| *k == kind).map(|(_, s)| *s);
            if line.indent == indent && own == Some(word) {
                separator = true;
                break;
            }
            seq.steps.push(Step::Close);
            open.pop();
        }
        let deeper = lines.get(i + 1).is_some_and(|l| l.indent > line.indent);
        let block = BLOCKS.iter().find(|(kind, _)| *kind == word);
        let result = if separator {
            seq.steps.push(Step::Else {
                text: rest.trim().to_string(),
            });
            Ok(())
        } else if let (Some((kind, _)), true) = (block, deeper) {
            open.push((line.indent, kind));
            seq.steps.push(Step::Open {
                kind: kind.to_string(),
                text: rest.trim().to_string(),
            });
            Ok(())
        } else {
            step(line.text, word, rest.trim(), &mut seq)
        };
        if let Err(message) = result {
            let message = if block.is_some() {
                format!("「{word}」の中身を、次の行から字下げして書きます")
            } else if matches!(word, "else" | "and" | "option") {
                format!(
                    "「{word}」は、{} と同じ字下げで書きます",
                    match word {
                        "else" => "alt",
                        "and" => "par",
                        _ => "critical",
                    }
                )
            } else {
                message
            };
            errors.push(ParseError::new(line.no, message));
        }
    }
    seq.steps.extend(open.iter().map(|_| Step::Close));
    if !errors.is_empty() {
        return Err(errors);
    }
    if !seq.steps.iter().any(|s| matches!(s, Step::Message(_))) {
        return Err(empty("メッセージ"));
    }
    Ok(seq)
}

fn step(text: &str, word: &str, rest: &str, seq: &mut Seq) -> Result<(), String> {
    // 矢印のある行は、参加者の名前が下の語と同じでもメッセージとして読む
    let (head, body) = split_label(text).unwrap_or((text, ""));
    let arrow = find_arrow(head);
    if arrow.is_none() {
        let known = |seq: &Seq, name: &str, what: &str| {
            seq.participants
                .iter()
                .position(|p| p.name == name)
                .ok_or_else(|| {
                    format!("{what} の参加者「{name}」は、まだメッセージに出てきていません")
                })
        };
        match word {
            "autonumber" if rest.is_empty() => {
                seq.numbered = true;
                return Ok(());
            }
            "actor" | "participant" | "create" if !rest.is_empty() => {
                let (name, label) = rest.split_once(" as ").unwrap_or((rest, rest));
                let at = seq.participant(name.trim());
                seq.participants[at].label = label.trim().to_string();
                seq.participants[at].actor |= word == "actor";
                if word == "create" {
                    seq.steps.push(Step::Create(at));
                }
                return Ok(());
            }
            "box" if !rest.is_empty() => {
                let (title, names) =
                    split_label(rest).ok_or("「box 題: 参加者, 参加者」の形で書きます")?;
                let at = seq.boxes.len();
                seq.boxes.push(title.to_string());
                for name in names.split([',', '、']).map(str::trim) {
                    if name.is_empty() {
                        return Err("「box 題: 参加者, 参加者」の形で書きます".into());
                    }
                    let p = seq.participant(name);
                    seq.participants[p].boxed = Some(at);
                }
                return Ok(());
            }
            "activate" | "deactivate" | "destroy" if !rest.is_empty() => {
                let at = known(seq, rest, word)?;
                seq.steps.push(match word {
                    "activate" => Step::Activate(at),
                    "deactivate" => Step::Deactivate(at),
                    _ => Step::Destroy(at),
                });
                return Ok(());
            }
            _ => {}
        }
    }
    if word == "note" {
        let (who, body) = split_label(rest).ok_or("「note 参加者: 文」の形で書きます")?;
        let (side, who) = match who.split_once(char::is_whitespace) {
            Some(("left", who)) => (Side::Left, who.trim()),
            Some(("right", who)) => (Side::Right, who.trim()),
            _ => (Side::Over, who),
        };
        let mut ends = Vec::new();
        for name in who.split([',', '、']).map(str::trim) {
            ends.push(
                seq.participants
                    .iter()
                    .position(|p| p.name == name)
                    .ok_or_else(|| {
                        format!("note の参加者「{name}」は、まだメッセージに出てきていません")
                    })?,
            );
        }
        seq.steps.push(Step::Note {
            from: *ends.iter().min().expect("split は1つ以上"),
            to: *ends.iter().max().expect("split は1つ以上"),
            side,
            text: body.to_string(),
        });
        return Ok(());
    }
    let (at, len, (stroke, start, end)) = arrow.ok_or(SHAPE)?;
    let from = head[..at].trim();
    let to = head[at + len..].trim();
    if from.is_empty() || to.is_empty() {
        return Err("矢印の両側に参加者を書きます".into());
    }
    // `--->`・`<-` などの書き間違い
    if from.ends_with(['-', '=', '<'])
        || to.starts_with(['>', '=', '<'])
        || to.starts_with("--")
        || find_arrow(to).is_some()
    {
        return Err(SHAPE.into());
    }
    let (activate, to) = match to.strip_prefix('+') {
        Some(name) => (true, name.trim()),
        None => (false, to),
    };
    let (deactivate, to) = match to.strip_prefix('-') {
        Some(name) => (true, name.trim()),
        None => (false, to),
    };
    if to.is_empty() {
        return Err("矢印の両側に参加者を書きます".into());
    }
    let from = seq.participant(from);
    let to = seq.participant(to);
    seq.steps.push(Step::Message(Message {
        from,
        to,
        stroke,
        start,
        end,
        text: body.to_string(),
        activate,
        deactivate,
    }));
    Ok(())
}

impl Seq {
    /// 名前の参加者。無ければ右端に足す
    fn participant(&mut self, name: &str) -> usize {
        if let Some(at) = self.participants.iter().position(|p| p.name == name) {
            return at;
        }
        self.participants.push(Participant {
            name: name.to_string(),
            label: name.to_string(),
            actor: false,
            boxed: None,
        });
        self.participants.len() - 1
    }
}

type Arrow = (Stroke, Tip, Tip);

/// いちばん左の矢印の位置・長さ・種類
fn find_arrow(text: &str) -> Option<(usize, usize, Arrow)> {
    text.char_indices().find_map(|(i, _)| {
        ARROWS.iter().find_map(|(token, stroke, start, end)| {
            let rest = text[i..].strip_prefix(token)?;
            let spaced =
                text[..i].ends_with(char::is_whitespace) && rest.starts_with(char::is_whitespace);
            (!SPACED.contains(token) || spaced).then_some((i, token.len(), (*stroke, *start, *end)))
        })
    })
}

// ---- 描画 ----

const MESSAGE_WIDTH: f64 = 230.0;
const NOTE_WIDTH: f64 = 180.0;
/// 参加者の箱の、文字の左右の余白（合計）
const HEAD_PAD: f64 = 28.0;
/// 処理中の帯の半分の幅
const BAR: f64 = 5.0;
/// 自分宛ての線の張り出し
const LOOP: f64 = 30.0;
const ACTOR: f64 = 34.0;
/// これより長い図は、参加者を下にも出す
const REPEAT_HEADS: f64 = 620.0;

struct Column {
    x: f64,
    w: f64,
    h: f64,
    label: Vec<String>,
}

/// 開いているまとまり
struct Frame {
    kind: String,
    text: String,
    top: f64,
    /// 中で使った横の範囲
    low: f64,
    high: f64,
    /// 区切りの高さと文
    cuts: Vec<(f64, String)>,
}

fn message_lines(message: &Message, number: Option<usize>, reach: f64) -> Vec<String> {
    let text = match number {
        Some(n) if message.text.is_empty() => format!("{n}."),
        Some(n) => format!("{n}. {}", message.text),
        None => message.text.clone(),
    };
    if text.is_empty() {
        Vec::new()
    } else {
        wrap(&text, TEXT, MESSAGE_WIDTH.max(reach - 24.0))
    }
}

/// 参加者の横の位置。となりとの間隔は、あいだに置く文が収まるように取る
fn columns(seq: &Seq) -> Vec<Column> {
    let mut columns: Vec<Column> = seq
        .participants
        .iter()
        .map(|p| {
            let label = wrap(&p.label, TEXT * 1.05, 150.0);
            let h = label.len() as f64 * LINE + if p.actor { ACTOR + 4.0 } else { 14.0 };
            Column {
                x: 0.0,
                w: (block_width(&label, TEXT * 1.05) + HEAD_PAD).max(64.0),
                h,
                label,
            }
        })
        .collect();
    let last = columns.len();
    // (左, 右, 最低の間隔)
    let mut needs: Vec<(usize, usize, f64)> = (1..last)
        .map(|i| {
            let apart = if seq.participants[i - 1].boxed == seq.participants[i].boxed {
                22.0
            } else {
                44.0
            };
            (i - 1, i, (columns[i - 1].w + columns[i].w) / 2.0 + apart)
        })
        .collect();
    let mut number = 0;
    for step in &seq.steps {
        match step {
            Step::Message(m) => {
                number += 1;
                let lines = message_lines(m, seq.numbered.then_some(number), 0.0);
                let w = block_width(&lines, TEXT);
                if m.from == m.to {
                    if m.from + 1 < last {
                        needs.push((m.from, m.from + 1, LOOP + w + 24.0));
                    }
                } else {
                    needs.push((m.from.min(m.to), m.from.max(m.to), w + 32.0));
                }
            }
            Step::Note {
                from,
                to,
                side,
                text,
            } => {
                let w = block_width(&wrap(text, SMALL, NOTE_WIDTH), SMALL) + 24.0;
                match side {
                    Side::Over if from == to => {
                        if *from > 0 {
                            needs.push((from - 1, *from, w / 2.0 + 14.0));
                        }
                        if from + 1 < last {
                            needs.push((*from, from + 1, w / 2.0 + 14.0));
                        }
                    }
                    Side::Over => {}
                    Side::Left if *from > 0 => needs.push((from - 1, *from, w + 26.0)),
                    Side::Right if to + 1 < last => needs.push((*to, to + 1, w + 26.0)),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    for i in 1..last {
        columns[i].x = needs
            .iter()
            .filter(|(_, right, _)| *right == i)
            .map(|(left, _, apart)| columns[*left].x + apart)
            .fold(0.0, f64::max)
            .ceil();
    }
    columns
}

/// 描いた範囲を覚えながら、上から順に描く
struct Painter<'a> {
    seq: &'a Seq,
    columns: Vec<Column>,
    /// 線・文字（手前）
    front: Canvas,
    y: f64,
    low: f64,
    high: f64,
    frames: Vec<Frame>,
    done: Vec<(Frame, f64, usize)>,
    /// 処理中の帯の始まり（重なりは積む）
    active: Vec<Vec<f64>>,
    bars: Vec<(usize, usize, f64, f64)>,
    /// 参加者の線の始まりと終わり
    born: Vec<Option<f64>>,
    died: Vec<Option<f64>>,
    created: Vec<bool>,
}

pub(crate) fn render(seq: &Seq) -> String {
    let columns = columns(seq);
    let count = columns.len();
    let mut created = vec![false; count];
    for step in &seq.steps {
        if let Step::Create(p) = step {
            created[*p] = true;
        }
    }
    let title = if seq.boxes.is_empty() { 0.0 } else { 26.0 };
    let head = columns.iter().map(|c| c.h).fold(0.0, f64::max);
    let low = columns.iter().map(|c| c.x - c.w / 2.0).fold(0.0, f64::min);
    let high = columns.iter().map(|c| c.x + c.w / 2.0).fold(0.0, f64::max);
    let mut p = Painter {
        seq,
        columns,
        front: Canvas::default(),
        y: title + head + 12.0,
        low,
        high,
        frames: Vec::new(),
        done: Vec::new(),
        active: vec![Vec::new(); count],
        bars: Vec::new(),
        born: vec![None; count],
        died: vec![None; count],
        created,
    };
    for (i, created) in p.created.clone().into_iter().enumerate() {
        if !created {
            p.born[i] = Some(title + head);
        }
    }
    p.steps();
    p.finish(title, head)
}

impl Painter<'_> {
    fn steps(&mut self) {
        let mut number = 0;
        // `create` のあと、最初に届くメッセージで箱を描く
        let mut coming = Vec::new();
        for step in &self.seq.steps {
            match step {
                Step::Message(m) => {
                    number += 1;
                    let created = coming
                        .iter()
                        .position(|c| *c == m.to)
                        .map(|i| coming.remove(i));
                    self.message(m, self.seq.numbered.then_some(number), created.is_some());
                }
                Step::Note {
                    from,
                    to,
                    side,
                    text,
                } => self.note(*from, *to, *side, text),
                Step::Open { kind, text } => {
                    self.y += 8.0;
                    self.frames.push(Frame {
                        kind: kind.clone(),
                        text: text.clone(),
                        top: self.y,
                        low: f64::MAX,
                        high: f64::MIN,
                        cuts: Vec::new(),
                    });
                    self.y += 28.0;
                }
                Step::Else { text } => {
                    self.y += 8.0;
                    let y = self.y;
                    if let Some(frame) = self.frames.last_mut() {
                        frame.cuts.push((y, text.clone()));
                    }
                    self.y += if text.is_empty() { 8.0 } else { 24.0 };
                }
                Step::Close => self.close(),
                Step::Activate(p) => {
                    let y = self.y;
                    self.active[*p].push(y);
                }
                Step::Deactivate(p) => self.deactivate(*p),
                Step::Create(p) => coming.push(*p),
                Step::Destroy(p) => {
                    while !self.active[*p].is_empty() {
                        self.deactivate(*p);
                    }
                    self.y += 10.0;
                    self.died[*p] = Some(self.y);
                    let (x, y) = (self.columns[*p].x, self.y);
                    self.front.shape(
                        "ikd-hl ikd-end-x",
                        &format!(
                            "M{} {}L{} {}M{} {}L{} {}",
                            x - 7.0,
                            y - 7.0,
                            x + 7.0,
                            y + 7.0,
                            x + 7.0,
                            y - 7.0,
                            x - 7.0,
                            y + 7.0
                        ),
                    );
                    self.y += 10.0;
                }
            }
        }
        // 届かないまま終わった参加者も、線だけは出す
        for p in coming {
            self.born[p] = Some(self.y);
        }
        for p in 0..self.columns.len() {
            while !self.active[p].is_empty() {
                self.deactivate(p);
            }
        }
    }

    fn deactivate(&mut self, p: usize) {
        if let Some(from) = self.active[p].pop() {
            let to = self.y.max(from + 12.0);
            self.bars.push((p, self.active[p].len(), from, to));
        }
    }

    /// 使った横の範囲を、開いているまとまりと図全体に伝える
    fn cover(&mut self, low: f64, high: f64) {
        self.low = self.low.min(low);
        self.high = self.high.max(high);
        for frame in &mut self.frames {
            frame.low = frame.low.min(low);
            frame.high = frame.high.max(high);
        }
    }

    /// 参加者の線（処理中なら帯の縁）の位置
    fn side(&self, p: usize, right: bool) -> f64 {
        let depth = self.active[p].len();
        let x = self.columns[p].x;
        if depth == 0 {
            return x;
        }
        let shift = (depth - 1) as f64 * 4.0;
        if right {
            x + BAR + shift
        } else {
            x - BAR + shift
        }
    }

    fn message(&mut self, m: &Message, number: Option<usize>, creates: bool) {
        let own = m.from == m.to;
        let reach = (self.columns[m.from].x - self.columns[m.to].x).abs();
        let lines = message_lines(m, number, if own { 0.0 } else { reach });
        let w = block_width(&lines, TEXT);
        let h = lines.len() as f64 * LINE;
        if own {
            self.y += 8.0;
            let from = self.side(m.from, true);
            let top = self.y + 6.0;
            let bottom = top + h.max(20.0);
            if m.activate {
                self.active[m.from].push(bottom);
            }
            let to = self.side(m.from, true);
            let out = from.max(to) + LOOP;
            self.front.line(
                &[(from, top), (out, top), (out, bottom), (to, bottom)],
                m.stroke,
                m.start,
                m.end,
            );
            let r = Rect {
                x: out + 6.0,
                y: top + (bottom - top - h) / 2.0,
                w,
                h,
            };
            self.front.text("ikd-ms", &r, &lines);
            self.cover(self.columns[m.from].x - 14.0, out + w + 10.0);
            self.y = bottom + 8.0;
        } else {
            let rightward = self.columns[m.from].x < self.columns[m.to].x;
            // 現れる参加者の箱は、線の高さを中心に置く
            let half = if creates {
                self.columns[m.to].h / 2.0
            } else {
                0.0
            };
            self.y += (h + 9.0).max(half + 6.0);
            let y = self.y;
            let from = self.side(m.from, rightward);
            if m.activate && !creates {
                self.active[m.to].push(y);
            }
            let to = if creates {
                let c = &self.columns[m.to];
                let edge = c.w / 2.0;
                self.born[m.to] = Some(y + half);
                let r = Rect {
                    x: c.x - edge,
                    y: y - half,
                    w: c.w,
                    h: c.h,
                };
                let (label, actor) = (c.label.clone(), self.seq.participants[m.to].actor);
                draw_head(&mut self.front, &r, &label, actor);
                if rightward { r.x } else { r.x + r.w }
            } else {
                self.side(m.to, !rightward)
            };
            self.front
                .line(&[(from, y), (to, y)], m.stroke, m.start, m.end);
            if !lines.is_empty() {
                let r = Rect {
                    x: (from + to - w) / 2.0,
                    y: y - h - 5.0,
                    w,
                    h,
                };
                self.front.text("ikd-ms", &r, &lines);
            }
            let (a, b) = (self.columns[m.from].x, self.columns[m.to].x);
            self.cover(a.min(b) - 14.0, a.max(b) + 14.0);
            if creates {
                let half = self.columns[m.to].w / 2.0 + 8.0;
                self.cover(b - half, b + half);
            }
            self.y += 8.0 + half;
            if m.activate && creates {
                let y = self.y;
                self.active[m.to].push(y);
            }
        }
        if m.deactivate {
            // 帯は、返す線のところで終える
            let y = self.y;
            self.y -= 8.0;
            self.deactivate(m.from);
            self.y = y;
        }
    }

    fn note(&mut self, from: usize, to: usize, side: Side, text: &str) {
        let (left, right) = (self.columns[from].x, self.columns[to].x);
        let wide = if side == Side::Over && from != to {
            (right - left).max(NOTE_WIDTH)
        } else {
            NOTE_WIDTH
        };
        let lines = wrap(text, SMALL, wide);
        let mut w = block_width(&lines, SMALL) + 24.0;
        let h = lines.len() as f64 * SMALL_LINE + 12.0;
        let x = match side {
            Side::Over => {
                if from != to {
                    w = w.max(right - left + 40.0);
                }
                (left + right - w) / 2.0
            }
            Side::Left => left - 13.0 - w,
            Side::Right => right + 13.0,
        };
        self.y += 7.0;
        draw_note(&mut self.front, &Rect { x, y: self.y, w, h }, &lines);
        self.cover(x - 6.0, x + w + 6.0);
        self.y += h + 5.0;
    }

    fn close(&mut self) {
        let Some(mut frame) = self.frames.pop() else {
            return;
        };
        self.y += 10.0;
        if frame.low > frame.high {
            // 中身が注記や線を持たないとき
            (frame.low, frame.high) = (self.low, self.high);
        }
        let label = width(&frame.kind, SMALL) + 26.0 + width(&frame.text, SMALL) + 20.0;
        let cuts = frame.cuts.iter().map(|(_, t)| width(t, SMALL) + 30.0);
        frame.high = frame.high.max(frame.low + cuts.fold(label, f64::max));
        // 外側の枠が一回り大きくなるように、余白ごと伝える
        self.cover(frame.low - 10.0, frame.high + 10.0);
        let y = self.y;
        self.done.push((frame, y, self.frames.len()));
        self.y += 8.0;
    }

    fn finish(mut self, title: f64, head: f64) -> String {
        let bottom = self.y + 10.0;
        let repeat = bottom > REPEAT_HEADS;
        let total = if repeat { bottom + head } else { bottom };
        let mut canvas = Canvas::default();
        // 参加者の囲みは、まとまりの枠より外側に描く
        let (mut low, mut high) = (self.low, self.high);
        let mut areas = Vec::new();
        for (i, name) in self.seq.boxes.iter().enumerate() {
            let inside = || {
                self.columns
                    .iter()
                    .zip(&self.seq.participants)
                    .filter(|(_, p)| p.boxed == Some(i))
                    .map(|(c, _)| c)
            };
            let left = inside().map(|c| c.x - c.w / 2.0).fold(f64::MAX, f64::min) - 10.0;
            let right = inside().map(|c| c.x + c.w / 2.0).fold(f64::MIN, f64::max) + 10.0;
            let right = right.max(left + width(name, SMALL) + 24.0);
            if left < right {
                low = low.min(left);
                high = high.max(right);
                areas.push((left, right, name));
            }
        }
        let dx = -low;
        for (left, right, name) in areas {
            let r = Rect {
                x: left,
                y: 0.0,
                w: right - left,
                h: total + 8.0,
            };
            canvas.rect("ikd-g ikd-box", &r, 8.0);
            let r = Rect {
                x: left,
                y: 4.0,
                w: right - left,
                h: SMALL_LINE,
            };
            canvas.text("ikd-gt ikd-box", &r, std::slice::from_ref(name));
        }
        // 外側のまとまりから描く
        self.done.sort_by_key(|(_, _, depth)| *depth);
        for (i, column) in self.columns.iter().enumerate() {
            let from = self.born[i].unwrap_or(title + head);
            let to = self.died[i].unwrap_or(bottom);
            canvas.shape(
                "ikd-life",
                &format!("M{:.1} {from:.1}L{:.1} {to:.1}", column.x, column.x),
            );
        }
        self.bars.sort_by_key(|(_, depth, ..)| *depth);
        for &(p, depth, from, to) in &self.bars {
            let r = Rect {
                x: self.columns[p].x - BAR + depth as f64 * 4.0,
                y: from,
                w: BAR * 2.0,
                h: to - from,
            };
            canvas.rect("ikd-s ikd-act", &r, 2.0);
        }
        for (frame, end, _) in &self.done {
            draw_frame(&mut canvas, frame, *end);
        }
        for (i, c) in self.columns.iter().enumerate() {
            let actor = self.seq.participants[i].actor;
            let at = |y: f64| Rect {
                x: c.x - c.w / 2.0,
                y,
                w: c.w,
                h: c.h,
            };
            if !self.created[i] {
                draw_head(&mut canvas, &at(title + head - c.h), &c.label, actor);
            }
            if repeat && self.died[i].is_none() {
                draw_head(&mut canvas, &at(bottom), &c.label, actor);
            }
        }
        canvas.append(self.front);
        let h = total + if self.seq.boxes.is_empty() { 0.0 } else { 8.0 };
        canvas.finish_shifted(high - low, h, dx)
    }
}

fn draw_head(canvas: &mut Canvas, r: &Rect, label: &[String], actor: bool) {
    if !actor {
        canvas.rect("ikd-s ikd-key", r, 6.0);
        canvas.text("ikd-key", r, label);
        return;
    }
    let (x, y) = (r.x + r.w / 2.0, r.y);
    canvas.circle("ikd-s ikd-key", (x, y + 7.0), 6.0);
    canvas.shape(
        "ikd-s ikd-nofill ikd-key",
        &format!(
            "M{x:.1} {:.1}L{x:.1} {:.1}M{:.1} {:.1}L{:.1} {:.1}M{:.1} {:.1}L{x:.1} {:.1}L{:.1} {:.1}",
            y + 13.0, y + 24.0,
            x - 10.0, y + 17.0, x + 10.0, y + 17.0,
            x - 8.0, y + 33.0, y + 24.0, x + 8.0, y + 33.0
        ),
    );
    let text = Rect {
        x: r.x,
        y: y + ACTOR,
        w: r.w,
        h: r.h - ACTOR,
    };
    canvas.text("ikd-key", &text, label);
}

fn draw_frame(canvas: &mut Canvas, frame: &Frame, bottom: f64) {
    let r = Rect {
        x: frame.low,
        y: frame.top,
        w: frame.high - frame.low,
        h: bottom - frame.top,
    };
    canvas.rect("ikd-frame", &r, 4.0);
    let kind = match frame.kind.as_str() {
        "alt" => "分岐",
        "opt" => "任意",
        "loop" => "繰り返し",
        "par" => "並行",
        "critical" => "排他",
        "break" => "中断",
        _ => "まとまり",
    };
    let w = width(kind, SMALL) + 16.0;
    let tab = Rect {
        x: r.x,
        y: r.y,
        w,
        h: 20.0,
    };
    canvas.polygon(
        "ikd-tab",
        &[
            (tab.x, tab.y),
            (tab.x + w, tab.y),
            (tab.x + w, tab.y + 13.0),
            (tab.x + w - 7.0, tab.y + 20.0),
            (tab.x, tab.y + 20.0),
        ],
    );
    canvas.text("ikd-tabt", &tab, &[kind.to_string()]);
    let guard = |canvas: &mut Canvas, x: f64, y: f64, text: &str| {
        if !text.is_empty() {
            let r = Rect {
                x,
                y,
                w: width(text, SMALL) + 6.0,
                h: SMALL_LINE,
            };
            canvas.text("ikd-guard", &r, &[text.to_string()]);
        }
    };
    guard(canvas, r.x + w + 6.0, r.y + 2.0, &frame.text);
    for (y, text) in &frame.cuts {
        canvas.shape(
            "ikd-cut",
            &format!("M{:.1} {y:.1}L{:.1} {y:.1}", r.x, r.x + r.w),
        );
        guard(canvas, r.x + 8.0, y + 3.0, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines;

    fn parse_src(src: &str) -> Result<Seq, Vec<ParseError>> {
        parse(&lines(src))
    }

    fn names(seq: &Seq) -> Vec<&str> {
        seq.participants.iter().map(|p| p.name.as_str()).collect()
    }

    fn messages(seq: &Seq) -> Vec<&Message> {
        seq.steps
            .iter()
            .filter_map(|s| match s {
                Step::Message(m) => Some(m),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn parses_participants_in_order_and_arrows() {
        let seq = parse_src(
            "利用者 => ika: export html を打つ\nika -> KB: 読む\nKB --> ika：本文\nnote ika: JS なし\nika ->> KB: 非同期\nika -->> KB\nika -x KB\nika --x KB\nika <-> KB\nika - KB\nika -- KB\n",
        )
        .unwrap();
        assert_eq!(names(&seq), ["利用者", "ika", "KB"]);
        let got: Vec<_> = messages(&seq)
            .iter()
            .map(|m| (m.stroke, m.start, m.end))
            .collect();
        use {Stroke::*, Tip as T};
        assert_eq!(
            got,
            [
                (Bold, T::None, T::Arrow),
                (Solid, T::None, T::Arrow),
                (Dashed, T::None, T::Arrow),
                (Solid, T::None, T::Open),
                (Dashed, T::None, T::Open),
                (Solid, T::None, T::Cross),
                (Dashed, T::None, T::Cross),
                (Solid, T::Arrow, T::Arrow),
                (Solid, T::None, T::None),
                (Dashed, T::None, T::None),
            ]
        );
        assert_eq!(messages(&seq)[2].text, "本文");
    }

    #[test]
    fn names_may_contain_hyphens_and_text_may_be_empty() {
        let seq = parse_src("api-gw -> db-1\nmax-x --> api-gw").unwrap();
        assert_eq!(names(&seq), ["api-gw", "db-1", "max-x"]);
    }

    #[test]
    fn declares_participants_boxes_and_lifetimes() {
        let seq = parse_src(
            "autonumber\nactor 人\nparticipant A as 注文 API\nbox 社内: A, DB\n人 -> +A: x\ncreate 仕事\nA -> 仕事\ndestroy 仕事\nA --> -人: y\nA -> A: 自分\n",
        )
        .unwrap();
        assert!(seq.numbered && seq.participants[0].actor);
        assert_eq!(seq.participants[1].label, "注文 API");
        assert_eq!(names(&seq), ["人", "A", "DB", "仕事"]);
        assert_eq!(seq.participants[2].boxed, Some(0));
        let m = messages(&seq);
        assert!(m[0].activate && m[2].deactivate && m[3].from == m[3].to);
        assert!(seq.steps.contains(&Step::Create(3)) && seq.steps.contains(&Step::Destroy(3)));
    }

    #[test]
    fn indented_lines_form_blocks_that_close_on_dedent() {
        let seq = parse_src(
            "A -> B: 1\nalt 有\n  A -> B: 2\n  loop 3回\n    A -> B: 3\nelse 無\n  A -> B: 4\nA -> B: 5\n",
        )
        .unwrap();
        let shape: Vec<_> = seq
            .steps
            .iter()
            .map(|s| match s {
                Step::Message(m) => m.text.clone(),
                Step::Open { kind, text } => format!("{kind}({text}"),
                Step::Else { text } => format!("else {text}"),
                Step::Close => ")".into(),
                _ => "?".into(),
            })
            .collect();
        assert_eq!(
            shape,
            [
                "1",
                "alt(有",
                "2",
                "loop(3回",
                "3",
                ")",
                "else 無",
                "4",
                ")",
                "5"
            ]
        );
    }

    #[test]
    fn reports_every_bad_line_with_its_number() {
        let errors = parse_src(
            "A -> B: ok\n\nA <- B: x\nnote C: x\n -> B: x\nA ---> B\nloop x\nelse y\nactivate C\nA ->> B: ok\n",
        )
        .unwrap_err();
        let lines: Vec<_> = errors.iter().map(|e| e.line).collect();
        assert_eq!(lines, [3, 4, 5, 6, 7, 8, 9], "{errors:?}");
        assert!(
            errors[1]
                .message
                .contains("まだメッセージに出てきていません")
        );
        assert!(errors[4].message.contains("字下げ"));
    }

    #[test]
    fn renders_every_kind_of_step_and_escapes_text() {
        let html = render(
            &parse_src(
                "box 枠 <b>: a, b\n<i> -> +a: <script>\nalt x\n  a -> a: 自分\nelse y\n  note right a: 注\ncreate c\na -> c\ndestroy c\na --> -<i>\nnote a, b: 広い\npar p\n  a -> b\nand q\n  b -> a\n",
            )
            .unwrap(),
        );
        assert!(!html.contains("<script>") && !html.contains("<i>") && !html.contains("<b>"));
        assert!(!html.contains("NaN") && !html.contains("inf"), "{html}");
        for class in [
            "ikd-life",
            "ikd-act",
            "ikd-frame",
            "ikd-cut",
            "ikd-memo",
            "ikd-end-x",
        ] {
            assert!(html.contains(class), "{class}");
        }
        assert!(html.contains("<span>分岐</span>") && html.contains("<span>並行</span>"));
    }
}
