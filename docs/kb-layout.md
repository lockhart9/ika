# kb — 置き場所と振り分け

何をどこに置くか。フロントマター・ファイル名・リンクの書き方は `kb-format.md`。

## 置き場所

ナレッジのデータは ika のリポジトリには置かず、環境変数 `IKA_HOME` で指定したディレクトリに置く。
中は `kb/`（このファイルが書式を定めるノート）と `data/`（`projects.csv`・`domains.csv`）。
`kb/…`・`data/…` は `IKA_HOME` からの相対パス。作成は `ika init`、読み書きは `ika` コマンドで行う。
`IKA_HOME` は手元だけの git リポジトリで、`ika` の書き込みごとに自動コミットされる。

## 構成

ナレッジは**領域**ごとにディレクトリを分ける。領域の一覧は `data/domains.csv` が正本。

```
kb/
  business/                ビジネス・ドメイン知識
    notes/YYYY/  insights/  decisions/
  tech/                    技術
    notes/YYYY/  insights/  decisions/
  projects/<name>/README.md  プロダクト概要（ビジネスと技術の両面をまとめる。領域には属さない）
  projects/<name>/history.md README の「現状」の古い行（ika project rotate が移す）
  projects/<name>/design.md  設計書（ika new design）
  projects/<name>/specs/     要件書（機能ごと。実装したら今の形に直す）
  projects/<name>/sources/   取り込んだ資料の全文（ika import が作る。直接編集しない）
  <領域>/sources/            プロダクトに属さない外部の資料の全文（市場レポートなど）
```

### どちらの領域に置くか

「そのナレッジを何の判断に使うか」で決める。

| 領域 | 置くもの | 例 |
|---|---|---|
| `business` | 何を作るか・誰に届けるか・どう稼ぐか。市場・顧客・業界の制度や慣習・競合・価格・集客・法務 | 競合の料金体系、ユーザーインタビュー、業界の規制・制度の要件、集客経路ごとの傾向 |
| `tech` | どう作るか・どう動かすか。設計・実装・インフラ・ツール・運用・技術的なコスト・セキュリティ | フレームワークの移行手順、データベースの設計パターン、認証の実装メモ、インフラ費用の内訳 |

両方にまたがるもの（例: インフラ費用が価格設定に効く）は、主に使う側に置き、もう一方の関連ノートから相対リンクを張る。
領域を足すときは `ika domain add <name> --summary "..."`（`data/domains.csv` に1行足され、`kb/<name>/` ができる）。

## どこに書くか

| 書くこと | 置き場所 |
|---|---|
| 起きたこと・調べたこと（その時点のログ） | note |
| **今の状態**（設計・仕様・スキーマ・ドメインモデル。変わると古くなる） | `projects/<name>/README.md`、またはその下の資料。更新して育てる |
| 複数のノートから言える一般化された知見 | insight。ノートのコピーではなく、AI が書き直して一文に絞り、根拠のノートへリンクする |
| 決めたこと | decision |
| 外部のドキュメントそのもの | source（`ika import`）。全文は写しとして置き、判断に使う要点は上のどれかに書き起こす |
| これから作るもの・作ったものの要件 | spec（`ika new spec "タイトル" --project <name> --slug <英字>`）。方式の選択など判断が要る点は decision にして要件書からリンクする |

まだ領域もプロダクトも決められないメモは、`ika capture` で `IKA_HOME/inbox/YYYY-MM-DD.md`（`kb/` の外。フロントマターなし）に溜めておき、後でノートに振り分ける。

ノートは溜めてよいが、溜まったら `ika kb orphans` で、どの insight・decision・プロダクトの資料（README を除く）からもリンクされていないノートを確認し、insight に蒸留する。README の「関連」は索引なので、整理済みとは数えない。

## プロダクトの追加

```bash
ika project add <name> --path <リポジトリのパス> --summary "一行説明"
```

`data/projects.csv` に行が足され、`projects/<name>/README.md` がテンプレートから作られる。
