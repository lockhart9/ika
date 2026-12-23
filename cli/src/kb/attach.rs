//! `ika kb attach`: 画像を文書の隣の `img/` に写す。本文へは、出力した Markdown を貼る。
//! AI は本文を読むだけでは画像の中身が分からないので、代替文を必須にする

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::{atomic, guard_symlink, resolve};
use crate::new::slugify;
use crate::root::expand_tilde;
use crate::vcs;

/// これより大きい画像は、git の履歴に残り続けるので知らせる
const LARGE: usize = 1024 * 1024;

#[derive(clap::Args)]
pub struct Args {
    /// 写す画像ファイル（png・jpg・gif・webp）
    image: String,
    /// 画像を貼る文書（kb/ から始まる Markdown のパス）
    #[arg(long)]
    to: String,
    /// 代替文（何の画像か。画像を見られない読み手に伝わる一文）
    #[arg(long)]
    alt: String,
    /// ファイル名に足す英字。省略時は元のファイル名から作る
    #[arg(long)]
    name: Option<String>,
}

pub fn run(root: &Path, args: Args) -> Result<()> {
    let doc = resolve(root, &args.to)?;
    guard_symlink(root, &doc)?;
    if doc.extension().is_none_or(|e| e != "md") || !root.join(&doc).is_file() {
        bail!("貼り先の Markdown がありません: {}", doc.display());
    }
    let alt = args.alt.trim();
    if alt.is_empty() || alt.contains(['\n', '[', ']']) {
        bail!("--alt には、何の画像かを1行で書いてください（`[` `]` は使えません）");
    }
    let source: PathBuf = expand_tilde(&args.image);
    let bytes =
        fs::read(&source).with_context(|| format!("画像を読めません: {}", source.display()))?;
    let Some(ext) = image_type(&bytes) else {
        bail!(
            "添えられるのは png・jpg・gif・webp の画像だけです: {}",
            source.display()
        );
    };
    let stem = |path: &Path| {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let name = slugify(&args.name.unwrap_or_else(|| stem(&source)));
    if name.is_empty() {
        bail!("ファイル名にする英字を --name で指定してください");
    }
    let file = format!("{}-{name}.{ext}", slugify(&stem(&doc)));
    let rel = doc.parent().expect("kb 配下のパス").join("img").join(&file);
    guard_symlink(root, &rel)?;
    fs::create_dir_all(root.join(&rel).parent().expect("img/"))?;
    atomic::create_new_bytes(&root.join(&rel), &bytes)?;
    println!("![{alt}](img/{file})");
    eprintln!(
        "写しました: {}。上の行を本文に貼り、画像の要点は表にも書いてください",
        rel.display()
    );
    if bytes.len() > LARGE {
        eprintln!("注意: 画像が 1MB を超えています。小さくしてから添えると KB が太りません");
    }
    vcs::commit(root, &format!("kb attach {}", rel.display()));
    Ok(())
}

/// 中身の先頭で形式を確かめる（拡張子は信用しない）
fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}
