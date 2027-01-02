# v0.13.2 の独立再レビュー

[対象の main](https://github.com/hkrkizum/scrinium-bib/commit/07146feadb590bc97600fe979dd72c7530f37b16453c8e276d8ec4fdce4e169b) · [対象の Build](https://github.com/hkrkizum/scrinium-bib/actions/runs/53222389939) · [カバレッジとプロパティテストの試行結果](../research/coverage-properties-82-ja.md)

**次の修正で優先するのは，承認した対象と変更する対象を一致させること**。文献の完全削除，PDF の再リンク，書誌の更新で，別の対象への変更が成立した。次に，利用者に見える取込の判定差と未登録の引用キーを直す。Cargo のワークスペース構成とドメインへの依存方向は維持できる。

## 修正後の確認

以下の再現手順はレビュー時の記録。現行の契約を確認する際は次の回帰試験と[ドメイン規則ごとの試験設計](../research/domain-properties-83-ja.md)を使う。

| 対象 | 変更後の契約と検査箇所 |
|---|---|
| P1 ごみ箱 | 開いたセッションが発行した確認情報と現在のファイルを照合し，重複・旧版・別ライブラリの確認が混じる操作はバックアップ開始前に退け，書込み時にも照合する。[実 DB の削除・復元](../../../crates/reference-storage/tests/trash.rs)，[ワーカー](../../../crates/reference-runtime/src/services/worker/tests.rs) |
| P1 PDF | 選択した文献・添付行・ファイル・画面の確認を結び付ける。後から選び直した場合は直前の承認を無効にする。[選択から適用まで](../../../crates/reference-runtime/src/services/operations/files/tests.rs)，[移動後の再選択](../../../crates/reference-storage/tests/backup_v2.rs) |
| P1 書誌の出力先 | 承認の内部状態を非公開にし，所有元・版・出力内容を確認する。[別プロジェクトへの転用](../../../crates/reference-runtime/src/services/publishing/projects/tests.rs) |
| P2 RIS | 履歴のない複数候補は登録順にかかわらず曖昧とする。[順列](../../../crates/reference-application/tests/matching.rs)，[実際の取込](../../../crates/reference-storage/tests/transfer_recheck.rs) |
| P2 Quarto | コピーできるキーをプロジェクト内の有効なキーと承認済みの既存書誌のキーに制限する。[既存書誌](../../../crates/reference-runtime/src/services/publishing/projects/tests/seed.rs) |
| P2 編集 | 不正なラベル変更は保存前に拒否し，ラベルを変えない編集は維持する。[公開 API](../../../crates/reference-services/tests/public.rs) |
| P2 検索 | 小文字化後の正規化を安定させ，旧版の派生索引を再構築する。[索引の移行](../../../crates/reference-storage/tests/persistent_index.rs) |
| P2 表示設定 | 表示の変更では全出力を再検査しない。連続した幅変更は保留中の最新値を残し，保存ビューの適用，移動，切替前に書込みを待つ。[通知と保存順](../../../crates/reference-runtime/src/config/tests.rs) |

### 画面と実行環境

- 画面が担うのは表示，入力，ファイル選択，ウィンドウの状態。取込の照合・承認と通知判定は [Runtime の取込レビュー](../../../crates/reference-runtime/src/services/imports/review.rs) を単体で呼び出せる。
- [原稿の表示位置](../../../crates/reference-runtime/src/services/operations/documents/history.rs)と[PDF の要求処理](../../../crates/reference-runtime/src/services/renderer/reader.rs)を Runtime に移した。原稿出力を承認した後に表示元がなくなる場合，アプリケーションが完了と警告を受け取る。確認前にウィンドウを閉じた場合は書き込まない。警告とエラーは自動読込で消えないようにメイン画面にも通知する。
- [確定後の通知](../../../crates/reference-runtime/src/services/worker/delivery.rs)は受付キューから分離した。受信側を閉じても書込みを完了し，不要な検索は中止する。添付の読戻しはコミット前に行い，確定後の読込失敗で索引通知を失わないようにした。

## 根拠と限界

対象時点の追跡ファイルは 1,407 件，Rust は 764 ファイル。3つの独立したサブエージェントが，画面・サービス・依存性，保存・取込・復旧，QA・配布を別々に点検した。指摘を集約し，対象版の Rust コードに対して隔離した検証を実施した。前回の [R01〜R14](../plans/merge-fixes-80-ja.md) は修正済みの経路と隣接する経路を区別した。

- 以下の「再現」は一時ディレクトリ，合成データ，実際の SQLite または Rust の公開関数を使った結果。画面を操作して別ライブラリを誤って更新できたことを示すものではない。通常操作からの到達条件は別に記した。
- 確認用の失敗ケースは作業ツリー外で実行した。製品の保存形式，取込規則，公開 API は変更していない。修正時は最初に該当ケースを常設の失敗テストにする。
- 優先度 P1 は誤更新・消失の防止を次のリリースで優先するもの，P2 は再現した不整合や機能単位で対処するもの。

## 再現した問題

### P1　A のごみ箱の確認情報で B の文献と管理 PDF を完全削除できる

[TrashEntry](../../../crates/reference-domain/src/lib.rs) はライブラリ内の文献番号とごみ箱番号の組。[カタログ](../../../crates/reference-services/src/catalog.rs) はその組を渡し，[保存処理](../../../crates/reference-storage/src/trash.rs) は両方が一致すると文献を削除する。[Worker](../../../crates/reference-runtime/src/services/worker.rs) は書誌出力の依頼にセッションを照合するが，削除命令には発行元がない。

1. 独立した A と B で異なる最初の文献を登録し，B に管理 PDF を添付する。両方の文献をごみ箱に移す。
2. A の実際のごみ箱行から得た組を B の `delete_permanently` に渡す。両者とも番号は (1, 1)。B の文献数は 0 になり，管理 PDF も消えた。
3. 別試験で B の `Worker::start` に同じ番号の `DeletePermanently` を送った。削除前のフックを成功とすると成功イベントが返り，PDF も消えた。自動バックアップの復元可否はこの試験の対象外。

**対策と合格条件**　取得時のライブラリと開いたセッションを特定できる確認情報をサービスが発行する。完全削除と復元では，別セッション，ファイル差替え，復元後の再廃棄，混在する一括指定を変更前に拒否する。トランザクション内の行照合も残す。失敗時は文献，添付，キー，索引，後処理キューがすべて不変であること。通常画面では現在の選択を送っており，別ライブラリへの流用は API での再現。

### P1　別ライブラリで PDF 再リンクの確認が通る

[再リンクの確認](../../../crates/reference-storage/src/attachments/relink.rs) と [ファイル操作](../../../crates/reference-runtime/src/services/operations/files.rs) は行と PDF の内容を確認する。異なる文献でも同じ番号・役割・名前で同一の外部 PDF にリンクすると行が一致する。

別の PDF を選び，A の `Action::Relink` で取得した確認情報を B の `Action::Replace` に渡した。保存 API とサービス API の双方で B のリンクが変わった。画面では確認中に同じパスの DB が入れ替わる条件を別途試す必要がある。

**対策と合格条件**　[重複統合](../../../crates/reference-runtime/src/services/operations/duplicates.rs) の所有元検査を参考に，選択，ファイル選択，確認，適用を通してセッション・対象ファイル・文献の同一性を検査する。コピーした DB でも混同しないこと。添付削除，更新，旧版保存についても同じ契約を検査する。

### P1　更新見本の対象を変更すると別の校正中の書誌に書き込める

[Review](../../../crates/reference-runtime/src/services/publishing/projects/manage.rs) は変更前のプロジェクトを公開フィールドに保持している。空の CSL JSON プロジェクト A と B を作り，B を校正中にする。A で1件追加する見本を取得し，呼出側で `review.before` を B に代えて [Action::Write](../../../crates/reference-runtime/src/services/operations/projects.rs) を実行した。出力予定のキーとバイト列が同じため受理され，B のファイルが変わった。呼出側が確認情報を書き換えた試験であり，GUI が実際に書き換えているという証拠はない。

**対策と合格条件**　確認情報を外部から変更できない型にする。表示用には読み取り用の参照を返し，適用時には所有ライブラリ，プロジェクト，出力先，版，出力内容を照合する。空の書誌同士，同じ内容の書誌同士，移動後も試す。

### P2　同じ RIS と候補集合でも登録順で選択肢が変わる

[照合処理](../../../crates/reference-application/src/transfer/matching.rs) は複数一致を解決する前に最初の候補がごみ箱内かを判定する。[検索 SQL](../../../crates/reference-storage/src/transfer/matching.rs) はこの先頭に業務上の優先順位を与えていない。

同名・同年の文献を異なるキーで2件登録し，片方をごみ箱へ移す。履歴のない RIS に同じタイトルと年を指定して `transfer::preview` を実行した。ごみ箱の文献を先に登録した場合は `Trashed` でスキップだけ，逆順では `Ambiguous` で別件登録も選べた。[利用可能な選択肢](../../../crates/reference-domain/src/transfer.rs)が変わるため，取込プレビューにも関係する。

**対策と合格条件**　履歴がない複数一致は，ごみ箱にある単独候補と区別して候補集合全体から判定する。候補を並べ替えても状態，確認済みフラグ，許される操作が等しいこと。確定した取込履歴や統合元からの照合は別規則として維持する。

### P2　未登録の Quarto 引用をコピーできる API

[registered_citation](../../../crates/reference-runtime/src/services/operations/projects.rs) に空の CSL JSON プロジェクトと `Ghost` を渡すと，書誌は空のまま `Ok("[@Ghost]")` が返る。[verify_registered](../../../crates/reference-runtime/src/services/publishing/projects/word.rs) の所属確認は原稿ファイルの場合だけ行われる。GUI は通常，表示された候補を渡す。

**対策と合格条件**　現在の管理キーと取込時に承認済みの既存キーを含む集合で照合する。未登録，除去済み，別プロジェクトのキーを拒否し，既存書誌由来の有効なキーと読みやすいラベル付きの引用は維持する。

### P2　編集時のラベル検査が保存実装に依存する

[登録処理](../../../crates/reference-application/src/naming.rs) と GUI はドメインの `valid_citation_label` を使う。[編集処理](../../../crates/reference-application/src/library.rs) はタイトルだけを事前に検査する。改行入りのラベルを渡すと，更新を許すメモリ実装では成功し，[SQLite](../../../crates/reference-storage/src/records.rs) では保存エラーになった。

**対策と合格条件**　ラベル変更時に共通規則を呼び，入力エラーとして返す。不正な変更でリポジトリの呼出回数は 0。従来のラベルを変更しない編集は別途確認する。

### P2　Unicode の正規化を繰り返すと比較キーが変わる

[正規化](../../../crates/reference-application/src/identifiers.rs) は NFKC の後に小文字化する。例えば大文字の J と U+030C の組は，1回目が小文字の j と結合記号，2回目が単一文字の ǰ になる。2,912 通り中6件で再現した。同年のタイトル比較や検索で同じ表記を取りこぼす可能性がある。

**対策と合格条件**　小文字化後の再合成を検討し，保存原文と先頭ゼロを維持する。[派生索引の版](../../../crates/reference-storage/src/index.rs)と再構築試験もセットで変更する。詳細は[生成試験](../research/coverage-properties-82-ja.md)に記録した。

### P2　カラムやペインの表示変更が全出力の再確認を通知する

[画面の保存](../../../crates/scrinium-bib/src/ui/layout.rs) から [update_library](../../../crates/reference-runtime/src/config/mod.rs) を呼ぶ。リストの左幅を 1 だけ増やすと，`changes::subscribe` で受け取った `Batch.all` が true になった。[自動更新](../../../crates/reference-runtime/src/services/publishing.rs) は全リンクを再判定する。全書誌が再出力されたことや体感できる遅延までは確認していない。

**対策と合格条件**　表示だけの保存と書誌に影響する変更を区別し，表示変更だけなら書誌の再確認は 0 回。幅の連続変更は最終値を確実に残す。TOML 全体の直列化と同期書込みも画面スレッドの外で順序を保って行う。

## 構造と責務

| 境界 | 判定と次の変更 |
|---|---|
| Cargo と依存方向 | ルートの製品・CLI・QA 15 パッケージと独立比較実験3件は維持する。通常依存で reference-services は reference-application と reference-domain，reference-application は reference-domain を参照する。SQLite と GPUI はこの経路に入らない。CLI は SQLite の構築に直接依存する。 |
| ドメインとサービス | 参照先の同一性と承認範囲を型とドメイン規則で表現し，サービスが操作の順序を保証する。SQLite は制約，現在値の再確認，原子的な反映を担当する。公開されている `files::run_configured` は確定通知を通らないので，通常呼出側には `execute` 系だけを公開する。 |
| 画面と実行環境 | [原稿位置の保存](https://github.com/hkrkizum/scrinium-bib/blob/07146feadb590bc97600fe979dd72c7530f37b16453c8e276d8ec4fdce4e169b/crates/scrinium-bib/src/ui/word_panel/pages/history.rs) は画面がハッシュ化，JSON 化，ファイル操作を担う。画面には位置と倍率の取得を残し，保存先・復旧は runtime に寄せる。[原稿出力](../../../crates/scrinium-bib/src/ui/word_panel/export.rs) は元のビューが閉じると完了や警告の通知先を失う可能性がある。遅い出力中にタブと独立窓の閉じる操作を試す。後者は静的な指摘。 |
| 保存後の失敗 | [添付保存](../../../crates/reference-storage/src/attachments.rs) はコミット後に行を再読込する。ここで読込が失敗すると，保存済みでも索引更新の通知を飛ばす可能性がある。障害を注入し，確定と再表示の失敗が分離されることを試す。未再現。 |
| ディレクトリ | `ui::presets` は取込・保存ビュー・詳細検索で共用している。今回 `ui/imports/presets.rs` を `ui/presets.rs` に移し，パス指定を撤去して Mille とファイルからのモジュール解決を揃えた。 |
| 大きなモジュール | 対象版の `ui/imports.rs` は 1,694 行，`ui/viewer.rs` は 1,311 行，`services/worker.rs` は 1,188 行。試験を含む。分割は取込の判断と描画，閲覧の資源管理と入力，ワーカーの受付と確定通知の境界で行う。ファイル数だけを基準にしない。 |
| 検査の限界 | Mille と cargo-bylaw で逆向き依存や循環を検査できても，別の対象に有効な確認情報を渡す誤りは検出できない。公開 API で誤った入力を拒否する契約試験を併用する。 |

## QA とテスト整理

対象版の GitHub Actions では，8 ジョブが成功した。6 回の nextest 照合は QA 132，コア 742，製品 816，独立比較 1・32・3，計 1,726 件。実行時間は同じ [checks ログ](https://github.com/hkrkizum/scrinium-bib/actions/runs/53222389939/job/164815990273)でデスクトップ E2E が 168.67 秒，cargo-bylaw が 155.19 秒，製品検査が 87.28 秒。単回の値であり，今回の差分の測定結果とは区別する。

| 対象 | 確認方法と今回の対応 |
|---|---|
| GUI の依存検査 | 外部テストモジュールの宣言以降を正規表現で切り捨て，21 ファイルで後続の計 6,572 行が8種類の副作用検査から漏れた。行数はコメントや空行を含む。切り捨て処理とその旧仕様テスト2件を削除した。宣言・インライン定義の後に禁止呼出しを置く負例で確認。全文字列を検査するため，コメントやテスト用の呼出しも検出し得る。将来は Rust の構文検査へ寄せる。 |
| Nu・Python の登録 | パスを表示するだけの行でも登録済みになった。実行コマンドの完全一致と単一登録を確認し，表示への置換・二重登録を拒否する。静的な登録検査であり，条件分岐内の到達までは証明しない。 |
| Fast の項目 | 検査台帳と手順書の両方から actionlint を除くと漏れを検知できなかった。必須14項目を検査し，各項目の脱落と actionlint の空実行に負例を追加した。 |
| RTen | 旧外部試験は候補バイナリの試験しか選択せず，ネイティブ推論の再現性試験は通常モデル未指定で終了していた。外部試験で個々に選択し，どちらかが欠けると失敗させる。ソースに特定文字列があるかという検査を，実行引数・失敗伝播の試験に置き換えた。 |
| QA の実行ファイル | ホストと同じ `CARGO_BUILD_TARGET` を指定した際，古い `debug` を参照できた。E2E，性能測定，実モデル準備，Linux 配布の検証で出力先を共通化した。両方の配置，正しいファイルの欠落，非ネイティブ指定を試す。Cargo 設定ファイルだけでターゲットを指定した場合は未対応。 |
| 重複した検査 | Full 呼出回数は `tests/ci/test_build.nu`，コアの Clippy は `tests/quality/test_architecture.nu`，製品 nextest の完全な引数は `tests/qa/test-registration.nu` に集約した。同じ項目の文字列照合や部分一致の重複を削除した。 |
| 保持した検査 | Rust テスト関数 1,732 件の本体から空白・行コメントを除いた比較で，同一本体の関数は見つからなかった。静的に抽出した数であり，必須の実行件数とは異なる。似た添付の復旧・消失，異なるスキーマ，別アダプターでの検査は失敗条件が異なる。過去の DOCX 読込，Writer 参照マークの検出，30 件の観測，移行元 98 件の履歴照合も維持した。 |

### 整理前後の比較

一時コピーで1か所ずつ意図的に誤りを入れ，検査が失敗するか照合した。以前から検出した3件は重複検査の削除後も検出し，見逃していた3件も検出した。

| 入れた誤り | v0.13.2 | 整理後 |
|---|---|---|
| テストモジュール宣言後の GUI に禁止呼出しを追加 | 見逃し | 検出 |
| Nu の試験をファイル名の表示だけに置換 | 見逃し | 検出 |
| actionlint の実行をメッセージ表示だけに置換 | 見逃し | 検出 |
| Build に Full 呼出しの文字列を追加（コメントでも検出） | 検出 | 検出 |
| コアの Clippy を全ワークスペースに拡大 | 検出 | 検出 |
| 製品の nextest をライブラリだけに限定 | 検出 | 検出 |

### ローカル検証の範囲

ローカルの nextest は 6 回の照合で計 1,726 件成功した。内訳は QA 132 件，コア 742 件，製品 816 件，比較用の DOCX 1 件・PDF 32 件・推論 3 件。標準設定でコア 4 件と推論比較 1 件が除外された。RTen は実モデルを指定して候補バイナリの往復と実グラフの入力・再現性を個別に再実行した。Pandoc の出力照合，実験用 Python の 64 件（1件スキップ），オフラインの PR 手順も成功した。Full の一括実行では一時領域が不足してリンク中に停止したため，主要な工程を分けて検証した。Full 全体や各 OS での配布をこの変更後に確認したという意味ではない。

デスクトップ E2E は他のビルドと並行した初回に [PDF 絞り込み](../../../crates/scrinium-e2e/src/pages/library.rs)の有効化待ちが25秒で失敗した。画面には「PDF すべて」のチェックと「PDF なし」にポインターが乗ったメニューが残っていた。原稿側の15件は成功した。コア・製品テストの終了後，同じ実行ファイルと待機時間で再実行し，文献15件・原稿15件の全30件に成功した。比較用クレートのビルドも並行しており，負荷と失敗の因果関係は不明。再発時はクリック直前と直後のメニュー表示・選択状態を記録し，アプリの入力処理と検査側の描画待ちを切り分ける。

### 次の QA 改善

1. 性能値の検証を強める。[series](../../../crates/scrinium-qa/src/scenarios.rs) は標準94件中，少数の必須名と件数が合えば別名でも通る。現行の成功用入力は90件を仮名にしている。期待する測定名と結果件数を別に定義し，同数の差替えを拒否する。[メモリ判定](../../../crates/scrinium-qa/src/performance.rs) は測定版ごとの必須項目とサンプル数を検査する。旧版の読込と新規測定の検証を区別する。
2. 20 コマンドをまとめる `lint:ci` には各試験の完了記録を残す。Nu 内の静的な登録確認だけで到達を判定しない。E2E の照合は実行ログと独立した台帳を維持し，Rust コードを読む正規表現は宣言一覧を返す機能へ置換する。
3. Python 台帳は `migration` 等を付ければ新規ファイルの目的制限を回避できる。既存例外をパスで限定し，`runpy` によるワーカーの読込も含める。新規の比較実験と既存の移行対象を区別する。
4. [定期カバレッジと生成試験](../research/coverage-properties-82-ja.md)を小さく始める。必須ビルドの反復や性能測定への混入を避ける。
