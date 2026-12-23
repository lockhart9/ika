---
name: capture
description: 調査メモ・知見・ビジネスや技術の事実を ika のナレッジベースに記録する。「メモして」「KBに残して」「記録しておいて」「この記事をまとめて保存」と頼まれたとき、調査で残す価値のある事実が出たときに使う。受信箱の整理や、古いナレッジの確かめ直しにも使う。
compatibility: ika CLI と環境変数 IKA_HOME が必要。Claude Code・Codex・ChatGPT デスクトップアプリ向け
---

# capture: ナレッジを記録する

KB は環境変数 `IKA_HOME` のディレクトリにある（未設定なら設定を頼む）。読み書きは `ika` CLI だけで行い、ファイルを直接 Read/Write/rg しない。フロントマターとパスは `ika new` が作るので、書式（[references/kb-format.md](references/kb-format.md)）は `ika check` の指摘が出たとき・CLI が無いときだけ読む。
製品リポジトリには ika・KB への言及を書かない（ika 自身のリポジトリを除く。出典は一次情報の URL だけ。詳しくは [cycle の資料](../cycle/references/product-repo.md)）。
KB にアクセスできない環境（claude.ai・ChatGPT web など）では、保存先のパスとフロントマター付きの本文を出力し、ユーザーに保存してもらう。

## 手順

1. 領域を決める（`ika domain list`）。基準は「何の判断に使うか」
   - 何を作るか・誰に届けるか・どう稼ぐか（市場・顧客・業界・競合・価格・集客・法務）→ `business`
   - どう作るか・どう動かすか（設計・実装・インフラ・ツール・運用・技術的なコスト）→ `tech`
   - 両方にまたがるなら主に使う側に置き、もう一方の関連ノートから相対リンクを張る
2. 種類を決める（何を書くかで決まる）
   - 起きたこと・調べたこと（その時点のログ）→ `note`
   - **今の状態**（設計・仕様・スキーマ・ドメインモデルなど、変わると古くなるもの）→ note にしない。`kb/projects/<name>/README.md` を更新するか、その下に資料を作る（`ika kb write kb/projects/<name>/<topic>.md`。type は `note` でよい。日付は最終更新日にして、更新して育てる）
   - 複数の事実から言える一般化された知見 → `insight`。先に `ika kb search --type insight -p <name> -l` で既存を探し、あれば更新する。書き方は [references/distill.md](references/distill.md)（ノートのコピーではなく、書き直して一文に絞る）
   - 何かを決めた・決めたい → `decide` スキルに任せる
   - **同じ形の行が増え続け、集計して使う観測**（価格の履歴・計測値・ログなど）→ ノートに書かずデータセットに溜める（`ika data`）。手順は [references/data.md](references/data.md)。そこから言えることを note / insight に書き、データセット名を本文で引用する
3. 関連プロダクトを `ika project list` の `name` から選ぶ。該当がなければ `projects: []`。未登録の新プロダクトなら `project-add` スキルを先に使う
4. ファイルを作る。CLI があれば使う（どのディレクトリからでも動く。KB のファイルを直接 Write/Edit しない）:
   ```bash
   ika new note "タイトル" --domain tech --project <name> --tags <tag>,<tag> --slug <英字> --stdin <<'EOF'
   ## まとめ
   ...本文...
   EOF
   ```
   `--slug` はファイル名になる英字（日本語だけのタイトルでは必須。内容が分かる名前にする）。`--stdin` を付けるとテンプレートの本文の代わりに標準入力が本文になる（フロントマターは引数から作られる）。既存ノートの更新は `ika kb edit <path> --old ... --new ...` か `ika kb append <path>`。ほかに `ika kb cat|ls|search|write|mv|rm`（パスは `kb/` から）。書き込みは原子的で、並行セッションが同時に変えたファイルは上書きせず失敗するので、読み直してやり直す。`mv`・`rm` は、リンク切れになる参照元を表示する（`mv --fix-links` なら自動で書き換える。`rm` は `ika kb edit` で直す）。
   作った直後に標準エラーへ「似た既存のナレッジ」が出たら、新規で足りるか確かめる。同じ話題なら既存のものに `ika kb append` / `edit` で足し、作ったファイルは `ika kb rm` で消してよい。関連するなら本文からリンクを張る。「README の『関連』に足す候補」が出ていれば、その README の「関連」に足す。何も出なければ似たものは無い（「調査」「まとめ」のような一般的な語だけのタイトルでは出ない）
   CLI が無ければ [assets/note.md](assets/note.md)・[assets/insight.md](assets/insight.md) のひな形をコピーし、[references/kb-format.md](references/kb-format.md) のパス規則で作る
5. 本文を書く（`--stdin` で渡していればここまでで済んでいる）
   - 最初の節は「まとめ」。人はここだけ読む。表 `| 項目 | 内容 |` に `結論`（判断に使える形で）・`今`・`あなたがすること`（無ければ「なし」）を各120字まで。コード・コミット・パスは「詳細」に書く
   - 既存のノートに追記したら、「まとめ」を今の結論に書き直す（古い「要点」しか無ければ「まとめ」に改める）
   - 出典URLは `source:` と本文の両方に書く。引用と自分の解釈を分ける（KB のノートの話。製品のコード・ドキュメントでは一次情報の URL だけを書き、KB を出典にしない）
   - 日付は絶対日付。未確認のことは「未確認」と書く
   - 箇条書きを重ねず表と図にする（1節5項目まで）。画像は `ika kb attach <画像> --to <パス> --alt "説明"` で添え、要点は表にも書く
   - 流れ・構成・データの形・経緯・案の比較は図にすると速く伝わる。[references/diagrams.md](references/diagrams.md) の記法（` ```seq `・` ```flow ` など）で書く。Mermaid は使わない
6. `ika kb` は書き込み後に指摘（フロントマター・リンク切れ・図の記法の誤り・「まとめ」の不足）を表示するので直す。最後に `ika check` を通す。「注意」に今書いたノート（どこからもリンクされていない）が出ていれば、insight・決定・README の「関連」からリンクを張る（CLI が無ければフロントマターを目視で確認）
7. 関連する `kb/projects/<name>/README.md` の「関連」（ビジネス／技術）や `insights/` に影響があれば追記を提案する
8. note を書いたら `ika kb orphans -p <name>` を実行する。「要整理」（3件以上）が出ていれば、[references/distill.md](references/distill.md) の手順で insight への蒸留をユーザーに提案する（押し付けず、断られたらそのまま）。続けて `ika kb stale -p <name>` を実行し、今書いたノートより前の知見が「新しいノートを取り込んでいない知見」に出ていれば、その知見の更新も同じ手順で提案する（`unrecognized subcommand` と出る古い ika では飛ばす）

## 受信箱

領域・プロダクト・タグを決める前に、まず残したいだけのときは `ika capture "メモ"`（URL でもよい。複数行は `--stdin`）で受信箱に溜められる。判断はいらない。溜まったメモの振り分けは [references/inbox.md](references/inbox.md) の手順で行う（`ika inbox ls` で読み、ノートにしたら `ika inbox rm <日付>`）。`unrecognized subcommand` と出る古い ika では使えない。

古くなったナレッジ（`ika kb triage` の【README】【知見】【根拠】）の確かめ直しは [references/review.md](references/review.md) の手順で行い、確かめた日を `ika kb review <path>` で残す。確かめずに付けない。

## しないこと

- 行として増え続ける観測を、note の表に書き足し続けない（`ika data` に入れる）
- ユーザーが言っていない判断・評価を、決定事項として書かない
- 長い記事を全文転載しない。要点と自分たちへの示唆に絞る
- 現状の設計・スキーマを note に書いて放置しない（変わっても古い内容が正しいまま残る）
