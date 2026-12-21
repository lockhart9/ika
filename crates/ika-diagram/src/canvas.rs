//! 位置の決まった図を HTML にする。線と図形は SVG、文字は HTML の箱で重ねる
//! （文字を選択・検索でき、フォントが違っても図形からはみ出しにくい）。

use crate::esc;
use crate::layout::Rect;

/// 箱の中の文字の大きさと行の高さ（px。`style.css` の `.ikd-cv` とそろえる）
pub(crate) const TEXT: f64 = 13.0;
pub(crate) const LINE: f64 = 19.0;
/// 補足・ラベルなど小さい文字
pub(crate) const SMALL: f64 = 11.0;
pub(crate) const SMALL_LINE: f64 = 16.0;

type Point = (f64, f64);

#[derive(Default)]
pub(crate) struct Canvas {
    svg: String,
    html: String,
}

/// 線の端の印
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tip {
    #[default]
    None,
    /// 塗った三角（呼び出し・遷移）
    Arrow,
    /// 開いた矢じり（非同期・関連の向き・依存）
    Open,
    /// 中空の三角（継承・実現）
    Triangle,
    /// 塗ったひし形（コンポジション）
    Diamond,
    /// 中空のひし形（集約）
    HollowDiamond,
    /// ×
    Cross,
    /// 中空の丸
    Circle,
    /// カラスの足（ER 図の多重度）
    One,
    ZeroOrOne,
    OneOrMore,
    ZeroOrMore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stroke {
    #[default]
    Solid,
    /// 破線
    Dashed,
    /// 強調（太い）
    Bold,
    /// 注記をつなぐ細い点線
    Faint,
}

impl Stroke {
    fn class(self) -> &'static str {
        match self {
            Stroke::Solid => "",
            Stroke::Dashed => " ikd-dash",
            Stroke::Bold => " ikd-hot",
            Stroke::Faint => " ikd-faint",
        }
    }
}

/// 小数は 0.1 px まで
fn n(v: f64) -> String {
    let rounded = (v * 10.0).round() / 10.0;
    if rounded == 0.0 {
        "0".into()
    } else {
        rounded.to_string()
    }
}

fn path(points: &[Point], close: bool) -> String {
    let mut d = String::new();
    for (i, p) in points.iter().enumerate() {
        d.push_str(&format!(
            "{}{} {}",
            if i == 0 { "M" } else { "L" },
            n(p.0),
            n(p.1)
        ));
    }
    if close {
        d.push('Z');
    }
    d
}

impl Canvas {
    /// 図形の輪郭（`d` は SVG のパス）
    pub fn shape(&mut self, class: &str, d: &str) {
        self.svg
            .push_str(&format!("<path class=\"{class}\" d=\"{d}\"/>"));
    }

    pub fn polygon(&mut self, class: &str, points: &[Point]) {
        self.shape(class, &path(points, true));
    }

    pub fn rect(&mut self, class: &str, r: &Rect, radius: f64) {
        self.svg.push_str(&format!(
            "<rect class=\"{class}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\"/>",
            n(r.x),
            n(r.y),
            n(r.w),
            n(r.h),
            n(radius)
        ));
    }

    pub fn circle(&mut self, class: &str, at: Point, radius: f64) {
        self.svg.push_str(&format!(
            "<circle class=\"{class}\" cx=\"{}\" cy=\"{}\" r=\"{}\"/>",
            n(at.0),
            n(at.1),
            n(radius)
        ));
    }

    /// 角を丸めた折れ線と、両端の印
    pub fn line(&mut self, points: &[Point], stroke: Stroke, start: Tip, end: Tip) {
        let [first, .., last] = points else { return };
        let mut d = format!("M{} {}", n(first.0), n(first.1));
        for w in points.windows(3) {
            let [a, b, c] = [w[0], w[1], w[2]];
            let radius = (distance(a, b) / 2.0).min(distance(b, c) / 2.0).min(7.0);
            let (p, q) = (towards(b, a, radius), towards(b, c, radius));
            d.push_str(&format!(
                "L{} {}Q{} {} {} {}",
                n(p.0),
                n(p.1),
                n(b.0),
                n(b.1),
                n(q.0),
                n(q.1)
            ));
        }
        d.push_str(&format!("L{} {}", n(last.0), n(last.1)));
        self.shape(&format!("ikd-e{}", stroke.class()), &d);
        self.tip(points[1], *first, start, stroke);
        self.tip(points[points.len() - 2], *last, end, stroke);
    }

    /// `from` の側から `at` に入る線の先に付ける印
    fn tip(&mut self, from: Point, at: Point, tip: Tip, stroke: Stroke) {
        let length = distance(from, at).max(0.01);
        let along = ((at.0 - from.0) / length, (at.1 - from.1) / length);
        // 先端から `back` 戻り、横に `side` ずれた点
        let p = |back: f64, side: f64| {
            (
                at.0 - along.0 * back - along.1 * side,
                at.1 - along.1 * back + along.0 * side,
            )
        };
        let hot = if stroke == Stroke::Bold {
            " ikd-hot"
        } else {
            ""
        };
        let filled = format!("ikd-h{hot}");
        let hollow = format!("ikd-hh{hot}");
        let mark = format!("ikd-hl{hot}");
        let bar = |back: f64| path(&[p(back, -5.5), p(back, 5.5)], false);
        let foot = [
            path(&[p(11.0, 0.0), p(0.0, -6.0)], false),
            path(&[p(11.0, 0.0), p(0.0, 6.0)], false),
        ]
        .concat();
        match tip {
            Tip::None => {}
            Tip::Arrow => self.polygon(&filled, &[at, p(9.0, -4.5), p(9.0, 4.5)]),
            Tip::Open => self.shape(&mark, &path(&[p(9.0, -5.0), at, p(9.0, 5.0)], false)),
            Tip::Triangle => self.polygon(&hollow, &[at, p(12.0, -7.0), p(12.0, 7.0)]),
            Tip::Diamond | Tip::HollowDiamond => self.polygon(
                if tip == Tip::Diamond {
                    &filled
                } else {
                    &hollow
                },
                &[at, p(8.0, -5.0), p(16.0, 0.0), p(8.0, 5.0)],
            ),
            Tip::Cross => self.shape(
                &mark,
                &[
                    path(&[p(10.0, -5.0), p(0.0, 5.0)], false),
                    path(&[p(10.0, 5.0), p(0.0, -5.0)], false),
                ]
                .concat(),
            ),
            Tip::Circle => self.circle(&hollow, p(4.5, 0.0), 4.5),
            Tip::One => self.shape(&mark, &[bar(6.0), bar(10.0)].concat()),
            Tip::ZeroOrOne => {
                self.shape(&mark, &bar(6.0));
                self.circle(&hollow, p(13.5, 0.0), 4.0);
            }
            Tip::OneOrMore => self.shape(&mark, &[foot, bar(14.0)].concat()),
            Tip::ZeroOrMore => {
                self.shape(&mark, &foot);
                self.circle(&hollow, p(15.0, 0.0), 4.0);
            }
        }
    }

    /// 位置の決まった HTML の箱。`inner` はエスケープ済み
    pub fn boxed(&mut self, class: &str, r: &Rect, inner: &str) {
        self.html.push_str(&format!(
            "<div class=\"{class}\" style=\"left:{}px;top:{}px;width:{}px;height:{}px\">{inner}</div>",
            n(r.x),
            n(r.y),
            n(r.w),
            n(r.h)
        ));
    }

    /// 縦横の中央にそろえた文字
    pub fn text(&mut self, class: &str, r: &Rect, lines: &[String]) {
        self.boxed(
            &format!("ikd-t {class}"),
            r,
            &format!("<span>{}</span>", br(lines)),
        );
    }

    /// 線の端に添える文字。線にかぶらないよう、線の脇に置く
    pub fn end_text(&mut self, points: &[Point], at_start: bool, text: &str) {
        if text.is_empty() || points.len() < 2 {
            return;
        }
        let (at, next) = if at_start {
            (points[0], points[1])
        } else {
            (points[points.len() - 1], points[points.len() - 2])
        };
        let w = crate::text::width(text, SMALL);
        let h = SMALL_LINE;
        let vertical = (at.0 - next.0).abs() < (at.1 - next.1).abs();
        let r = if vertical {
            let y = if next.1 > at.1 {
                at.1 + 3.0
            } else {
                at.1 - h - 3.0
            };
            Rect {
                x: at.0 + 8.0,
                y,
                w,
                h,
            }
        } else {
            let x = if next.0 > at.0 {
                at.0 + 5.0
            } else {
                at.0 - w - 5.0
            };
            Rect {
                x,
                y: at.1 - h - 5.0,
                w,
                h,
            }
        };
        self.text("ikd-end", &r, &[text.to_string()]);
    }

    /// 別に描いておいたものを手前に重ねる
    pub fn append(&mut self, front: Canvas) {
        self.svg.push_str(&front.svg);
        self.html.push_str(&front.html);
    }

    pub fn finish(self, w: f64, h: f64) -> String {
        self.finish_shifted(w, h, 0.0)
    }

    /// 全体を右に `dx` ずらして仕上げる
    pub fn finish_shifted(self, w: f64, h: f64, dx: f64) -> String {
        // 線の太さの半分が縁で欠けないように、外側に少し余白を取る
        let (w, h) = (w.ceil() + 4.0, h.ceil() + 4.0);
        let left = n(-2.0 - dx);
        let shift = n(dx + 2.0);
        format!(
            "<div class=\"ikd-cv\" style=\"width:{w}px;height:{h}px\">\
             <svg viewBox=\"{left} -2 {w} {h}\" width=\"{w}\" height=\"{h}\" aria-hidden=\"true\">{}</svg>\
             <div class=\"ikd-tx\" style=\"left:{shift}px;top:2px\">{}</div></div>",
            self.svg, self.html
        )
    }
}

/// 行をエスケープし、改行でつなぐ
pub(crate) fn br(lines: &[String]) -> String {
    lines
        .iter()
        .map(|l| esc(l))
        .collect::<Vec<_>>()
        .join("<br>")
}

fn distance(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// `a` から `b` の向きに `by` 進んだ点
fn towards(a: Point, b: Point, by: f64) -> Point {
    let length = distance(a, b).max(0.01);
    (
        a.0 + (b.0 - a.0) / length * by,
        a.1 + (b.1 - a.1) / length * by,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_a_rounded_line_with_tips() {
        let mut c = Canvas::default();
        c.line(
            &[(0.0, 0.0), (0.0, 20.0), (40.0, 20.0)],
            Stroke::Dashed,
            Tip::None,
            Tip::Arrow,
        );
        let html = c.finish(40.0, 20.0);
        assert!(
            html.contains("class=\"ikd-e ikd-dash\" d=\"M0 0L0 13Q0 20 7 20L40 20\""),
            "{html}"
        );
        assert!(
            html.contains("class=\"ikd-h\" d=\"M40 20L31 15.5L31 24.5Z\""),
            "{html}"
        );
    }

    #[test]
    fn text_is_escaped() {
        let mut c = Canvas::default();
        c.text("x", &Rect::default(), &["<b>".into(), "&".into()]);
        assert!(
            c.finish(1.0, 1.0)
                .contains("<span>&lt;b&gt;<br>&amp;</span>")
        );
    }
}
