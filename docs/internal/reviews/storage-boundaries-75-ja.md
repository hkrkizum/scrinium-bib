# 保存処理に残っていた判断の点検（#75）

基準は `60c0f3c`。対象は [reference-storage/src](../../../crates/reference-storage/src) の本番処理を含む Rust 62 ファイル，SQL 18 ファイル，バックアップの説明用 HTML。試験専用の Rust 3 ファイルは集計から外した。既存のテストと照らし合わせ，同じ事実を渡せば同じ結論になるか，判断時点で DB やファイルを読み直す必要があるかを区別した。

## 処理別の結果

表のモジュール名は保存側のもの。移動先の「ドメイン」は [reference-domain](../../../crates/reference-domain/src)，「操作」は [reference-application](../../../crates/reference-application/src) を指す。

| 対象 | 独立して試験する規則 | 保存側に残した責務 |
| --- | --- | --- |
| `transfer`，`transfer/{matching,fields,accession,plan}` | ドメインの [transfer](../../../crates/reference-domain/src/transfer.rs) が取込元の再利用，削除，採用可能な操作，更新先の重複，旧 EndNote の PMID 候補を判定。操作の [matching](../../../crates/reference-application/src/transfer/matching.rs) が履歴，DOI・PMID，タイトルと年の順に照合し，ファイル内の競合と予約キーを検査 | 照会契約 `Catalog` の実装，照合時点の記録，原文の照合，変更直前の再確認，行ごとの書込 |
| `transfer/{target,resume,copies,pdf}` | 操作の [Parser](../../../crates/reference-application/src/transfer/input.rs) が確認時にも同じ解析器を使い，取得した書誌から外部添付先を除外。ドメインで添付の個別承認，既存コピーの検証限定，保留，再試行時の操作制限を判定。新しい履歴から順に再開する行を選び，添付ごとに最新のコピー記録を継承 | DB の同一性，元の行番号とコピー記録の読出し，パス検査，索引更新の受領記録 |
| `duplicates`，`duplicates/history` | ドメインの `identity::Evidence` が照合根拠と統合可否を区別。操作の [duplicates](../../../crates/reference-application/src/duplicates.rs) が照合順，グループの保留，重複する組の除外，見送りの有効範囲，補完案を決定 | 索引からの候補収集，研究への参加とごみ箱の移動記録の確認，関連付けの一括変更と取消 |
| `research`，`review`，`appraisal`，`snapshot` | ドメインで参加中の版，全文判定に進める条件，参照先の語句照合，過去の検索回と今回の入力内の重複を判定 | 現行の版，所有者，参加履歴を同一トランザクションで照合。分析入力の変更検知と記録の追記 |
| `worksheet`，`worksheet/{cells,fields,views,evidence}` | ドメインの [worksheet](../../../crates/reference-domain/src/worksheet.rs) にテンプレート内の列参照，追加列の幅，テーマの書込先と空セルの条件，根拠のページ・引用範囲の照合を集約 | 削除・取り外し済みの値を含む変換検査，列と版の照合，PDF の再検査，レイアウトの符号化 |
| `attachments`，`attachments/{audit,relink,records,paths,staging,missing,retire}` | ドメインの [attachment](../../../crates/reference-domain/src/attachment.rs) で主文書と補足資料，修復候補の一意性，置換の承認，旧コピーを残す条件を判定 | ファイルの種類・実在・内容の確認，作業中の排他，登録，移動，削除の再試行 |
| `backup`，`backup/{catalog,legacy,recovery,retention,review,snapshot}` | ドメインの [backup](../../../crates/reference-domain/src/backup.rs) で操作別の収録数・容量，欠落の許容，確認済みの欠落・再リンク対象との一致を判定。復元元の優先順は `attachment` が決定 | 世代の所有権，旧形式，複製，復元，説明用 HTML，ファイルの実在と内容の再確認 |
| `advanced`，`advanced/patterns`，`search`，`index`，`predicates` | 操作の [advanced](../../../crates/reference-application/src/advanced.rs) と `identifiers` が引用符，演算子，深さ，年の範囲，PDF 条件，著者・識別子の正規化を担当 | 正規表現のコンパイルと資源制限，SQL 生成，索引の更新と検索 |
| `labels`，`naming`，`records`，`metadata`，`trash` | `Label::checked_name` が空白・制御文字を検査。操作の `naming` が PDF 名の空き連番を決定。文献の有効性は既存のドメイン規則を使用 | 登録キー・分類名の一意性，メンバーの有効性，変更前の値とごみ箱の移動記録の照合 |
| `exports`，`word`，`lineage` | 出力先への書込許可や外部編集の扱いは保存側で決めていない | 出力用の端末固有 ID，原稿との対応 ID，保存世代の識別情報の発行・読取。復元用コピーから出力用 ID を除外 |
| `viewport`，`viewport/identity`，`sort`，`sort_keys`，`pdf_index`，`pdf_index/text`，`terms`，`vectors` | ドメインの [pdf_text](../../../crates/reference-domain/src/pdf_text.rs) が検索時の改行・ハイフンの結合と段組みの境界を判定 | 薄い読取モデル，並べ替え用 SQL 関数，書記素への分割と Unicode 正規化，ページ文字位置への逆変換，派生索引とキャッシュの版管理 |
| `lib`，`store`，`connection`，`migration`，`schema`，`writers`，各 SQL | 新たな入力規則なし | 公開窓口，接続，スキーマの検証と移行，制約，ロック，エラー変換 |

## 検証と残る境界

取込の照合は [メモリ上の実装](../../../crates/reference-application/tests/matching.rs) でも検証する。保存側の通常依存から `reference-import` を除き，実形式を読む結合試験だけで開発用依存を使う。[解析器の差し替え試験](../../../crates/reference-storage/tests/parser.rs) は，確認時に解析結果が変われば書込を拒否することを確かめる。

項目の選択と同一文献への競合は取込開始前に検査する。個別行の登録は行単位で確定する。後続の失敗時にも先行行の索引更新通知を残す仕様を [中断復旧試験](../../../crates/reference-storage/tests/transfer.rs) で確認する。

[保存先を使わない試験](../../../crates/reference-domain/tests/recovery.rs) では，取込を再開するときのコピー履歴の継承，バックアップでの欠落対象の入れ替わり，PDF の行末の扱いを検証する。実際の履歴やファイルの読取，検索結果の原文位置への変換は保存側で行う。既存 DB のスキーマと保存済みの識別子は変更していない。
