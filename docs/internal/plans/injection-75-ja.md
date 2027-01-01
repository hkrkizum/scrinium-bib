# サービスが使う依存先と差し替え方法

文献を登録する規則は，登録だけを実装したメモリ上の保存先で試せる。一方，バックアップの復元では，保存物が途中で整理されないことまで確かめる必要がある。**復元前の保護に失敗したら復元を始めない**という手順は関数を渡して試し，ロックやファイルの所有権は実物で検査する。この違いに沿って，どこで実装を選ぶかを整理した。

## 呼び出し元から渡せる処理

| 操作 | 受け渡すもの | 実物を使わずに検査できること |
| --- | --- | --- |
| [文献操作](../../../crates/reference-services/src/catalog.rs) | `Library<S>`，発行処理，削除前の保護，エラーの分類 | 登録には `ReferenceRegistration`，編集には `ReferenceEditor` だけを要求する。コマンド全体を扱う `execute` は一覧や分類の契約も使う |
| [添付](../../../crates/reference-services/src/attachments.rs) | 添付の読取，閲覧設定の取得，追加，取消と競合の判定 | 閲覧できる PDF がないときは設定を取りに行かない。複数件の途中で止まったら確定件数を返す |
| [研究プロジェクト](../../../crates/reference-services/src/research.rs) | 読取，研究記録，セル編集セッション，モデルの版の照合 | 選択範囲，候補読取の上限，保存確定後の再読込失敗 |
| [復元前の保護](../../../crates/reference-services/src/protection.rs) | 準備処理が返すロック等の保持対象と，その間に行う操作 | 準備に失敗したら操作を呼ばない。成功時は操作が終わるまで保持する |
| [承認](../../../crates/reference-services/src/review.rs) | 対象との一致判定，再検証，確認案の作成，確定処理 | 別の操作への承認を流用しない。確認を返した時点で書き込まない |
| [選択の再照合と出力](../../../crates/reference-services/src/publication.rs) | 文献の読取，直前の確認，保存，追跡先の登録 | 同じ ID で内容が異なる文献を混ぜない。保存後に追跡登録が失敗しても保存を繰り返さない |
| [推論](../../../crates/reference-inference/src/session.rs) | モデル，停止フラグ，`Transport` を返す関数 | 検証前に起動しない。異なるエンジンの応答や異常なベクトルを拒否し，失敗した通信路を再利用しない |

[公開 API の試験](../../../crates/reference-services/tests/public.rs)は別クレートの利用者と同じ入口を使う。共通手順に渡す契約は[アプリケーション](../../../crates/reference-application/src/lib.rs)にある。登録・読取・編集に加え，検索は `ReferenceSearch`，一覧は `ListStore`，索引保守は `IndexMaintenance`，分類とごみ箱は `LabelStore` と `TrashStore` が受け持つ。研究には `ResearchStore`，`ResearchSnapshotReader`，`ReviewStore`，`WorksheetStore`，`AppraisalStore` がある。

### 取込とバックアップ

[取込の契約](../../../crates/reference-application/src/transfer/input.rs)は，形式と解析関数の組を `Parser` として受け取る。同じ解析方法を事前確認と反映に使う。[照合](../../../crates/reference-application/src/transfer/matching.rs)と[重複候補の判断](../../../crates/reference-application/src/duplicates.rs)は，SQLite で候補を集める処理から独立した。取込の各行で許す操作は[共通の規則](../../../crates/reference-domain/src/transfer.rs)で確かめる。

[バックアップの保持規則](../../../crates/reference-domain/src/retention.rs)には，検証済みの各世代が属する日，週，月と保存数を渡す。現在時刻を読む処理と，UTC の暦に変換する処理は実行時のサービスに残る。日時を判定できない世代があれば削除を見送る。

### 原稿とプロジェクト

[登録操作](../../../crates/reference-runtime/src/services/operations/projects.rs)が，新規作成，既存書誌の採用，原稿の登録を振り分ける。候補の選択や影響の確認が必要なときは，確定せずに画面へ返す。[原稿の更新](../../../crates/reference-runtime/src/services/operations/documents.rs)には待機処理と取消判定を渡す。ファイルの置換中など一時的な失敗に限り，200 ミリ秒待って 1 回だけ読み直す。[整形](../../../crates/reference-runtime/src/services/operations/formatting.rs)は選択の読取やスタイルの適用を引き受ける。

## 実行環境の選択

[実行時のサービス](../../../crates/reference-runtime/src/services)が，保存先，設定，HTTP 通信，描画や推論のプロセスを組み合わせる。

### 文献とスタイルを取得する

文献の取得では，`Lookup::preview` に取得関数を渡す。指定された識別子に対応する 1 件の応答だけを取込候補にする。スタイルの `refresh_with` と `stage_with` は取得処理を受け取り，後者では期限切れの判定も渡す。本番用の取得処理に残す制限は，HTTPS，許可された接続先，リダイレクトの禁止，応答サイズと待ち時間。

### 子プロセスを選ぶ

[WorkerProgram](../../../crates/reference-runtime/src/services/child.rs) の既定値は自分自身を起動する。各ワーカーの起動引数を処理しないホストでは，信頼した実行ファイルの絶対パスを `from_path` に渡す。パスの検査だけで配布元の信頼性は判定できない。原稿やモデルの設定から実行ファイルを選ばせない。

推論では，`semantic::Inference::new` にライブラリと実行ファイルの指定を渡し，試行，索引の作成，検索で共有する。待機中のワーカーの再利用にもこの指定を照合する。Python 版は引き続き `SCRINIUM_EMBEDDING_PYTHON` または `PATH` から選び，組み込みのスクリプトを実行する。

PDF には `renderer::Process::with_program`，原稿には `word_pages::Book::with_program` を使う。PDF の要求と応答の検査はメモリ上の読み書きでも試せる。実際に応答しないプロセスを終了して回収する検査は別に残した。

[v0.13.2 以降の使い方](../../architecture-ja.md#画面を持たないクライアントが指定するもの)では，手動の処理だけでなく，保存確定後の自動索引，原稿のページ表示，PDF 出力にも実行先を伝える。別のデコーダーを使う場合は `Indexing::with_decoder` に渡す。ライブラリ単位で同じ設定を共有するときはその値を複製し，別の呼出元で取消を分離するときは新しい `Indexing::new` を用意する。

## 変更前の調査

基点は `60c0f3c`。当時の `crates/scrinium-bib/src/services/` にあった Rust ファイル 93 件のうち，テスト専用の 11 件を除く 82 件を対象とした。`mod.rs` は 15 モジュールを公開し，ネイティブ推論を `semantic/native` に渡していた。以下は当時の相対名で，拡張子と共通の親ディレクトリを省略した。テスト用の設定や試験データだけに現れる依存先は含めていない。

パスを渡せても，呼び出し先が内部で SQLite を開く場合は，保存実装を差し替えられない。表の中央は既に値や関数で分離できていた範囲，右列は実行時の依存先を示す。別のサービスを経由したものも記した。

### ライブラリと取込

| モジュール | 渡せる処理・独立した判定 | 実行時の依存先 |
| --- | --- | --- |
| `worker`，`worker/queue` | 発行，削除前の保護，接続の開始，検索中断。キューが読取要求を集約 | 接続関数の戻り値は `SqliteStore`。専用スレッド，通知先，削除後の未処理件数 |
| `committed` | 変更の種類と確定済み ID | `config::changes` と `renderer::schedule_index` に直接通知 |
| `batch`，`batch/identity`，`batch/views` | 検索元とフィルターの対応，対象 ID の比較 | 設定の読取と再登録，SQLite の一覧と選択，保存側の詳細検索式 |
| `snapshot`，`papers`，`samples` | 選択の重複と版の比較，引用位置，書誌の指紋，合成文献 | 版と掲載候補の再読取は SQLite。原稿の識別値は OS の乱数。`samples` は外部入力なし |
| `imports`，`imports/preview` | 行別の選択，承認可否，取消，進捗と確定後の通知 | 設定と事前保護，保存側の取込計画，反映と再開 |
| `imports/lookup` | URL の構築，応答と識別子の照合。`preview` は取得関数を受け取る | 標準の取得は reqwest で Crossref または PubMed に接続。検証後に保存側で候補を作る |
| `backups`，`backups/history`，`backups/rotation` | 台帳の場所，世代計算用の時刻，検証関数。日・週・月別の保持判定 | SQLite，設定ディレクトリ，台帳とロック。現在時刻は UTC。取込と復元の実行数をプロセス内で共有 |

### 操作別のサービス

| `operations` とその配下 | 渡せる処理・独立した判定 | 実行時の依存先 |
| --- | --- | --- |
| `operations`，`duplicates` | 更新対象の判定，統合や取消による影響の集計 | 追跡先の台帳，SQLite の候補と統合処理，設定と事前保護 |
| `files`，`files/plan` | 優先 PDF の規則，修復の承認内容，実行直前の差分 | 添付情報の取得，監査と保存，閲覧設定。復元先の実体，空き容量，バックアップの検証 |
| `libraries`，`query` | 自動選択条件，検索語の組立て，入力行の検査 | DB の作成・移動・索引確認，一時ファイルへの書出し。詳細検索の構文解析は保存側 |
| `journals`，`journals/data`，`journals/storage` | 辞書の規則と照合。`apply_at` に場所を指定できる | 既定の設定ディレクトリ，辞書の読書き，ロックと置換 |
| `record`，`record/evidence`，`record/listing`，`record/portable`，`record/receipts` | 提出記録の比較と候補の選択，確定時の検査 | プロジェクト，文献，スタイル，原稿，記録ファイル，UTC の保存日時とビルド時の版番号 |
| `sources`，`repair` | 原稿の参照先と入力版の比較，検査する対象 | 設定，文献の再読取，原稿の更新日時と長さ，実体パスとプロジェクトの照合 |
| `styles`，`styles/model`，`styles/manuscript` | 引用位置，並べ替え，試し整形，スタイルの選択 | CSL カタログ，既定値と履歴，選択した文献の再照合 |
| `styles/feed` | 許可 URL，読取上限，`Repository::stage` への取得関数 | reqwest，Zotero の公開配布先，設定下のキャッシュ，経過時間 |

### 執筆と描画

| モジュール | 渡せる処理・独立した判定 | 実行時の依存先 |
| --- | --- | --- |
| `publishing`，`publishing/destination` | 変更の影響，保存直前の検査，`Registry::at` の台帳位置 | SQLite の出力元 ID，台帳，排他制御，内容の照合，ファイルの置換と復旧 |
| `publishing/projects`，配下の `lifecycle`，`manage`，`filter` | 名前と出力条件，発行時の処理 | プロジェクトの台帳，設定，SQLite，CSL，Quarto 用フィルター，出力先の実体 |
| 同じく `references`，`repair`，`seed`，`word` | 公開 ID の対応，修復案と確認内容の比較 | 文献と識別情報の再読取，既存書誌の採用，原稿の検査と登録 |
| `word_documents`，`word_documents/drafts`，`word_documents/reading` | 引用の解決，表示用の文章，`with_publish_guard` で渡す確定直前の検証 | DOCX・ODT の読取と別名出力，CSL，PDF 用の描画サービス |
| `word_pages`，配下の `engine`，`stream`，`map`，`map/fonts`，`map/wire` | 通信ストリーム，フォントの有無，寸法と座標の検査 | 自身の実行ファイル，起動引数，標準入出力，処理期限，WordCraft とシステムフォント |
| `renderer`，`renderer/queue` | 入力バイト列，ページ取得関数，画素の確保，取消，読取キュー | PDF ファイル，自身の実行ファイル，パイプ，監視スレッドと処理期限，Hayro |

### 研究と推論

| モジュール | 渡せる処理・独立した判定 | 実行時の依存先 |
| --- | --- | --- |
| `research`，`research/commands`，`research/analysis` | 対象の版，分析の取消，`scoped` で渡す処理 | SQLite の接続とファイル識別，研究の版，モデル選択と優先度 |
| `research/catalog`，`research/pages`，`research/notes`，`research/samples` | 抜粋と位置決定，スナップショット内の注記検索 | 文献と根拠の再読取，PDF の実体と版。`samples` は開発・試験用 DB を作る |
| `research/finding`，`research/models` | 検索履歴用の日付，PDF デコーダー，進捗，取消，保守の予約関数 | 対象集合の再読取，索引，モデルの設定・試行・保守 |
| `semantic`，配下の `atlas`，`corpus`，`literal`，`pdf`，`terms` | 順位付け，断片化，検索時の PDF 更新，推論器の取得と進捗 | SQLite の文献とページ，PDF 本文の検証，語彙とベクトルのキャッシュ |
| 同じく `index`，`jobs`，`overview`，`error` | `Encoder` と取得関数，選択世代の比較，更新の集約，失敗の分類 | SQLite の更新記録と索引，空き容量，CPU 数，経過時間，共有キューとスレッド |
| 同じく `model`，`engine`，`pool` | 設定制約，ベクトル検査，再利用期限の判定 | ファイルの有無と更新日時，ライブラリの識別情報，Python の探索，自身の実行ファイル，子プロセスと共有の待機枠 |
| 同じく `native`，`candle`，`rten` | 入出力ストリーム，重みのバイト列，バッチと出力の検査 | モデルとトークナイザーの読取，固定の推論エンジン，Linux のメモリ使用記録 |

## 実環境で引き続き確認すること


設定の保存先は既定で OS の設定ディレクトリに従い，絶対パスの `SCRINIUM_CONFIG_DIR` で変更できる。複数の設定ファイルにまたがる更新と復旧，保存記録の排他制御，出力先の差替えは一時ディレクトリで試す。

SQLite でのデータの照合と更新を同じトランザクションに保つ。別接続との競合，添付の差替え，取込の中断と再開では，保存前に比較した対象が保存時も一致することを確認する。

変更通知，索引の作業キュー，推論器の待機枠はプロセス内で共有する。別々の呼出元から同時に操作する場合も，取消や終了で無関係な処理を失わないかを検査する。

実モデルを指定しない試験は推論の応答契約までを保証する。配布用実行ファイルと実際の重みの組合せは `mise run library:verify-model` で確認する。[性能試験](performance-qa-ja.md)は検索と索引を Q03・Q04，世代整理とワーカーの停止を S02・S03 で扱う。
