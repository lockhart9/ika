//! `ika serve` のページ。ユーザー・KB 由来の文字列は必ず `esc` を通して埋め込む。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::highlight;
use super::http::{Request, percent_decode, percent_encode};
use crate::kb::{self, fts, search};
use crate::registry::{self, Project};
use crate::render::{
    self, Href, KINDS, RenderOptions, Rendered, is_web_url, kind_label, status_label,
};
use crate::{check, frontmatter};

pub use crate::render::esc;

/// 日本語の Web フォント（Google Fonts の CDN）。`display=swap` で、読み込めるまでは次のフォントで表示する
const FONT_CSS_URL: &str =
    "https://fonts.googleapis.com/css2?family=Noto+Sans+JP:wght@400;500;700&display=swap";

const CSS: &str = include_str!("style.css");

/// ルートからの相対パス（`kb/...`）のページの URL
fn kb_url(rel: &Path) -> String {
    let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
    format!("/{}", percent_encode(&parts.join("/")))
}

pub(super) fn search_url(key: &str, value: &str) -> String {
    format!("/search?{key}={}", percent_encode(value))
}

/// 1ページ分の材料。左のナビ・右の目次と組み合わせて [`layout`] が HTML にする
#[derive(Default)]
pub(super) struct Page<'a> {
    pub title: &'a str,
    /// ヘッダーの検索欄に入れておく語
    pub query: &'a str,
    /// [`nav`] の結果。空なら出さない
    pub nav: String,
    pub toc: Vec<Toc>,
    pub body: String,
}

/// 目次の1行
pub(super) struct Toc {
    pub id: String,
    pub text: String,
    /// 一段下げる
    pub sub: bool,
}

impl Toc {
    pub fn new(id: &str, text: &str) -> Self {
        Toc {
            id: id.to_string(),
            text: text.to_string(),
            sub: false,
        }
    }
}

/// 狭い画面での開閉は、JavaScript を使わずチェックボックスで行う。
/// Web フォントの `<link>` は本文のあとに置く。head に置くと、CDN に届かない（オフライン・遅い）ときに
/// 表示が止まるが、末尾なら本文は先にシステムフォントで描かれ、読み込めたときだけ差し替わる
pub(super) fn layout(page: &Page) -> String {
    let mut class = String::from("page");
    let mut menu = String::new();
    let mut nav = String::new();
    if !page.nav.is_empty() {
        class.push_str(" has-nav");
        menu = "<label class=\"menu\" for=\"nav-open\">メニュー</label>".into();
        nav = format!(
            "<input class=\"toggle\" type=\"checkbox\" id=\"nav-open\" aria-label=\"メニューを開く\">\
             <nav class=\"side\" aria-label=\"KB\">{}</nav>",
            page.nav
        );
    }
    let mut toc = String::new();
    // 1つしか無い目次は役に立たない
    if page.toc.len() > 1 {
        class.push_str(" has-toc");
        let items: String = page
            .toc
            .iter()
            .map(|t| {
                format!(
                    "<li{}><a href=\"#{}\">{}</a></li>",
                    if t.sub { " class=\"sub\"" } else { "" },
                    esc(&t.id),
                    esc(&t.text)
                )
            })
            .collect();
        toc = format!(
            "<div class=\"toc-box\"><input class=\"toggle\" type=\"checkbox\" id=\"toc-open\" aria-label=\"目次を開く\">\
             <label class=\"toc-label\" for=\"toc-open\">目次</label>\
             <nav class=\"toc\" aria-label=\"目次\"><ol>{items}</ol></nav></div>"
        );
    }
    format!(
        "<!doctype html><html lang=\"ja\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{}</title><style>{}{}{CSS}</style></head><body>\
         <header><div class=\"bar\">{menu}<a class=\"logo\" href=\"/\">ika</a><a href=\"/tags\">タグ</a>\
         <form action=\"/search\" method=\"get\"><input name=\"q\" value=\"{}\" placeholder=\"KB を検索\" size=\"22\">\
         <button>検索</button></form></div></header>\
         <div class=\"{class}\">{nav}{toc}<main>{}</main></div>\
         <link rel=\"stylesheet\" href=\"{FONT_CSS_URL}\"></body></html>",
        esc(page.title),
        ika_diagram::CSS,
        render::CALLOUT_CSS,
        esc(page.query),
        page.body
    )
}

pub fn error(status: u16, message: &str) -> String {
    layout(&Page {
        title: &status.to_string(),
        body: format!(
            "<h1>{status}</h1><p>{}</p><p><a href=\"/\">トップへ</a></p>",
            esc(message)
        ),
        ..Page::default()
    })
}

/// 種類と状態の札。採用済み・実装済みは当たり前の状態なので、一覧では出さない（`all` なら出す）
fn status_chip(kind: &str, status: &str, all: bool) -> String {
    let settled = matches!(status, "accepted" | "done");
    if status.is_empty() || !search::has_status(kind) || (settled && !all) {
        return String::new();
    }
    let (label, tone) = status_label(status);
    format!("<span class=\"st st-{tone}\">{}</span>", esc(label))
}

/// kb/ 配下の Markdown 1件分の見出し情報
pub(super) struct Doc {
    pub rel: PathBuf,
    pub title: String,
    pub kind: String,
    pub date: String,
    pub status: String,
    pub tags: Vec<String>,
    pub projects: Vec<String>,
}

pub(super) fn docs(root: &Path) -> Result<Vec<Doc>> {
    let mut files = Vec::new();
    check::collect_markdown(&root.join("kb"), &mut files)?;
    files.sort();
    let mut docs = Vec::new();
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let fields = frontmatter::parse(&text).ok().flatten().unwrap_or_default();
        let field = |key: &str| fields.get(key).cloned().unwrap_or_default();
        let list = |key: &str| {
            fields
                .get(key)
                .and_then(|v| frontmatter::list(v).ok())
                .unwrap_or_default()
        };
        let rel = file.strip_prefix(root).unwrap_or(&file).to_path_buf();
        let title = Some(field("title"))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| rel.file_name().unwrap_or_default().to_string_lossy().into());
        docs.push(Doc {
            title,
            kind: field("type"),
            date: field("date"),
            status: field("status"),
            tags: list("tags"),
            projects: list("projects"),
            rel,
        });
    }
    Ok(docs)
}

/// 新しい日付が先、同じ日付はパスの順
pub(super) fn newest_first(docs: &mut [&Doc]) {
    docs.sort_by(|a, b| {
        (std::cmp::Reverse(&a.date), &a.rel).cmp(&(std::cmp::Reverse(&b.date), &b.rel))
    });
}

/// 一覧の1行。日付・題・状態の列をそろえる。ファイルのパスは題に重ねたときに出す
pub(super) fn doc_item(doc: &Doc, show_kind: bool) -> String {
    let kind = if show_kind && !doc.kind.is_empty() {
        format!(
            " <span class=\"kind\">{}</span>",
            esc(kind_label(&doc.kind))
        )
    } else {
        String::new()
    };
    format!(
        "<li><time>{}</time><span class=\"what\"><a href=\"{}\" title=\"{}\">{}</a>{kind}</span>{}</li>",
        esc(&doc.date),
        kb_url(&doc.rel),
        esc(&doc.rel.to_string_lossy()),
        esc(&doc.title),
        status_chip(&doc.kind, &doc.status, false),
    )
}

pub(super) fn doc_list(docs: &[&Doc], show_kind: bool) -> String {
    let dated = docs.iter().any(|d| !d.date.is_empty());
    let items: String = docs.iter().map(|d| doc_item(d, show_kind)).collect();
    format!(
        "<ul class=\"docs{}\">{items}</ul>",
        if dated { "" } else { " undated" }
    )
}

/// 先頭の `limit` 件だけを出し、残りは折りたたむ
pub(super) fn folded_list(docs: &[&Doc], limit: usize, show_kind: bool) -> String {
    // 残りが1・2件なら、開く手間をかけさせない
    if docs.len() <= limit + 2 {
        return doc_list(docs, show_kind);
    }
    format!(
        "{}<details class=\"more\"><summary>残り {} 件</summary>{}</details>",
        doc_list(&docs[..limit], show_kind),
        docs.len() - limit,
        doc_list(&docs[limit..], show_kind)
    )
}

/// プロダクトを、関係するページの最終更新日が新しい順に並べる
fn projects_by_update(root: &Path, docs: &[Doc]) -> Result<Vec<(Project, String)>> {
    let mut projects: Vec<(Project, String)> = registry::projects(root)?
        .into_iter()
        .map(|p| {
            let last = docs
                .iter()
                .filter(|d| d.projects.contains(&p.name))
                .map(|d| d.date.as_str())
                .max()
                .unwrap_or("")
                .to_string();
            (p, last)
        })
        .collect();
    projects.sort_by(|a, b| b.1.cmp(&a.1));
    Ok(projects)
}

/// 領域の中の、決定・知見・ノートの置き場所
const SHELVES: [(&str, &str); 3] = [
    ("decisions", "決定"),
    ("insights", "知見"),
    ("notes", "ノート"),
];

/// 左のナビ。`here` は開いているページの URL、`projects` は開いているページに関係するプロダクト
pub(super) fn nav(root: &Path, docs: &[Doc], here: &str, projects: &[String]) -> Result<String> {
    let link = |url: &str, text: &str, current: bool, class: &str| {
        format!(
            "<li{class}><a href=\"{}\"{}>{}</a></li>",
            esc(url),
            if current {
                " aria-current=\"true\""
            } else {
                ""
            },
            esc(text)
        )
    };
    let mut out = String::from("<h2>領域</h2><ul>");
    for d in registry::domains(root)? {
        let url = format!("/kb/{}/", d.name);
        out.push_str(&link(&url, &d.name, here == url, ""));
        for (dir, label) in SHELVES {
            let shelf = Path::new("kb").join(&d.name).join(dir);
            if docs.iter().any(|doc| doc.rel.starts_with(&shelf)) {
                let url = format!("{}/", kb_url(&shelf));
                out.push_str(&link(&url, label, here.starts_with(&url), " class=\"sub\""));
            }
        }
    }
    out.push_str("</ul><h2>プロダクト</h2><ul>");
    for (p, _) in projects_by_update(root, docs)? {
        let url = format!("/project/{}", p.name);
        let current = here == url || projects.contains(&p.name);
        out.push_str(&link(&url, &p.name, current, ""));
    }
    out.push_str("</ul>");
    Ok(out)
}

// ---- トップ ----

/// トップに出す「最近の更新」の件数
const RECENT: usize = 12;

pub fn index(root: &Path) -> Result<String> {
    let docs = docs(root)?;
    // 概要はすぐ下のカードにあり、history.md は古い行の移し先なので、更新として出さない
    let mut recent: Vec<&Doc> = docs
        .iter()
        .filter(|d| !matches!(d.kind.as_str(), "source" | "project"))
        .filter(|d| !d.rel.ends_with("history.md"))
        .collect();
    newest_first(&mut recent);
    recent.truncate(RECENT);
    let mut body = format!(
        "<h1 class=\"sr\">ika</h1><h2 id=\"recent\">最近の更新</h2>{}",
        doc_list(&recent, true)
    );

    body.push_str("<h2 id=\"projects\">プロダクト</h2><ul class=\"cards\">");
    for (p, last) in projects_by_update(root, &docs)? {
        // 動いているのが当たり前なので、そうでないものだけ状態を出す
        let status = if p.status == "active" {
            String::new()
        } else {
            format!("<span class=\"st\">{}</span>", esc(&p.status))
        };
        body.push_str(&format!(
            "<li><a href=\"/project/{n}\"><b>{n}</b>{status}<time>{}</time><span>{}</span></a></li>",
            esc(&last),
            esc(&p.summary),
            n = esc(&p.name),
        ));
    }
    body.push_str("</ul><h2 id=\"domains\">領域</h2><ul class=\"list\">");
    for d in registry::domains(root)? {
        let counts: String = SHELVES
            .iter()
            .map(|(dir, label)| {
                let shelf = Path::new("kb").join(&d.name).join(dir);
                let count = docs
                    .iter()
                    .filter(|doc| doc.rel.starts_with(&shelf))
                    .count();
                if count == 0 {
                    format!(" · {label} 0")
                } else {
                    format!(" · <a href=\"{}/\">{label} {count}</a>", kb_url(&shelf))
                }
            })
            .collect();
        body.push_str(&format!(
            "<li><a href=\"/kb/{n}/\">{n}</a> <span class=\"muted\">{}{counts}</span></li>",
            esc(&d.summary),
            n = esc(&d.name),
        ));
    }
    body.push_str("</ul>");
    body.push_str(&super::datasets::section(root)?);
    body.push_str(&super::tags::section(&docs));
    Ok(layout(&Page {
        title: "ika",
        nav: nav(root, &docs, "/", &[])?,
        body,
        ..Page::default()
    }))
}

// ---- ディレクトリ ----

fn crumbs(rel: &Path) -> String {
    let mut out = String::from("<div class=\"crumbs\"><a href=\"/\">ika</a>");
    let mut path = PathBuf::new();
    let parts: Vec<_> = rel.iter().collect();
    for (i, part) in parts.iter().enumerate() {
        path.push(part);
        let name = part.to_string_lossy();
        if i + 1 == parts.len() {
            out.push_str(&format!(" / {}", esc(&name)));
        } else {
            out.push_str(&format!(
                " / <a href=\"{}/\">{}</a>",
                kb_url(&path),
                esc(&name)
            ));
        }
    }
    out.push_str("</div>");
    out
}

/// ディレクトリの見出し。決まった置き場所は日本語にする
fn directory_title(rel: &Path) -> String {
    let name = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let last = name(rel);
    match last.as_str() {
        "decisions" => "決定".into(),
        "insights" => "知見".into(),
        "notes" => "ノート".into(),
        "specs" => "要件書".into(),
        "sources" => "取り込んだ資料".into(),
        year if rel.parent().is_some_and(|p| name(p) == "notes") => format!("ノート {year}"),
        _ => format!("{}/", rel.to_string_lossy()),
    }
}

pub fn directory(root: &Path, rel: &Path) -> Result<String> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(root.join(rel))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // シンボリックリンクは辿らない（file_type はリンク自身の種類を返す）
        if entry.file_type()?.is_dir() && !name.starts_with('.') {
            dirs.push(name);
        }
    }
    dirs.sort();
    let all = docs(root)?;
    let mut files: Vec<&Doc> = all.iter().filter(|d| d.rel.parent() == Some(rel)).collect();
    // 日付つきのファイル名（YYYY-MM-DD-…）が並ぶ置き場所は、新しい順にして月ごとに区切る。
    // 日付は表示しているもの（フロントマター）を使い、無ければファイル名から取る
    let day = |d: &Doc| -> Option<String> {
        let name = d.rel.file_name()?.to_string_lossy().into_owned();
        let head = name.get(..10)?;
        let shaped = |text: &str| {
            text.len() == 10
                && text.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => b == b'-',
                    _ => b.is_ascii_digit(),
                })
        };
        let day = if shaped(&d.date) { &d.date } else { head };
        shaped(head).then(|| day.to_string())
    };
    let month = |d: &Doc| day(d).map(|day| day[..7].to_string());
    let dated = files.iter().all(|d| day(d).is_some());
    if dated {
        files.sort_by(|a, b| (day(b), &b.rel).cmp(&(day(a), &a.rel)));
    }

    let mut body = format!("{}<h1>{}</h1>", crumbs(rel), esc(&directory_title(rel)));
    if !dirs.is_empty() {
        body.push_str("<ul class=\"list\">");
        for name in dirs {
            let inside = rel.join(&name);
            let count = all.iter().filter(|d| d.rel.starts_with(&inside)).count();
            body.push_str(&format!(
                "<li><a href=\"{}/\">{}/</a> <span class=\"muted\">{count} 件</span></li>",
                kb_url(&inside),
                esc(&name)
            ));
        }
        body.push_str("</ul>");
    }
    let mut toc = Vec::new();
    let kinds_differ = files.windows(2).any(|w| w[0].kind != w[1].kind);
    if dated && !files.is_empty() {
        body.push_str(&format!(
            "<p class=\"muted\">{} 件・新しい順</p>",
            files.len()
        ));
        for group in files.chunk_by(|a, b| month(a) == month(b)) {
            let month = month(group[0]).expect("dated");
            let id = format!("m-{month}");
            body.push_str(&format!(
                "<h2 class=\"month\" id=\"{id}\">{month}<span class=\"n\">{} 件</span></h2>{}",
                group.len(),
                doc_list(group, kinds_differ)
            ));
            toc.push(Toc::new(&id, &format!("{month}（{}）", group.len())));
        }
    } else if !files.is_empty() {
        body.push_str(&doc_list(&files, kinds_differ));
    }
    Ok(layout(&Page {
        title: &rel.to_string_lossy(),
        nav: nav(root, &all, &format!("{}/", kb_url(rel)), &[])?,
        toc,
        body,
        ..Page::default()
    }))
}

// ---- Markdown ----

/// 本文の相対リンクを、元のファイル（`doc`。ルートからの相対）の場所から解決して `/kb/...` の URL にする。
/// README はプロダクトのページ（`/project/<name>`）にも埋め込むので、ページの URL を基準にすると切れる
fn resolve_link(url: &str, doc: &Path) -> String {
    let split = url.find(['?', '#']).unwrap_or(url.len());
    let (path, suffix) = url.split_at(split);
    let has_scheme = path
        .split('/')
        .next()
        .is_some_and(|first| first.contains(':'));
    if path.is_empty() || path.starts_with('/') || has_scheme {
        return url.to_string();
    }
    let Some(decoded) = percent_decode(path, false) else {
        return url.to_string();
    };
    let mut parts: Vec<String> = doc
        .parent()
        .map(|dir| {
            dir.iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return url.to_string();
                }
            }
            name => parts.push(name.to_string()),
        }
    }
    let trailing = if decoded.ends_with('/') && !parts.is_empty() {
        "/"
    } else {
        ""
    };
    format!("/{}{trailing}{suffix}", percent_encode(&parts.join("/")))
}

/// Markdown を HTML にする（[`render::markdown`]）。相対リンクは `doc`（元のファイル）を基準に解決する。
/// 図の記法の誤りは、その場所に理由を表示する（取り込んだ資料の図は展開しない）
pub fn markdown(text: &str, doc: &Path) -> Rendered {
    let link = |_kind, url: &str| Href::Url(resolve_link(url, doc));
    render::markdown(
        text,
        &RenderOptions {
            link: &link,
            diagrams: !crate::import::is_source_path(doc),
            id_prefix: "",
            heading_shift: 0,
        },
    )
}

/// 本文の見出し（h2・h3）から作る目次
fn toc_of(rendered: &Rendered) -> Vec<Toc> {
    rendered
        .headings
        .iter()
        .filter(|h| matches!(h.level, 2 | 3))
        .map(|h| Toc {
            id: h.id.clone(),
            text: h.text.clone(),
            sub: h.level == 3,
        })
        .collect()
}

/// 折りたたんだ節の小見出しは目次から省く
fn drop_folded(toc: &mut Vec<Toc>, article: &str) {
    let mut folded = false;
    toc.retain(|t| {
        if !t.sub {
            folded = article.contains(&format!("</summary><div id=\"{}\">", esc(&t.id)));
        }
        !(t.sub && folded)
    });
}

/// これより短い節は、折りたたまずに出す（字数）
const FOLD_CHARS: usize = 200;

/// 記録・根拠として残すための節か。人が読むときは題だけ見えれば足りる。
/// 「詳細」は、先頭にまとめがあるときだけ（無ければ、開かないと何も分からない）
fn is_record(title: &str, summarized: bool) -> bool {
    title.starts_with("実装の記録")
        || title.starts_with("追記")
        || matches!(title, "関連" | "出典" | "参考")
        || (summarized && title.starts_with("詳細"))
}

/// タグを除いた文字。実体参照は1つで1字と数えないので、字数は目安
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// 引用やリストの途中で切れていないか。切れている節は囲まない
fn is_whole(html: &str) -> bool {
    ["blockquote", "ul", "ol", "li", "div", "table"]
        .iter()
        .all(|tag| {
            let open = html.matches(&format!("<{tag}>")).count()
                + html.matches(&format!("<{tag} ")).count();
            open == html.matches(&format!("</{tag}>")).count()
        })
}

/// 本文を h2 ごとの節に分け、人が読む順に強弱を付ける: 先頭のまとめと「決定」は枠で囲み、
/// 記録の節は題だけにして折りたたむ。`open` なら折りたたみを開いておく（検索から来たとき）。
/// 折りたたみの中に見出しの id を置くので、目次や `#` つきのリンクで来ると自動で開く
fn shape(article: &str, kind: &str, open: bool) -> String {
    const HEAD: &str = "<h2 id=\"";
    let mut starts: Vec<usize> = article.match_indices(HEAD).map(|(i, _)| i).collect();
    let mut out = article[..starts.first().copied().unwrap_or(article.len())].to_string();
    starts.push(article.len());
    let mut summarized = false;
    for (n, range) in starts.windows(2).enumerate() {
        let section = &article[range[0]..range[1]];
        let parts = section[HEAD.len()..]
            .split_once("\">")
            .and_then(|(id, rest)| {
                rest.split_once("</h2>")
                    .map(|(title, body)| (id, title, body))
            });
        let Some((id, title, body)) = parts.filter(|_| is_whole(section)) else {
            out.push_str(section);
            continue;
        };
        let name = plain(title);
        let name = name.trim();
        let chars = plain(body)
            .split_whitespace()
            .map(|w| w.chars().count())
            .sum::<usize>();
        if n == 0 && matches!(name, crate::summary::TITLE | "要点") {
            summarized = true;
            out.push_str(&format!("<section class=\"digest\">{section}</section>"));
        } else if kind == "decision" && (name == "決定" || name.starts_with("決定（")) {
            out.push_str(&format!("<section class=\"verdict\">{section}</section>"));
        } else if is_record(name, summarized) && chars > FOLD_CHARS {
            out.push_str(&format!(
                "<details class=\"fold\"{}><summary><h2>{title}</h2><span class=\"n\">約 {} 字</span></summary>\
                 <div id=\"{id}\">{body}</div></details>",
                if open { " open" } else { "" },
                chars.div_ceil(100) * 100
            ));
        } else {
            out.push_str(section);
        }
    }
    out
}

/// `needles` があれば（検索結果から開いたとき）、見出しと本文の一致をハイライトする
pub fn markdown_page(root: &Path, rel: &Path, text: &str, needles: &[String]) -> Result<String> {
    let fields = frontmatter::parse(text).ok().flatten().unwrap_or_default();
    let field = |key: &str| fields.get(key).cloned().unwrap_or_default();
    let list = |key: &str| {
        fields
            .get(key)
            .and_then(|v| frontmatter::list(v).ok())
            .unwrap_or_default()
    };
    let title = Some(field("title"))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| rel.file_name().unwrap_or_default().to_string_lossy().into());

    let kind = field("type");
    let mut meta = vec![format!(
        "<span class=\"kind\">{}</span>{}",
        esc(kind_label(&kind)),
        status_chip(&kind, &field("status"), true)
    )];
    if !field("date").is_empty() {
        meta.push(esc(&field("date")));
    }
    if let Some(label) = crate::kb::review::label_of(&fields) {
        meta.push(esc(&label));
    }
    let related = list("projects");
    let projects: Vec<_> = related
        .iter()
        .map(|p| format!("<a href=\"/project/{}\">{}</a>", esc(p), esc(p)))
        .collect();
    if !projects.is_empty() {
        meta.push(format!("プロダクト: {}", projects.join(", ")));
    }
    let tags: Vec<_> = list("tags")
        .iter()
        .map(|t| format!("<a href=\"{}\">#{}</a>", super::tags::tag_url(t), esc(t)))
        .collect();
    if !tags.is_empty() {
        meta.push(tags.join(" "));
    }
    let source = field("source");
    if is_web_url(&source) {
        meta.push(format!("出典: <a href=\"{0}\">{0}</a>", esc(&source)));
    } else if !source.is_empty() {
        meta.push(format!("出典: {}", esc(&source)));
    }

    let rendered = markdown(frontmatter::body(text), rel);
    let mut toc = toc_of(&rendered);
    // 取り込んだ資料は原本の写しなので、手を加えない
    let article = if kind == "source" {
        rendered.html
    } else {
        shape(&rendered.html, &kind, !needles.is_empty())
    };
    drop_folded(&mut toc, &article);
    let mut body = if needles.is_empty() {
        format!(
            "{}<h1>{}</h1><div class=\"meta\">{}</div><article>{article}</article>",
            crumbs(rel),
            esc(&title),
            meta.join(" · "),
        )
    } else {
        let (article, count) = highlight::html(&article, needles);
        let words: String = needles.iter().map(|n| format!("「{}」", esc(n))).collect();
        let note = if count == 0 {
            format!("{words}は本文に見つかりません（フロントマターで当たった可能性があります）")
        } else {
            format!(
                "{words}を <a href=\"#{}\">{count} か所</a>ハイライト",
                highlight::ANCHOR
            )
        };
        format!(
            "{}<h1>{}</h1><div class=\"meta\">{}</div>\
             <div class=\"meta hl-note\">{note} · <a href=\"{}\">消す</a></div><article>{article}</article>",
            crumbs(rel),
            highlight::text(&title, needles),
            meta.join(" · "),
            kb_url(rel),
        )
    };

    let all = docs(root)?;
    let referrers = kb::inbound(root, rel)?;
    let mut linked: Vec<&Doc> = all.iter().filter(|d| referrers.contains(&d.rel)).collect();
    if !linked.is_empty() {
        newest_first(&mut linked);
        body.push_str(&format!(
            "<h2 id=\"linked-from\">このページへのリンク<span class=\"n\">{} 件</span></h2>{}",
            linked.len(),
            folded_list(&linked, 8, true)
        ));
        toc.push(Toc::new("linked-from", "このページへのリンク"));
    }
    Ok(layout(&Page {
        title: &title,
        nav: nav(root, &all, &kb_url(rel), &related)?,
        toc,
        body,
        ..Page::default()
    }))
}

// ---- プロダクト ----

pub fn project_page(root: &Path, name: &str) -> Result<Option<String>> {
    let projects = registry::projects(root)?;
    let Some(p): Option<&Project> = projects.iter().find(|p| p.name == name) else {
        return Ok(None);
    };
    let mut meta = Vec::new();
    if p.status != "active" {
        meta.push(format!("<span class=\"st\">{}</span>", esc(&p.status)));
    }
    if is_web_url(&p.url) {
        meta.push(format!("<a href=\"{0}\">{0}</a>", esc(&p.url)));
    }
    if !p.path.is_empty() {
        meta.push(format!("<code>{}</code>", esc(&p.path)));
    }

    let readme = registry::readme_path(root, name);
    let readme_rel = readme.strip_prefix(root).unwrap_or(&readme).to_path_buf();
    let all = docs(root)?;
    let mut related: Vec<&Doc> = all
        .iter()
        .filter(|d| d.rel != readme_rel && d.projects.iter().any(|x| x == name))
        .collect();
    newest_first(&mut related);
    // 種類ごとに分ける。ここにない種類は「その他」
    let known = |kind: &str| KINDS.iter().any(|(k, _)| *k == kind);
    let mut groups: Vec<(&str, &str, Vec<&Doc>)> = KINDS
        .iter()
        .map(|(kind, label)| {
            let inside = related.iter().copied().filter(|d| d.kind == *kind);
            (*kind, *label, inside.collect())
        })
        .collect();
    let others = related.iter().copied().filter(|d| !known(&d.kind));
    groups.push(("other", "その他", others.collect()));
    groups.retain(|(_, _, inside)| !inside.is_empty());

    let jumps: String = groups
        .iter()
        .map(|(kind, label, inside)| {
            format!(
                "<li><a href=\"#rel-{kind}\">{label}<span class=\"n\">{}</span></a></li>",
                inside.len()
            )
        })
        .collect();
    let mut body = format!(
        "<h1>{}</h1><p class=\"lede\">{}</p><div class=\"meta\">{}</div>",
        esc(&p.name),
        esc(&p.summary),
        meta.join(" · ")
    );
    if !jumps.is_empty() {
        body.push_str(&format!("<ul class=\"tags jumps\">{jumps}</ul>"));
    }

    let mut toc = Vec::new();
    if let Ok(text) = fs::read_to_string(&readme) {
        let rendered = markdown(frontmatter::body(&text), &readme_rel);
        toc = toc_of(&rendered);
        let article = shape(&rendered.html, "project", false);
        drop_folded(&mut toc, &article);
        body.push_str(&format!(
            "<h2 id=\"readme\">概要 <a class=\"muted\" href=\"{}\">README</a></h2><article>{}</article>",
            kb_url(&readme_rel),
            // 概要の一文はページの先頭に出しているので、README の冒頭にある同じ文は省く
            article.replacen(&format!("<p>{}</p>", esc(&p.summary)), "", 1)
        ));
    }

    body.push_str(&format!("<h2 id=\"rel\">関連（{} 件）</h2>", related.len()));
    toc.push(Toc::new("rel", "関連ページ"));
    for (kind, label, inside) in &groups {
        body.push_str(&format!(
            "<h3 id=\"rel-{kind}\">{label}<span class=\"n\">{} 件</span></h3>{}",
            inside.len(),
            folded_list(inside, 5, false)
        ));
        toc.push(Toc {
            sub: true,
            ..Toc::new(
                &format!("rel-{kind}"),
                &format!("{label}（{}）", inside.len()),
            )
        });
    }
    Ok(Some(layout(&Page {
        title: name,
        nav: nav(root, &all, &format!("/project/{name}"), &[])?,
        toc,
        body,
        ..Page::default()
    })))
}

// ---- 検索 ----

/// 全文検索で1ページに出す件数
const SEARCH_LIMIT: usize = 50;

fn select(name: &str, label: &str, current: &str, options: &[String]) -> String {
    let mut out = format!(
        "<select name=\"{name}\"><option value=\"\">{}</option>",
        esc(label)
    );
    for option in options {
        let selected = if option == current { " selected" } else { "" };
        out.push_str(&format!("<option{selected}>{}</option>", esc(option)));
    }
    out.push_str("</select>");
    out
}

pub fn search_page(root: &Path, req: &Request) -> Result<String> {
    let param = |key: &str| req.param(key).unwrap_or("").to_string();
    let q = param("q");
    let (domain, project, kind, tag) = (
        param("domain"),
        param("project"),
        param("type"),
        param("tag"),
    );
    let any = req.param("any").is_some();
    let exact = req.param("exact").is_some();

    let domains: Vec<_> = registry::domains(root)?
        .into_iter()
        .map(|d| d.name)
        .collect();
    let projects: Vec<_> = registry::projects(root)?
        .into_iter()
        .map(|p| p.name)
        .collect();
    let kinds: Vec<_> = [
        "decision", "insight", "project", "design", "spec", "note", "source",
    ]
    .map(String::from)
    .into();

    let titles = docs(root)?;
    let page = |query: &str, body: String| -> Result<String> {
        Ok(layout(&Page {
            title: "検索",
            query,
            nav: nav(root, &titles, "/search", &[])?,
            body,
            ..Page::default()
        }))
    };
    let mut body = format!(
        "<h1>検索</h1><form class=\"search\" action=\"/search\" method=\"get\">\
         <input name=\"q\" value=\"{}\" placeholder=\"検索語（空白区切り）\" size=\"26\">{}{}{}\
         <input name=\"tag\" value=\"{}\" placeholder=\"タグ\" size=\"10\">\
         <label><input type=\"checkbox\" name=\"any\" value=\"1\"{}> どれか</label>\
         <label><input type=\"checkbox\" name=\"exact\" value=\"1\"{}> 文字列一致</label><button>検索</button></form>",
        esc(&q),
        select("domain", "領域", &domain, &domains),
        select("project", "プロダクト", &project, &projects),
        select("type", "種類", &kind, &kinds),
        esc(&tag),
        if any { " checked" } else { "" },
        if exact { " checked" } else { "" },
    );

    if [&q, &domain, &project, &kind, &tag]
        .iter()
        .all(|v| v.is_empty())
    {
        body.push_str("<p class=\"muted\">検索語か絞り込みを指定してください。日本語の形態素解析つきの全文検索で、文でも引け、関連の強い順に並びます。「文字列一致」にすると、検索語をそのまま含むページを信頼度順（採用済みの決定 → 知見 → プロダクト概要 → 案の決定 → ノート → 覆された決定）に出します。</p>");
        return page("", body);
    }
    let terms: Vec<String> = q.split_whitespace().map(String::from).collect();
    // ハイライトする語。全文検索は一致行の選び方（fts::needles）にそろえ、形態素の表層形・基本形も含める
    let needles: Vec<String> = if exact {
        terms.iter().map(|t| t.to_lowercase()).collect()
    } else {
        fts::needles(&terms).into_iter().collect()
    };
    // 結果から開くページにも語を渡し、最初の一致まで送る
    let hl_suffix = if needles.is_empty() {
        String::new()
    } else {
        format!(
            "?hl={}#{}",
            percent_encode(&needles.join(" ")),
            highlight::ANCHOR
        )
    };
    let domain = Some(domain).filter(|v| !v.is_empty());
    let project = Some(project).filter(|v| !v.is_empty());
    let tag = Some(tag).filter(|v| !v.is_empty());
    let kind = Some(kind).filter(|v| !v.is_empty());
    let item = |rel: &Path, date: &str, lines: &[(usize, String)]| {
        let doc = titles.iter().find(|d| d.rel == rel);
        let title = doc.map_or_else(|| rel.to_string_lossy().into(), |d| d.title.clone());
        let label = doc.map_or_else(String::new, |d| {
            format!(
                "<span class=\"kind\">{}</span>{} ",
                esc(kind_label(&d.kind)),
                status_chip(&d.kind, &d.status, true)
            )
        });
        let mut out = format!(
            "<li>{label}<a href=\"{}{}\">{}</a> <span class=\"muted\">{}</span><span class=\"path\">{}</span>",
            kb_url(rel),
            esc(&hl_suffix),
            highlight::text(&title, &needles),
            esc(date),
            esc(&rel.to_string_lossy())
        );
        for (n, line) in lines.iter().take(3) {
            out.push_str(&format!(
                "<div class=\"snippet\">{n}: {}</div>",
                highlight::snippet(line, &needles, 200)
            ));
        }
        out.push_str("</li>");
        out
    };

    if exact {
        let args = search::Args {
            terms,
            domain,
            project,
            tag,
            kind,
            status: None,
            any,
            files: false,
            limit: None,
        };
        let hits = search::find(root, &args)?;
        body.push_str(&format!(
            "<p class=\"muted\">{} 件（文字列一致・信頼度順）</p><ul class=\"list\">",
            hits.len()
        ));
        for hit in hits {
            body.push_str(&item(&hit.rel, &hit.date, &hit.lines));
        }
    } else {
        let args = fts::Args {
            terms,
            domain,
            project,
            tag,
            kind,
            any,
            limit: Some(SEARCH_LIMIT),
            ..fts::Args::default()
        };
        let found = fts::find(root, &args)?;
        let shown = if found.hits.len() < found.total {
            format!("関連の強い順に上位 {} 件", found.hits.len())
        } else {
            "関連の強い順".to_string()
        };
        let stale = if found.stale {
            "。索引を別の ika が更新中のため、更新前の索引で探しました"
        } else {
            ""
        };
        body.push_str(&format!(
            "<p class=\"muted\">{} 件（{shown}）{stale}</p><ul class=\"list\">",
            found.total
        ));
        for hit in found.hits {
            body.push_str(&item(Path::new(&hit.rel), &hit.date, &hit.lines));
        }
    }
    body.push_str("</ul>");
    page(&q, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_renders_but_never_emits_raw_html_or_script_links() {
        let html = markdown(
            "# 見出し\n\n<script>alert(1)</script>\n\n[x](javascript:alert(1)) [y](https://example.test/a) [z](../a.md)\n\n| a | b |\n|---|---|\n| 1 | 2 |\n",
            Path::new("kb/tech/notes/x.md"),
        ).html;
        assert!(html.contains("<h1 id=\"見出し\">見出し</h1>"), "{html}");
        assert!(html.contains("<table>"));
        assert!(!html.contains("<script>"), "{html}");
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains("href=\"https://example.test/a\""));
        assert!(html.contains("href=\"/kb/tech/a.md\""), "{html}");
    }

    #[test]
    fn markdown_keeps_single_newlines_as_line_breaks() {
        let html = markdown("1行目\n2行目\n\n3行目", Path::new("kb/x.md")).html;
        assert!(html.contains("<p>1行目<br />\n2行目</p>"), "{html}");
        assert!(html.contains("<p>3行目</p>"), "{html}");
    }

    #[test]
    fn markdown_links_bare_urls_but_not_inside_code_or_links() {
        let html = markdown(
            "出典 https://example.test/a?x=1&y=2 です。(https://example.test/b). [t](https://example.test/c) `https://example.test/d`\n\n```\nhttps://example.test/e\n```\n\nhttps://example.test/f_g_h\n",
            Path::new("kb/x.md"),
        ).html;
        assert!(
            html.contains("<a href=\"https://example.test/a?x=1&amp;y=2\">"),
            "{html}"
        );
        assert!(
            html.contains("href=\"https://example.test/b\">https://example.test/b</a>)."),
            "{html}"
        );
        assert_eq!(
            html.matches("href=\"https://example.test/c\"").count(),
            1,
            "{html}"
        );
        assert!(!html.contains("href=\"https://example.test/d\""), "{html}");
        assert!(!html.contains("href=\"https://example.test/e\""), "{html}");
        assert!(
            html.contains("href=\"https://example.test/f_g_h\""),
            "{html}"
        );
    }

    #[test]
    fn markdown_resolves_relative_links_from_the_source_file() {
        // README はプロダクトのページにも埋め込むので、ページの URL ではなくファイルの場所が基準
        let html = markdown(
            "[a](../../tech/notes/2026/a.md) [b](specs/b.md#x) [c](./sources/c%20d.md) [d](../other/) [e](#top) [f](/kb/tech/) [g](../../../../up.md) ![i](img/p.png)",
            Path::new("kb/projects/foo/README.md"),
        ).html;
        for href in [
            "/kb/tech/notes/2026/a.md",
            "/kb/projects/foo/specs/b.md#x",
            "/kb/projects/foo/sources/c%20d.md",
            "/kb/projects/other/",
            "#top",
            "/kb/tech/",
            "../../../../up.md",
        ] {
            assert!(html.contains(&format!("href=\"{href}\"")), "{href}: {html}");
        }
        assert!(
            html.contains("src=\"/kb/projects/foo/img/p.png\""),
            "{html}"
        );
    }

    #[test]
    fn sections_are_framed_or_folded_for_people() {
        let long = "あ".repeat(FOLD_CHARS + 1);
        let html = format!(
            "<p>前</p><h2 id=\"まとめ\">まとめ</h2><ul><li>a</li></ul><h2 id=\"決定\">決定</h2><p>A</p>\
             <h2 id=\"詳細\">詳細</h2><p>{long}</p><h2 id=\"出典\">出典</h2><p>短い</p>"
        );
        let out = shape(&html, "decision", false);
        assert!(
            out.starts_with("<p>前</p><section class=\"digest\"><h2 id=\"まとめ\">"),
            "{out}"
        );
        assert!(
            out.contains("<section class=\"verdict\"><h2 id=\"決定\">決定</h2><p>A</p></section>")
        );
        assert!(
            out.contains("<details class=\"fold\"><summary><h2>詳細</h2>"),
            "{out}"
        );
        assert!(out.contains("<div id=\"詳細\"><p>あ"));
        let toc = |sub, id: &str| Toc {
            sub,
            ..Toc::new(id, id)
        };
        let mut items = vec![
            toc(false, "決定"),
            toc(true, "A"),
            toc(false, "詳細"),
            toc(true, "B"),
        ];
        drop_folded(&mut items, &out);
        assert_eq!(
            items.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["決定", "A", "詳細"]
        );
        // 短い節はそのまま
        assert!(out.ends_with("<h2 id=\"出典\">出典</h2><p>短い</p>"));
        assert!(shape(&html, "decision", true).contains("<details class=\"fold\" open>"));
        // 「決定」を囲むのは決定のページだけ
        assert!(!shape(&html, "spec", false).contains("verdict"));
    }

    #[test]
    fn details_stay_open_without_a_summary_and_broken_sections_are_left_alone() {
        let long = "あ".repeat(FOLD_CHARS + 1);
        let detail = format!("<h2 id=\"背景\">背景</h2><h2 id=\"詳細\">詳細</h2><p>{long}</p>");
        assert_eq!(shape(&detail, "note", false), detail);
        let quoted =
            format!("<blockquote><h2 id=\"追記\">追記</h2><p>{long}</p></blockquote><p>後</p>");
        assert_eq!(shape(&quoted, "note", false), quoted);
        assert_eq!(shape("<p>x</p>", "note", false), "<p>x</p>");
    }

    #[test]
    fn lists_show_only_unsettled_statuses() {
        assert_eq!(status_chip("decision", "accepted", false), "");
        assert!(status_chip("decision", "accepted", true).contains("採用"));
        assert!(status_chip("decision", "proposed", false).contains("案"));
        assert_eq!(status_chip("note", "x", true), "");
    }

    #[test]
    fn esc_escapes_html_metacharacters() {
        assert_eq!(
            esc("<a href=\"x\">&'"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
    }

    #[test]
    fn kb_url_encodes_each_segment() {
        assert_eq!(
            kb_url(Path::new("kb/tech/日本 語.md")),
            "/kb/tech/%E6%97%A5%E6%9C%AC%20%E8%AA%9E.md"
        );
    }
}
