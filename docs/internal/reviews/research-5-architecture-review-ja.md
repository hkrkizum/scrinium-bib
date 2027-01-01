# Scrinium Bib　段階 1〜5 のアーキテクチャレビュー

対象は [feat/51-research-projects の ea75126](https://github.com/hkrkizum/scrinium-bib/tree/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d)。基点は 8aca7c0。差分は 57 コミット，205 ファイル。全 12 クレートの依存を確認し，研究プロジェクト，PDF，判定，検索，分析の実装を重点的に追跡した。対象コードに変更は加えていない。

**結論**　現在のクレート構成は維持できる。優先すべき変更は，①値と根拠を一緒に保護する，②研究対象を一つの読取処理で確定する，③画面にある研究の操作をサービス経由にする，の三つ。段階 6 の GUI と MCP で対象範囲や採否の判定を共有するには，先にこの境界を整えたい。

## 1　各層の評価

| 対象 | 評価 | 判断した理由 |
| --- | --- | --- |
| 共通ドメイン | おおむね良好 | [研究と報告の ID](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-domain/src/research.rs#L5-L26)，[採否と集計](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-domain/src/review.rs#L185-L228)，[分析](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-domain/src/analysis.rs#L306-L327)を描画や DB のない環境で扱える。表示ラベルによる対象選定，識別子の比較規則に重複が残る |
| アプリケーション | 部分的に整理済み | 契約を利用側が定義し，SQLite が実装する依存方向は正しい。[ResearchStore](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-application/src/research.rs#L36) が登録機能を持つ [ReferenceStore](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-application/src/library.rs#L6-L19) を継承し，読取専用の利用者にも不要な操作が付く。複数の読取操作を束ねる契約がない |
| 永続化・外部処理 | 強みと不足が明確 | [一括保存](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/worksheet.rs#L78-L110)，[根拠の原本照合](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/worksheet/evidence.rs#L177-L215)，[ベクトル世代の切替](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/vectors.rs#L276-L318)は保つ。値に付いた根拠の版，読取の一貫性，索引の状態区分を補う |
| 研究サービス | 分離が不十分 | [分析サービス](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/services/semantic/atlas.rs#L36-L75)は一度の分析でモデルと TF-IDF を混在させない。一方，集計対象の決定，索引更新，評価の保存は [検索画面](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/finding.rs#L689-L799)，[索引処理](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/indexing.rs#L116-L149)，[評価画面](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/appraisal.rs#L175-L209)に分散している |
| 画面モデルと受け渡し型 | 要改善 | [scrinium_model](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/domain/mod.rs) の依存制限は良好。研究の操作状態は [Desk](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research.rs#L65-L110) に集中し，[Operation](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/data.rs#L8-L36) が画面の Edit やテンプレート配列の添字を受け取る。保存後の再読込に失敗した場合の扱いが [表示メッセージの空判定](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/data.rs#L202-L209)に依存する |
| 設計検査 | クレート間は有効，画面内は粗い | 本番の自前クレート間に循環はなく，共通ドメインから保存・サービス・画面への逆依存も見つからなかった。研究画面内で互いを呼ぶ構造は現行の集約単位では検出できない |

### 画面の責務を判断した根拠

- 研究画面は Rust 30 ファイル，9,537 行（テストを含む）。17 ファイルに計 19 個の `impl Desk` がある。テストを除いても，8 ファイルの 15 箇所から `SqliteStore::open*` または `SqliteStore::read*` を直接呼ぶ。多くはバックグラウンドで動いており，これだけで UI スレッド停止を意味しない。課題は，操作の組み立てや再検証が別の呼出元から再利用できないことにある。
- 例えば [grid](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/grid.rs#L246-L272) は分析の開始と [ギャラリーの描画](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/grid.rs#L383-L389)を呼ぶ。[explore](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/explore.rs#L135-L152) は grid の active_view と rebuild を呼び，[gallery](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/gallery.rs#L121-L132) も grid の PAGE と [セルの描画](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/gallery.rs#L276-L286)を参照する。これはファイル間の双方向依存であり，無限再帰を示すものではない。
- [Mille](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/mille.toml#L224-L278) では UI 217 ファイルを 1 層とし，保存クレートを含む外部 31 項目を許可する。[cargo-bylaw](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/bylaw-desktop.toml#L88-L121) は UI 全体を一つにまとめ，[構文検査](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/tests/architecture.rs#L359-L370) も ui 直下の単位で集計する。検査用に grid と gallery の双方向参照を与えると辺は 0 件。対照に research と viewer を相互参照させると循環を検出した。

## 2　修正を勧める順序

### 最優先　古い入力画面から別操作の根拠が消える

**二つの接続で再現した。** A と B が同じ「120」を読む。A が値を維持して PDF の根拠を 1 件追加した後，B が以前の情報を使って「121」を保存すると，書込みが成功し，根拠が 0 件になった。削除されるのはセルの根拠記録であり，添付 PDF 自体は残る。値を意図的に訂正したときに古い根拠を外す挙動自体は合理的だが，B は A の追加した根拠を確認していない。

[保存契約](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-application/src/worksheet.rs#L57-L73)と[更新時の照合](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/worksheet/cells.rs#L23-L57)で確認するのは，研究への参加・判定，項目定義，直前の値。根拠だけの追加では値が変化せず，後の訂正で [削除トリガー](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/evidence.sql#L20-L30) が働く。

**対策**　報告と項目の組に対し，値と根拠を一緒に版管理する。根拠の追加，値の訂正，消去と再作成を通して古い版を再利用しない。同一根拠の重複送信も定義する。変更時は SQLite の同じトランザクション内で期待版を照合し，競合時に下書きを残して差分を見せる。回帰試験では B の訂正と消去を両方拒否し，A の根拠が残ることを確認する。

### 優先度高　対象範囲と検索根拠の再現性

| 発見事項 | 実際に確認した挙動 | 変更案と受入条件 |
| --- | --- | --- |
| 研究の読込時点がそろわない | [画面の読込順](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/data.rs#L87-L113)で 2 接続を使った。A がセルを読んだ直後に B がテーマ列と値を一括追加すると，A は新しい列と以前の空のセルを受け取る。DB に存在したことのない組合せになる | 読取専用の ResearchSnapshotReader をアプリケーション側に定義。メンバー，判定，セル，項目，ビューを一貫した時点から取得し，推論前に接続を解放する。割込時には更新前・更新後のどちらかにそろうこと |
| 表示言語で判定対象が変わる | 表題 Sleep，判定が採用の 1 報を用意。「採用」を保存して再読込し，[フィルター](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-domain/src/worksheet.rs#L397-L423)に [UI の表示ラベル](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/grid.rs#L47-L62)を渡すと，日本語で 1 件，英語で 0 件。[表示中の文献を使う検索](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/finding.rs#L699-L708)にも影響 | 判定，欠損，未入力，真偽値には言語非依存の条件を追加する。自由記述の部分一致は別に保持。既存の「採用」はタイトルを探す意図もあるため，無条件に自動変換しない。日本語・英語・画面なしで同じ ReportId 集合を検証する |
| ハイブリッド検索が二つの根拠を一つの場所にまとめる | 同じ報告内で語句と意味の最上位が異なる断片を用意。返った断片は「other topic」なのに一致語は「sleep」。[順位統合](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-domain/src/discovery.rs#L282-L298)は両スコアを保持するが，[サービス](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/services/semantic.rs#L191-L209)と[画面](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/finding.rs#L1159-L1183)が渡す位置は一つ | 文献単位の順位統合を維持し，方式別に添付 ID，版，ページ，範囲，一致語，スコアを渡す。同一ページならまとめ，異なる場合は双方へ移動できること |
| PDF を検索した範囲を過大に示す | 同サイズ・同更新日時で外部 PDF を置換。[画面側キャッシュ](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/indexing.rs#L54-L80) は Ready を再利用したが，実ファイルを照合する [保存処理](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/pdf_index.rs#L297-L335) は Pending として旧結果を返さなかった。[検索履歴の件数](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/finding.rs#L844-L852) は前者に依存する | 直前の確認結果と，今回照合済みの範囲を区別する。検索，画面，記録用の件数を同じ検証結果から生成し，変更分は再索引する。未確認を「全件検索済み」と扱わない |

### 次に修正したい整合性の問題

1. **重複の根拠を共有する。** [通常の重複検査](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/duplicates.rs#L33-L45)は[正規化](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-application/src/identifiers.rs#L6-L24)と[追加識別子](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/index.rs#L13-L30)を確認する。[研究分析](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-domain/src/relations.rs#L347-L366)は独自の [DOI 処理](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-domain/src/relations.rs#L58-L66)を用い，主識別子だけを照合する。同じ主 DOI に別 DOI を追記すると，通常は矛盾あり，研究は矛盾なし。逆に末尾の全角 Ａ と半角 a は通常は一致，研究は矛盾した。どちらも再現した。通常側の統合禁止は機能し，研究側は自動統合しない。候補を拾う広さは用途別に変えてよいが，正規化と矛盾の判断は共通ドメインに置く。
2. **分析で参照したデータを特定する。** 抄録のみを別接続で変更しても，[ScopeStamp](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/finding.rs#L358-L409) が使う情報は変わらず，変更前の候補を基にしたテーマ保存が成功した。現在の [結果受取](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/explore.rs#L178-L208) は画面の切替には強いが，[保存要求](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/explore/theme.rs#L119-L147) は計算時の抄録やモデルの世代を含まない。計算に使った入力の版とモデル世代，対象の固定 ID を結果に持たせ，操作の確定時にも再検証する。手動のラベル付けは利用者が変更を確認した後に続けられるようにする。
3. **ベクトル索引の不在と異常を分ける。** 空き場所と，別データを含む同名ファイルを使った場合の両方で [Cache::exists](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/vectors.rs#L161-L183) が false を返した。後者では open はエラー，既存ファイルの保護は正常。[モデルの選択処理](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/services/semantic/index.rs#L27-L39)で未設定として扱われるため，読込失敗を案内しにくい。未作成，無効化，利用可能，読取不能を型で区別し，既存ファイルを上書きしない。
4. **入力中の値を守る。** コード追跡では，[セルから PDF を開く](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/extraction.rs#L35-L50)前に [cancel](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research.rs#L323-L335) が入力を消し，成功時も[保存済みの値](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/extraction.rs#L149-L156)から再開する。下書きを保持し，失敗や Escape で同じ編集状態に戻る試験を追加する。ここは GUI で未再現。
5. **全件処理のコストを検査する。** [ページの取得](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/reference-storage/src/pdf_index.rs#L297-L335)は全件を返し，[断片化](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/services/semantic/corpus.rs#L125-L155)では取得完了後に中止要求を検査する。[容量の見積もり](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/services/semantic/index.rs#L122-L133)も全件生成を伴う。添付単位の読込・中止と，上位候補だけの位置保持を検討する。画面でも [モデル情報](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/models.rs#L54-L63)を同期読込するため，遅い媒体で測定したい。今回はメモリリークや具体的な遅延時間を判定していない。

## 3　次の設計と移行順

既存の 12 クレートと SQLite を維持する。新しいクレートの切出しは，GUI と別の利用者でコードの共有が必要になった時点で判断する。

| 責務 | 置き場所と境界 |
| --- | --- |
| 研究の意味 | reference-domain に型付きの採否条件，識別子の一致と矛盾，根拠の位置，観測値の版を定義。分類・順位・PRISMA の現在の純粋な計算は維持する |
| 研究の手順 | reference-application に読取，更新，分析結果の確認を分ける。研究 ID と許可された範囲から対象を決め，未指定と空集合を区別する。書込み結果は「拒否」「保存済み」「保存済みだが再読込が必要」を明示する |
| 保存と外部処理 | reference-storage は整合した読取と版照合付きの書込を担当。services に PDF ワーカー，モデル，長時間処理の進捗・取消を集める。DB トランザクションを推論中まで延ばさない |
| 画面との契約 | contracts には型付き要求・結果・失敗理由を定義。画面用 Edit，配列添字，翻訳済みエラーを判断材料にしない。例えば [No active model の文字列比較](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/crates/scrinium-bib/src/ui/research/finding.rs#L482-L492) をエラー型の分岐にする |
| 画面の状態 | scrinium_model に下書き，対象の選択，ページ遷移を置く。GPUI は入力と描画，翻訳，非同期処理の開始と結果の反映を担当する。図の配置や選択色は画面に残す |

**移行の単位**

1. 根拠の競合と編集途中の消失を，既存画面のまま先に防ぐ。消去して同じ値に戻した場合も試す。
2. 研究の読取と対象の決定を共通化する。表，検索，分析，集計で同じ条件を渡したとき，対象の固定 ID が一致することを試す。プロジェクト全体を数える PRISMA と絞り込み後の分布は引き続き区別する。
3. PDF の検索状態，方式別の根拠，重複比較，分析入力の版を整える。GUI に依存しないテストで確認してから，画面を型付きの要求へ置き換える。
4. 移した単位から Mille の層を分ける。既存の src/ui/** との二重割当を避けるため，新しい研究サービスと契約は既存の services，contracts 側へ移す。描画部品と画面制御を分け，grid と gallery が共有するページ・セルの処理を独立させる。cargo-bylaw の研究向け区分と構文検査に，UI から保存処理への逆戻りや，研究内部の循環を意図的に入れる試験を設ける。
5. [段階 6](https://github.com/hkrkizum/scrinium-bib/blob/ea7512609362cf30bd5c9af447bb953e1f4b4fbb3efdeb8b7b6ebbbd33de693d/docs/internal/research-plan-ja.md) は読取専用の同じ手順を GUI と MCP から利用する。取得のたびに研究・採否・権限を照合し，対象外の文献 ID を明示しても取得できないことを確認する。現時点で MCP 経由の漏えいを観測したという意味ではない。

## 4　検証範囲と再現方法

- 今回は `mise run QA` と `cargo nextest run --locked --manifest-path crates/scrinium-bib/Cargo.toml --no-default-features --lib --test architecture` を実行した。Mille はルートと各クレートの計 13 設定で違反 0，モデル・構造検査は 25 件合格。全 12 クレートの通常の自前パス依存を別途集計した。
- 段階 5 の作業時に実行した QA-full のログも照合した。cargo-bylaw の非 GUI 11 クレートとデスクトップの 2 規則・7 規則は合格。今回は cargo-bylaw の全解析，製品 E2E，Windows・macOS の実機試験を再実行していない。
- Linux の別の作業用コピーに，現象を確認するテスト 9 件と検査の範囲を調べるテスト 1 件を追加した。前者は 3 回とも 9 件が成立した。**ここでの PASS は現象が再現したという意味で，修正済みを意味しない。** 実データや配布物は変更していない。
- 研究読取は本体と同じ順序で API を呼び，指定位置で他の接続の処理を挟んだ。表示言語は実際の翻訳値を関数に渡した。PDF の状態試験は本体のキャッシュ定義を抜き出して使用し，ダミーの PDF と事前に指定した抽出文字列を使った。検索順位の試験は合成ベクトルを使用した。これらは GPUI の自動操作試験に含まれない。
- [修正計画と回帰試験の合格条件](../plans/research-5-repair-plan-ja.md)を参照。
