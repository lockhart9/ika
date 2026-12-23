---
name: project-sync
description: 開発中のサービスのリポジトリを読み、ika のプロダクト概要（README）を最新にする。「〜の現状をKBに反映して」「プロダクト概要を更新」「全プロダクトの棚卸し」で使う。
compatibility: ika CLI と環境変数 IKA_HOME が必要。Claude Code・Codex・ChatGPT デスクトップアプリ向け
---

# project-sync: プロダクト概要をリポジトリと同期する

`path` が空のプロダクト（事業・副業の検討など）はリポジトリが無いので対象外。README は `capture`・`decide` の結果やユーザーへの聞き取りで更新する。

KB は環境変数 `IKA_HOME` のディレクトリにある（未設定なら設定を頼む）。読み書きは `ika` CLI だけで行い、ファイルを直接 Read/Write/rg しない。対象リポジトリのパスは `data/projects.csv` の `path`。書式（[references/kb-format.md](references/kb-format.md)）は `ika check` の指摘が出たときだけ読む。
製品リポジトリには ika・KB への言及を書かない（ika 自身のリポジトリを除く。出典は一次情報の URL だけ。詳しくは [cycle の資料](../cycle/references/product-repo.md)）。

## 手順

1. 対象を決める（指定がなければ `status` が `active` のもの全部）。棚卸しのときは先に `ika kb stale` を実行する。「README がリポジトリより古い」に出たプロダクト（README の日付より後にコミットがあるもの）を優先し、出なかったものは動きが無いので飛ばしてよい（`unrecognized subcommand` と出る古い ika では全部を対象にする）
2. リポジトリを読む（書き換えない）
   - `README.md`、`CLAUDE.md` / `.claude/CLAUDE.md`、`AGENTS.md`、`docs/`
   - `git -C <path> log --since=<前回の date> --oneline` で前回更新以降の動き
   - `package.json` / `Cargo.toml` やデプロイ設定などで技術構成と公開ドメイン
3. リポジトリに仕様書・設計書（`docs/` の Markdown など）があれば、`import` スキルで取り込む（取り込み済みなら同じパスで取り込み直す。変わっていたときだけ上書きされる）
4. `kb/projects/<name>/README.md` を更新する。対象リポジトリで作業中でも `ika kb cat kb/projects/<name>/README.md --full` で読み、`ika kb edit`（部分置換）か `ika kb write --overwrite`（全文）で書く。KB のファイルを直接 Write/Edit しない
   - 最初の節「まとめ」を今の形に書き直す（無ければ足す）: 表 `| 項目 | 内容 |` に `何`・`今`・`あなたがすること`（無ければ「なし」）を各120字まで。「技術」は表と図で書き、全体の構成が分かれば `ika new design` の設計書にする
   - 「現状」の冒頭（フェーズ・今の状態）を今の形に書き直し、直近の動きを `- YYYY-MM-DD: 一文` で1〜3行足す（1行 120 字まで。詳しくは要件書かリポジトリに任せる）。足したら `ika project rotate <name>` で古い行を `history.md` へ移す
   - 「技術」の変化（メジャーバージョン、構成変更）
   - 「課題・次の打ち手」はリポジトリの TODO・docs から拾い、推測なら「推測」と書く。`cycle` スキルが次のテーマに使うので、1行1件で何をなぜやるかが分かるように書く。済んだ項目は打ち消し線で残さず消す
   - `ika kb search --type spec --status approved -p <name> -l` で承認済みの要件書を確かめ、実装済みなのに `approved` のままなら `done` にして「実装の記録」を足す
   - フロントマターの `date` を今日にする
5. URL や一行説明が変わっていたら `ika project set <name> --url ... --summary ...` で `data/projects.csv` を直す（CSV を直接編集しない）
6. 複数プロダクトに共通する気づきがあれば `capture` スキルで insight を提案する（同じ技術課題・運用の手間 → `tech`、同じ集客・収益の課題 → `business`）
   `ika kb stale -p <name>` に、古い価格・競合などを根拠にした README・知見・決定が出ていれば、確かめ直すかをユーザーに聞く（確かめ直すなら `capture` で新しいノートにして根拠を差し替える。勝手に書き換えない）
7. `ika check` を通し、更新内容を要約して報告する
