//! `er` と `class` で共通の、見出しと行のある箱

use crate::canvas::{Canvas, SMALL, br};
use crate::esc;
use crate::layout::Rect;
use crate::text::{block_width, mono_width, width, wrap};

/// 見出しの高さ・行の高さ・区画の上下の余白（px。`style.css` の `.ikd-ent` とそろえる）
const HEAD: f64 = 34.0;
const ROW: f64 = 19.0;
const PAD: f64 = 6.0;
const SIDE: f64 = 13.0;

const NAME: f64 = 12.5;
const TYPE_WIDTH: f64 = 230.0;
const COMMENT_WIDTH: f64 = 280.0;

pub(crate) struct Entity<'a> {
    pub title: &'a str,
    /// 見出しに添える小さい文字（英名・ステレオタイプ）
    pub sub: String,
    pub italic: bool,
    pub parts: Vec<Vec<Row<'a>>>,
}

pub(crate) struct Row<'a> {
    /// `PK` などの札
    pub keys: &'a [String],
    pub name: &'a str,
    pub ty: &'a str,
    pub comment: &'a str,
    /// 名前に付ける class（抽象・静的）
    pub class: &'static str,
}

fn type_lines(ty: &str) -> Vec<String> {
    if ty.is_empty() {
        Vec::new()
    } else {
        wrap(ty, SMALL * 1.12, TYPE_WIDTH)
    }
}

fn comment_lines(comment: &str) -> Vec<String> {
    if comment.is_empty() {
        Vec::new()
    } else {
        wrap(comment, SMALL, COMMENT_WIDTH)
    }
}

impl Entity<'_> {
    pub fn size(&self) -> (f64, f64) {
        let mut w = width(self.title, 14.2) + SIDE * 2.0;
        if !self.sub.is_empty() {
            w += mono_width(&self.sub, SMALL) + 10.0;
        }
        let mut h = HEAD;
        for part in self.parts.iter().filter(|p| !p.is_empty()) {
            h += PAD * 2.0 + 1.0;
            for row in part {
                let ty = type_lines(row.ty);
                let comment = comment_lines(row.comment);
                let keys: f64 = row.keys.iter().map(|k| mono_width(k, 9.0) + 14.0).sum();
                let ty_width = ty.iter().map(|l| mono_width(l, SMALL)).fold(0.0, f64::max);
                let name = width(row.name, NAME);
                w = w
                    .max(SIDE * 2.0 + keys + name + 16.0 + ty_width)
                    .max(SIDE * 2.0 + block_width(&comment, SMALL));
                h += ty.len().max(1) as f64 * ROW + comment.len() as f64 * 15.0;
            }
        }
        (w.max(110.0).ceil(), h.ceil())
    }

    pub fn draw(&self, canvas: &mut Canvas, r: &Rect) {
        let sub = if self.sub.is_empty() {
            String::new()
        } else {
            format!("<em>{}</em>", esc(&self.sub))
        };
        let mut html = format!(
            "<h4{}>{}{sub}</h4>",
            if self.italic {
                " class=\"ikd-abs\""
            } else {
                ""
            },
            esc(self.title)
        );
        for part in self.parts.iter().filter(|p| !p.is_empty()) {
            html.push_str("<ul>");
            for row in part {
                let keys: String = row
                    .keys
                    .iter()
                    .map(|k| format!("<u>{}</u>", esc(k)))
                    .collect();
                let class = if row.class.is_empty() {
                    String::new()
                } else {
                    format!(" class=\"{}\"", row.class)
                };
                html.push_str(&format!(
                    "<li><span{class}>{keys}{}</span><i>{}</i>",
                    esc(row.name),
                    br(&type_lines(row.ty))
                ));
                if !row.comment.is_empty() {
                    html.push_str(&format!(
                        "<small>{}</small>",
                        br(&comment_lines(row.comment))
                    ));
                }
                html.push_str("</li>");
            }
            html.push_str("</ul>");
        }
        canvas.boxed("ikd-ent", r, &html);
    }
}
