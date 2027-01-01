# 画面から呼ぶ操作の棚卸し（#75）

調査基点は `60c0f3c`。特に問題だったのは，原稿の書出し，Quarto の登録，引用リストの編集，保存ビューの適用である。画面のイベント処理の中で，どの版を承認したかを判断し，保存を確定し，保存後の失敗を解釈していた。別のクライアントから同じ操作を使う場合に，この手順を再実装する必要があった。

現在の入口は [reference-runtime の操作](../../../crates/reference-runtime/src/services/operations.rs)にある。ライブラリのパス，要求，確認対象を受け取り，次に必要な選択，未確定の失敗，確定した結果を返す。処理を実行するためにウィンドウや GPUI のイベントループを用意する必要はない。依存方向の全体は[設計](../../architecture-ja.md)，以前の調査との対応は[サービスの責務と回帰確認](../plans/service-boundaries-ja.md)を参照する。

## 調査範囲

基点の `crates/scrinium-bib/src/ui` と `widgets` の全 269 ファイルを列挙し，Rust ソース 206 ファイル，60,002 行を対象にした。テストとデバッグ用の処理を含む。次の表では，同名の `.rs` とサブディレクトリを合わせて数えた。件数は基点の値，処理の分担は変更後を示す。

| 対象 | ファイル数 | 操作の実行先と画面の役割 |
| --- | ---: | --- |
| `styles`，`style_smoke`，`style_clipboard` | 55 | `operations::formatting` と `styles` が書式解決，比較，書出しを担う。画面は見本の選択，表示，クリップボードへの転送を担う |
| `word_panel` | 25 | `operations::documents` が再読込，原稿の出力，引用先の解決を担う。画面はページ描画要求，スクロール，監視の開始と停止を担う |
| `projects` | 10 | `operations::projects`，`repair`，`record` が登録，差分，検査，修復，提出記録を担う。画面は候補を選ばせ，差分を表示し，承認を伝える |
| `research` | 29 | `research/data.rs` は選択範囲と結果の表示を扱う。研究プロジェクトの更新は `services::research`，探索や全文抽出はジョブへ渡す |
| `files`，`viewer`，`backups`，`duplicates` | 13 | 添付操作，監査，復元，重複処理は `operations::files`，`services::backups`，`operations::duplicates` に渡す。画面にアイドル監視，PDF 表示領域，利用者の確認を残す |
| `imports` | 5 | 取込要求を `submit` に渡す。名前付き取込設定の検証と保存は `operations::presets` が担う。画面はプレビュー，選択，進捗を扱う |
| `view`，`table`，`sort`，`classification`，`inspector`，`metadata_editor`，`naming`，`unsaved` | 31 | `operations::query` とライブラリのワーカーが検索や文献変更を処理する。画面は入力中の値，選択，列の表示，未保存時の確認を扱う |
| `settings`，`editor_settings`，`preferences`，`layout`，`saved_views`，`libraries` | 18 | 共有設定は `config`，ビューの保存と適用は `operations::presets`，ライブラリの操作は `operations::libraries` を呼ぶ。画面は入力部品とペインを管理する |
| `commands`，`dock`，`licenses`，`feedback`，`localization`，`window`，`mod` | 14 | 入力の配送，画面の生成，フォーカス，言語の適用，通知，ワーカーのイベントを表示に反映する処理を担う |
| `widgets` | 6 | 開閉，表示先，フォント，テーマ，ファイル選択などの共通部品。ライブラリの変更手順を持たない |

調査時は `background_spawn` 72 箇所（44 ファイル），`background_executor` 18 箇所（16 ファイル），`config::update_library` 28 箇所（11 ファイル），`Catalog::open(` 23 箇所（14 ファイル）を手がかりに，呼出し前後の判定と副作用まで確認した。文字列の出現数にはテストやタイマーも含まれる。依存違反の件数には使えない。基点を再確認する例を示す。

```sh
git ls-tree -r --name-only 60c0f3c -- crates/scrinium-bib/src/ui crates/scrinium-bib/src/widgets
git grep -n -F background_spawn 60c0f3c -- 'crates/scrinium-bib/src/ui/*.rs' 'crates/scrinium-bib/src/widgets/*.rs'
```

## 画面にあった判断をどこで検証するか

左列のパスは基点の `ui/` からの相対パス。右列のリンクは現在の実装を指す。各操作で，呼出し側が次の操作を誤って選びやすい箇所を重点的に検査する。

| 以前の実装箇所 | 現在の入口と検証事項 |
| --- | --- |
| `word_panel.rs` の再読込，`word_panel/exercise.rs` | [documents](../../../crates/reference-runtime/src/services/operations/documents.rs) の `Refresh::run` で変更なしと失敗を区別する。一時的な失敗時だけ 200 ms 待ち，1 回再試行する。時計と取消通知を注入できる |
| `word_panel/export.rs`，`word_panel/state.rs`，`word_panel/details.rs` | `Reviewed::publish` は出力先，拡張子，元原稿の版を照合し，新しいファイルを作る。出力済みのパス，描画記録の検証結果，メタデータ検査の結果を分けて返す。`Selection` は表示対象の文献と添付を解決する |
| `projects/dialog.rs`，`projects/dialog/impact.rs` | [projects](../../../crates/reference-runtime/src/services/operations/projects.rs) の `Registration::run` は QMD・YAML から見つけた候補を返す。候補発見時点で採用しない。`change_syntax` は承認した原稿のパス，変更前後の構文と内容を再照合する |
| `projects/check.rs`，`projects/panel.rs` | `projects::check` が章の選択と検査後の版照合を行う。`registered_citation` は現在のプロジェクトに登録済みのキーを確認する。`Action::run` は保存後の修復再検査の結果を保存結果に添えて返す |
| `styles.rs`，`styles/detail.rs`，`styles/launcher.rs`，`styles/preflight.rs`，`styles/recommend.rs`，`styles/editing.rs`，`style_smoke.rs` | [formatting](../../../crates/reference-runtime/src/services/operations/formatting.rs) の `load`，`Choice`，`Request::run` が対象を取得し，書式と見本を解決する。比較先の失敗で主結果を破棄しない。投稿前検査，推薦，個人用 CSL の比較，見本の一括検査も同じモジュールから呼べる |
| `styles/writing/dialog.rs`，`guard.rs`，`transfer.rs` | [formatting::paper](../../../crates/reference-runtime/src/services/operations/formatting/paper.rs) が引用リストの版，所属文献，書式を照合し，保存，転送前の比較，転送を行う。名前だけで同じリストと判断しない |
| `styles/quarto.rs`，`styles/updates/panel.rs` | [formatting::quarto](../../../crates/reference-runtime/src/services/operations/formatting/quarto.rs) の `Bibliography` が対象文献と書出し内容を一緒に保持する。重複 ID の版が異なれば中止する。出力後に自動更新の登録だけ失敗した場合は `Published::TrackingFailed` を返す。`Command::run` も更新結果と直後の一覧取得を分けて返す |
| `backups.rs` のアイドル時の判定 | [backups::schedule](../../../crates/reference-runtime/src/services/backups/schedule.rs) の `Schedule::poll` が入力時刻，実行中の操作，設定から要求を作る。`Request::run` の完了を `Schedule::finish` に渡すと，次の試行時刻と通知の要否が決まる。最初の再試行は 60 秒後，その後は最長 30 分まで待ち時間を倍にする |
| `imports/presets.rs`，`imports/changes.rs`，`imports/profiles.rs`，`view/advanced/saved.rs`，`saved_views.rs` | [presets](../../../crates/reference-runtime/src/services/operations/presets.rs) の `PROFILES`，`SEARCHES`，`VIEWS` から各ライブラリの定義を読む。`Snapshot::edit` は検証，競合検出，保存を行う。`Snapshot::open` は保存ビューの識別子と値を再照合し，最新のペイン幅や分類順を維持して列だけを復元する |

## 画面に残る処理と再利用時の注意

- `styles/updates/events.rs` は[自動更新](../../../crates/reference-runtime/src/services/operations/updates.rs)の開始と通知を扱う。購読，集約，終了時の処理は v0.13.4 相当でサービスに移した。`backups.rs` は入力の有無を観測し，`word_panel/watch.rs` は表示中の原稿の監視を管理する。GUI を起動しないクライアントでも，書誌の更新は `AutoRefresh` で購読できる。入力の有無や原稿の監視は利用するクライアントが決める。
- `layout.rs`，`layout/label_order.rs`，`editor_settings.rs` はペイン幅，サイドバーの表示順，編集欄の設定を `config` 経由で保存する。`word_panel/pages/history.rs` は読書位置と倍率を端末に保存し，`widgets/dismiss.rs` は性能計測用の記録を出す。画面固有のファイル入出力は残っている。本文や書誌の出力とは別に扱う。
- 一部の操作は失敗理由を翻訳用の固定キーで返す。呼出し側は翻訳した表示文言で承認や再試行を判断しない。新しい分岐を追加するときは，`Decision`，`Update`，`Published` のように結果の型で区別する。
- [原稿](../../../crates/reference-runtime/src/services/operations/documents/tests.rs)，[登録と承認](../../../crates/reference-runtime/src/services/operations/projects/tests.rs)，[書誌の出力](../../../crates/reference-runtime/src/services/operations/formatting/quarto_tests.rs)，[名前付き設定](../../../crates/reference-runtime/src/services/operations/presets/tests.rs)の試験では，画面を作らず，入力の差替えや別クライアントからの変更を再現する。IME 入力中の操作抑止，表示先を閉じた後の挙動，クリップボードの内容は画面側で確認する。
