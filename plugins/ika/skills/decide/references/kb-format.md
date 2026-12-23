# kb — ナレッジベースの書式

フロントマター・ファイル名・リンクの書き方。`ika new` がパスとフロントマターを作り、`ika check` の指摘が出たとき・CLI なしで書くときに読む。置き場所は `kb-layout.md`。

## フロントマター

すべての Markdown の先頭に置く。
値は1行で書き、リストは `[a, b]` のインライン形式にする（複数行のYAMLは使わない）。
領域はディレクトリで決まるので書かない。

```yaml
---
title: 内容が分かる一文のタイトル
type: note            # project | spec | design | note | insight | decision | source
date: 2026-10-14      # 作成日。insight と project は最終更新日として使う
reviewed: 2026-10-20  # 任意。確かめ直した日（ika kb review）。stale は date と遅いほうを基準にする
projects: [foo]       # data/projects.csv の name。横断的な内容なら複数、無関係なら []
tags: [foo, bar-baz]  # 小文字・ハイフン区切り
source: https://...   # 任意。出典URL
status: accepted      # decision と spec のみ必須。decision: proposed | accepted | superseded | rejected
                      # spec: draft | approved | done | dropped
# source のみ（ika import が書く）: source（原本の URL かパス。必須）、format（md・docx・pdf など）、hash（原本の SHA-256）
---
```

## 種類と置き場所

| type | 置き場所 | ファイル名 | 性質 |
|---|---|---|---|
| project | `projects/<name>/README.md` | 固定 | プロダクトの現状。変わったら更新する |
| note | `<領域>/notes/YYYY/` | `YYYY-MM-DD-<slug>.md` | 情報収集・調査・ログ。原則追記のみ |
| insight | `<領域>/insights/` | `<slug>.md` | 蒸留した知見。根拠の note へリンクし、育てる |
| decision | `<領域>/decisions/` | `YYYY-MM-DD-<slug>.md` | 意思決定。覆すときは新しく作り、古い方を `superseded` に |
| source | `projects/<name>/sources/`・`<領域>/sources/` | `<slug>.md` | 外部の資料の全文。`ika import` で作り、取り込み直すと上書きされる。直接編集せず、要点は README・要件書・ノートに書いてリンクする。本文のリンク切れは確かめない |
| design | `projects/<name>/` | `design.md` | 設計書。プロダクトごとに1枚、今の形に直す |
| spec | `projects/<name>/specs/` | `<slug>.md` | 要件書。機能1つ分の目的・範囲・受け入れ条件。`draft`（承認待ち）→ `approved` → `done`（実装済み。作った形に直す）、やめたら `dropped`。`projects` は置き場所のプロダクト1つ |

ほかの資料も `projects/<name>/` の下に置いてよい（type は内容に合わせる）。

## まとめ

人は先頭だけ読む。最初の節を `## まとめ` にし、表 `| 項目 | 内容 |` で `結論`（README は `何`）・`今`・`あなたがすること`（無ければ「なし」）を各120字まで。追記したら直す。insight と source には要らない。

## 表と図を中心に

箇条書きは1節5項目まで、超えるなら表。1セル1事実で60字まで。流れや構造は図にする。画像は `ika kb attach` で添え、代替文と表にも要点を書く（AI は画像を読めない）。ひな形の節の名前は変えず、該当しなければ「なし: 理由」と書く。

## 図

言語名つきのコードブロック（` ```flow ` など。Mermaid は使わない）で書き、記法は [diagrams.md](diagrams.md)。

## リンク

ノート間は相対パスの Markdown リンクで張る（例: `[根拠](../notes/2026/2026-10-14-foo.md)`）。
`[[...]]` 記法は ChatGPT や Codex で解けないので使わない。
