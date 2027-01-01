# Scrinium Bib の設計と依存方向

[開発者マニュアル](development-ja.md) · [設計と試験の記録](internal/README.md)

新しい処理を置く場所は，**何を判断するか，その判断にどの情報が必要か**で決めます。たとえば，公開する引用 ID の表記とラベルの入力規則は文献の規則です。登録時に SQLite が生成した 16 バイトの値を `reference-domain` で 27 文字の ID に変換します。[保存時の制約](../crates/reference-storage/src/citation_ids.sql)で，同じライブラリ内での ID の重複，変更，完全削除後の再利用を防ぎます。

## クレートの役割と依存先

13 クレートのうち，文献の共通規則を持つのは `reference-domain` です。`reference-application` が利用者の操作を手順にし，保存や入出力を担当するクレートがその手順で使う処理を実装します。`scrinium-bib` は実行時にこれらを組み合わせます。性能測定用の CLI と 3 つの比較ツールは開発専用です。

表の右列は，本番コードから直接参照できる自前のクレートです。右列では名前の先頭の `reference-` を省略しました。Cargo のワークスペースと検査範囲の対応は[本体の構成とテスト](development-ja.md#本体の構成とテスト)を参照してください。

| クレート | ここに置く処理 | 依存先 |
| --- | --- | --- |
| [reference-domain](../crates/reference-domain/src/lib.rs) | 文献，著者，識別子，書誌の補完，引用キーの規則，引用位置の検証 | なし |
| [reference-application](../crates/reference-application/src/lib.rs) | 登録，命名，編集，分類，検索，一覧，ごみ箱の操作と，保存側に求める契約 | domain |
| [reference-import](../crates/reference-import/src/lib.rs) | NBIB，RIS，EndNote XML，BibTeX の解析。添付は参照先の情報だけを返す | domain，application |
| [reference-storage](../crates/reference-storage/src/lib.rs) | SQLite への保存，索引，取込の確認と反映，重複統合，添付管理，バックアップと復元 | domain，application，import |
| [reference-citation](../crates/reference-citation/src/lib.rs) | CSL による引用と文献表の整形，スタイルの管理，Quarto の書誌出力と原稿の走査 | domain |
| [reference-word](../crates/reference-word/src/lib.rs) | Word の引用フィールド，文献情報の XML，文書内の識別情報との対応付け | domain |
| [reference-word-docx](../crates/reference-word-docx/src/lib.rs) | 保存済み DOCX・ODT の検証，仮引用の走査，引用の整形結果を使った別名出力 | domain，word，citation |
| [reference-pdf](../crates/reference-pdf/src/lib.rs) | Hayro による PDF の読込，CPU 描画，文字の抽出と検索 | なし |
| [scrinium-bib](../crates/scrinium-bib/src/main.rs) | デスクトップ版の構成，操作画面，設定，バックグラウンド処理 | domain，application，import，storage，citation，word，word-docx，pdf |
| [reference-cli](../crates/reference-cli/src/main.rs) | 合成データでライブラリの性能を測る開発用コマンド | domain，application，storage |
| [docx-compare](../crates/docx-compare/src/bin/) | Scrinium Bib と WordCraft の DOCX 読み書きを比較する実験 | word-docx |
| [pdf-compare](../crates/pdf-compare/src/bin/) | Hayro と PDFium の描画結果と抽出文字を比較する実験 | なし |
| [inference-compare](../crates/inference-compare/src/main.rs) | 推論エンジンごとの出力と処理時間を比較する実験 | なし |

ドメインには画面，データベース，サービスへの依存を持ち込まず，比較ツールも製品の依存先から外します。取込結果を整形する試験では，[引用クレートの開発用依存](../crates/reference-citation/Cargo.toml)として `reference-import` を使います。

## デスクトップ版での配置

デスクトップ版で共通の文献規則を使うときは `reference-domain` を参照します。ライブラリに登録した文献の編集や検索は `reference-application` の役割です。入力中の値，ページ位置，選択順など，操作中にだけ必要な規則は [scrinium_model](../crates/scrinium-bib/src/domain/mod.rs) が担当します。このライブラリは `scrinium-bib` の中で独立してビルドでき，通常の依存先は `reference-domain` だけです。

| 追加する内容 | 配置先と境界 |
| --- | --- |
| 画面とサービスの間で渡す検索条件や結果 | [contracts](../crates/scrinium-bib/src/contracts/) に値の型を定義する。画面のハンドルを含めない |
| キー割り当て，保存ビュー，設定値の判定 | [policy](../crates/scrinium-bib/src/policy/) で判定し，[config](../crates/scrinium-bib/src/config/) で設定を読み書きする |
| ライブラリの更新，書誌の出力，原稿の確認 | [services](../crates/scrinium-bib/src/services/) で処理を組み合わせ，呼び出し元に結果を返す |
| 操作，表示，文言 | [ui](../crates/scrinium-bib/src/ui/) で操作を受け，共通部品は [widgets](../crates/scrinium-bib/src/widgets/)，翻訳は [i18n.rs](../crates/scrinium-bib/src/i18n.rs) に置く |

たとえば，引用順を変える操作は画面から[選択順の規則](../crates/scrinium-bib/src/domain/picks.rs)に渡します。選択した文献のキーが決まったら，[Quarto の出力処理](../crates/reference-citation/src/quarto.rs)が引用文字列を作ります。登録済みファイルへの書き込み許可と外部編集の確認は，端末の設定を参照できる[出力サービス](../crates/scrinium-bib/src/services/publishing.rs)の役割です。

### 作業画面とウィンドウの寿命

[作業画面](../crates/scrinium-bib/src/ui/dock.rs)は先頭の文献一覧と，各ウィンドウが作成した GPUI のエンティティを保持します。[選択規則](../crates/scrinium-bib/src/ui/dock/tabs.rs)が表示対象と操作対象を決めます。上部の共通ナビバーと下部のステータスバーは，文献一覧の状態を監視する独立したエンティティで，ウィンドウの全幅を使います。その間にある左右のグループはそれぞれタブバーと表示範囲を持ち，分割線を引いた位置から各ビューの幅を求めます。文献一覧はグループの幅に合わせて両端を折りたたみます。固定幅のフォームはその内側でスクロールします。移動時にフォームや検索処理を作り直さず，表示先だけを変えます。分割中の Esc は操作中の画面にだけ渡します。確認の必要な処理は，タブの × とウィンドウを閉じる操作の両方で同じ検査を通します。親の終了とライブラリ切替は作業タブが残っている間は保留します。

### 新しい画面から機能を呼ぶ手順

1. 不変条件や判断規則を共有ドメイン，またはデスクトップ固有の `scrinium_model` に置く。例えば[添付の選択](../crates/reference-domain/src/attachment.rs)は，主文書が複数あるときに勝手に一つを選ばない。現在のファイルの有無を調べる処理は保存側が担う。
2. [操作サービス](../crates/scrinium-bib/src/services/operations/)は画面のハンドルを受け取らず，入力値，対象の版，必要に応じて中止フラグや通知先を受け取る。例として[提出記録](../crates/scrinium-bib/src/services/operations/record.rs)の `Request::run` は，照合，保存，作業版，差分の確認を実行し，画面が表示する結果を返す。
3. 保存が確定したら，[変更通知](../crates/scrinium-bib/src/services/committed.rs)で影響を受ける文献や取込単位を伝える。画面の再描画と索引・書誌の更新は別の寿命を持つ。ファイルの後処理や次の候補の取得に失敗しても，保存済みの操作を再実行しない。
4. 画面側に残すのは，入力の収集，利用者への確認，バックグラウンド実行の開始，結果の表示。画面を開かないテストで成功，競合，部分成功，取消を確認したうえで，実画面ではフォーカスや選択，引継ぎ，解放を確認する。

これらは同じ実行ファイル内の Rust API。外部クライアント向けの通信やプロセス間の API は公開していない。[依存方向の回帰試験](../tests/test_desktop_boundaries.py)，Mille，cargo-bylaw を組み合わせる。検査は直接依存と特定の保存後処理を対象にする。規則が画面の条件分岐に紛れ込んでいないかは，レビューで確認する。

## ライブラリの登録と編集で使う依存性の逆転

実行時にはアプリケーションから保存処理を呼びます。コード上では，**操作を定義する側が必要な契約をトレイトで定め，保存側が実装します。** この関係が依存性の逆転です。

1. [Library](../crates/reference-application/src/library.rs) は，登録に `ReferenceRegistration`，一覧取得に `ReferenceReader`，編集に `ReferenceEditor` を要求します。編集時は，元の文献が消えた場合と，別の操作で変更された場合を区別します。
2. [SqliteStore](../crates/reference-storage/src/records.rs) は，元の文献との照合と更新を一つのトランザクションで行います。アプリケーションは SQL や接続の型を参照しません。
3. [デスクトップ版のワーカー](../crates/scrinium-bib/src/services/worker.rs)と [CLI](../crates/reference-cli/src/main.rs) が保存先を選び，`Library` に渡します。

検索には `ReferenceSearch`，仮想一覧には `ListStore`，索引の再構築には `IndexMaintenance` を使います。読取専用の実装に書込みや再構築の機能を要求しません。

[ラベルの自動生成](../crates/reference-application/src/naming.rs)では著者や年を組み合わせ，登録元キーの重複だけを連番で区別します。ラベルは重複できます。引用をコピーするときはプロジェクトのラベル指定を優先し，[共通の整形・読取規則](../crates/reference-citation/src/quarto/annotation.rs)でラベル付き引用と ID を相互に変換します。書誌と照合するのは ID です。PDF の表示名には同じ命名機能を使い，[保存側](../crates/reference-storage/src/naming.rs)で重複を防ぎます。

## 保存と取込の役割分担

**識別子の比較**には[共通の比較キー](../crates/reference-application/src/identifiers.rs)を使います。取込，重複候補の検索，提出前の確認で PMID の全角数字を同じように扱い，先頭のゼロと表示用の原文を残します。

DOI と解決先 URL の不一致は[共通のリンク判定](../crates/reference-domain/src/public_link.rs)で調べ，出力に使える URL の制限は CSL と Word の各処理に残します。

**検索条件**のうち通常検索と詳細検索で共通の SQL は [predicates](../crates/reference-storage/src/predicates.rs) に置きます。

**書誌項目の補完**は，取込と重複統合が共有する [reconcile](../crates/reference-domain/src/reconcile.rs) の規則に従います。著者順を変更しても所属は元の著者と対応させます。同姓同名で対応を特定できない場合などを[ドメインだけでテスト](../crates/reference-domain/tests/reconcile.rs)します。どの文献と照合したか，取込プレビューの何行目で選択したかは[取込処理](../crates/reference-storage/src/transfer/fields.rs)で管理します。

**接続時の処理順**は [connection](../crates/reference-storage/src/connection.rs) が管理します。スキーマの移行，整合性の検査，バックアップの世代識別，並べ替え用の関数はそれぞれ `migration`，`schema`，`lineage`，`sort_keys` に分けます。

**添付の取込**では，[取込処理](../crates/reference-storage/src/transfer.rs)が承認済みのハッシュ，前回のコピーの記録，対象 DB を再確認する関数を[添付処理](../crates/reference-storage/src/attachments.rs)に渡します。コピー前後の照合を保ち，再実行時に別のファイルや別のライブラリを誤って使うのを防ぎます。

[取込サービス](../crates/scrinium-bib/src/services/imports.rs)が登録前の確認とバックアップを調整し，[バックアップサービス](../crates/scrinium-bib/src/services/backups.rs)が保存台帳と世代整理を進めます。整理候補は先に記録し，削除の直前にも保存物の所有関係と内容を確かめます。[執筆プロジェクト](../crates/scrinium-bib/src/services/publishing/projects/references.rs)は記録と修復で同じ公開 ID の照合を使います。これらの画面から保存クレートへの直接依存を [cargo-bylaw](../bylaw-desktop.toml) で検査します。

## 研究プロジェクトの判定と共有文献

[研究のドメイン](../crates/reference-domain/src/research.rs)で研究の目的と一次判定を検証します。`ReportId` は登録済みの文献が持つ固定の引用 ID を表します。研究内で表示する判定は研究 ID と文献 ID の組で決まります。同じ研究を報告する複数の論文は個別の文献として扱います。

[研究プロジェクトの読取モデル](../crates/reference-domain/src/project.rs)は，研究，参加中の報告，採否，独自項目，観測値の版，ビューを関連づけ，所有者と ID の一致を検査します。範囲は全体，表示中，一次採用，全文採用から選び，必要に応じて指定 ID との共通部分を取ります。空の指定は 0 件です。[読取契約](../crates/reference-application/src/snapshot.rs)には登録操作がなく，[SQLite 実装](../crates/reference-storage/src/snapshot.rs)は一つの読取トランザクションを完了してから結果を返します。推論中はトランザクションを保持しません。

[Library と ResearchStore](../crates/reference-application/src/research.rs) は研究の作成，参加，判定，取り外し，履歴の参照を担当します。執筆先やファイルを渡す操作はありません。[SQLite 実装](../crates/reference-storage/src/research.rs) は[スキーマ 10](../crates/reference-storage/src/research.sql)で操作を追記します。書誌と PDF は複製せず，閲覧時に現行の文献を参照します。書込時には同じトランザクションで文献の有効性と直前に表示した判定の版を確認します。ごみ箱の文献は一覧から隠し，復元時には元の判定を表示します。

[セルの編集セッション](../crates/reference-application/src/snapshot.rs)は，保存済みの観測値を投影に反映します。編集の間に読取トランザクションを保持しません。同じ接続で読んだ SQLite の data_version を比較し，他接続の変更を検出したら全件を取得します。接続を再利用するときは[ファイル識別情報](../crates/scrinium-bib/src/services/research/commands.rs)も確認します。

[研究検索](../crates/scrinium-bib/src/services/research/finding.rs)は指定範囲の解決，検索の実行，根拠の集約と履歴を一緒に扱います。画面は入力，進捗，表示文言と PDF デコーダーを渡します。同じページでも抽出範囲が異なる根拠を別々に保持し，報告単位の件数は重複させません。

[独自項目と表示条件](../crates/reference-domain/src/worksheet.rs)は型と値，変換，並べ替えを定義します。[WorksheetStore](../crates/reference-application/src/worksheet.rs) はプロジェクトの初期設定，項目定義，セル，名前付きビューの保存を担当します。[スキーマ 11](../crates/reference-storage/src/worksheet.sql) ではビューは列の ID と表示条件を持ち，値を複製しません。[SQLite 実装](../crates/reference-storage/src/worksheet.rs) が版と研究の所属を確認し，型変更では取り外した文献の値も同じトランザクションで検査します。[研究ウィンドウ](../crates/scrinium-bib/src/ui/research.rs)はライブラリの選択候補を取得し，[操作の契約](../crates/scrinium-bib/src/contracts/research.rs)に従って[研究サービス](../crates/scrinium-bib/src/services/research/commands.rs)に処理を依頼します。保存後の再読込だけが失敗した場合には，画面で再送を促さないようにします。

[スキーマ 12](../crates/reference-storage/src/pdf_index.sql) は添付単位で再作成できるページ本文と FTS5 索引を持ちます。[PDF ワーカー](../crates/scrinium-bib/src/services/renderer.rs)が描画と同じ文字列を抽出します。[検索](../crates/reference-storage/src/pdf_index.rs)は一致位置を正規化前の文字範囲に戻します。添付情報，抽出状態，検索結果の型は[アプリケーションの PDF 契約](../crates/reference-application/src/pdf.rs)に置きます。[PDF の読込処理](../crates/scrinium-bib/src/services/research/pages.rs)は確認済みのバイト列だけをビューアーに渡します。解析中に SQLite の書込ロックを保持しません。

[スキーマ 13](../crates/reference-storage/src/evidence.sql) では，確認した根拠をセルの子として保持します。[保存処理](../crates/reference-storage/src/worksheet/evidence.rs) は所属，値，項目，添付の所有者と版を照合します。根拠は全文索引の再構築や添付の削除から独立しています。

[スキーマ 14](../crates/reference-storage/src/review.sql) は検索回とそのレコード，全文判定を保持します。[ReviewStore](../crates/reference-application/src/review.rs) が固定 ID の出現順と一次判定の版を確認します。[集計規則](../crates/reference-domain/src/review.rs) は採用報告と研究を区別し，各件数に対応する ID を返します。PRISMA 集計と出版年等の分布は[同じ画面](../crates/scrinium-bib/src/ui/research/dashboard.rs)から確認できます。分布にだけビューの絞り込みを適用します。

[スキーマ 15](../crates/reference-storage/src/appraisal.sql) は同じ報告に反復測定と領域ごとのバイアス評価を保存します。[AppraisalStore](../crates/reference-application/src/appraisal.rs) は個々の記録の版と研究への参加を確認し，採用した根拠の写しを抽出項目の編集や索引の再作成から保護します。

[スキーマ 16](../crates/reference-storage/src/analysis_views.sql) は研究ビューの形式を 4 種から 10 種に拡張します。移行時には保存内容と版に加え，削除済みのビューを含む発行済み ID の最大値を引き継ぎます。マップの座標や順位は保存しません。利用者が確定したテーマ名は独自項目の値になります。[保存処理](../crates/reference-storage/src/worksheet.rs)は対象の項目と一次判定の版，研究への参加，セルが未入力であることを照合して一括で書き込みます。

[スキーマ 17](../crates/reference-storage/src/observation_revisions.sql) は観測値とその根拠の変更を同じ版に反映します。値を消去した後も版を残します。テーマを確定するときは，モデル選択の世代を確認し，書込トランザクション内で分析時の所属文献，書誌，判定，項目定義，ビューと観測値の版を照合します。明示された引用関係を描くネットワークはモデル索引を参照しません。

[検索の順位付け](../crates/reference-domain/src/discovery.rs)は BM25，コサイン類似度と順位統合を担当します。[検索サービス](../crates/scrinium-bib/src/services/semantic.rs)が対象を絞ってから文献や本文断片を比較します。有効なモデルごとに [推論プロセス](../crates/scrinium-bib/src/services/semantic/engine.rs) の起動方法を決めます。標準の [RTen](../crates/scrinium-bib/src/services/semantic/rten.rs) は E5 small INT8 の ONNX を単件で処理し，[Candle](../crates/scrinium-bib/src/services/semantic/candle.rs) は E5 small FP32 の SafeTensors を読みます。どちらも同じ実行ファイルの [Rust ワーカー](../crates/scrinium-bib/src/services/semantic/native.rs) で固定版の重みとトークナイザーを検証します。ONNX Runtime は [組み込みスクリプト](../crates/scrinium-bib/embedding.py) をローカルの Python で実行します。各経路で子プロセスを同時に一つまでに制限し，重みやエンジンが違えばベクトルの世代を分けます。ビルド，通常検索，研究記録の復元にモデルは必要ありません。

[BM25 のキャッシュ](../crates/reference-storage/src/terms.rs) は添付ごとに区切った本文断片の語頻度を保持します。検索時に対象集合に合わせて順位を計算します。

[ベクトルのキャッシュ](../crates/reference-storage/src/vectors.rs) はライブラリと別の SQLite ファイルです。書誌・判定・原稿の保存先から分離し，バックアップには含めません。[モデルの有効化と切り替え](research-ja.md#モデルを設定する)，[推論の比較条件と結果](internal/research-5-inference-results-ja.md)を参照してください。

[研究の分析サービス](../crates/scrinium-bib/src/services/semantic/atlas.rs)はビューの絞り込み後の文献を読みます。[引用・共著関係](../crates/reference-domain/src/relations.rs)は明示された識別子や著者欄から求めます。[文献マップ，テーマと選別の優先順位](../crates/reference-domain/src/analysis.rs)には対象全件のタイトル・抄録を使います。有効なモデルの検索用ベクトルが全件そろえば再利用し，そろわない場合は全件を TF-IDF で計算します。分析で推論プロセスは起動しません。[段階 5 の設計と制約](internal/research-5-results-ja.md)を参照してください。

## 整形とファイル出力の境界

### 引用とスタイル

[文書用 API](../crates/reference-citation/src/document.rs) は引用位置の ID，接頭辞と接尾辞を管理します。[整形エンジン](../crates/reference-citation/src/engine.rs)には引用のまとまりと各位置の著者省略指定を渡します。著者の省略を指定できるのは，組み込みの APA で文献を単独で引用するときだけです。エンジンと [DOCX の事前確認](../crates/reference-word-docx/src/review.rs)がこの条件を `supports_author_suppression` で共有します。

指定したページが表示されなかった場合，プレビューには警告を出し，原稿への反映は中止します。分岐には整形結果の型を使います。警告文を変更しても中止の条件は変わりません。

[スタイルカタログ](../crates/reference-citation/src/catalog.rs)は，選んだスタイルの原本，必要な親スタイル，言語データ，親の変更も反映したリビジョンの記録をそろえます。[書き込み処理](../crates/reference-citation/src/catalog/store.rs)は確定したファイルを一時フォルダーに書き出し，出力先に移します。

### 原稿の保護

[Document](../crates/reference-word-docx/src/lib.rs) が形式を選び，[ZIP と XML の共通処理](../crates/reference-word-docx/src/package.rs)が容量を制限します。DOCX では旧版の引用フィールドと文献識別情報も読み取れることが要件です。[ODT の検証](../crates/reference-word-docx/src/odt.rs)で旧 Writer 拡張の参照マークを検出した場合は整形を中止します。

[原稿サービス](../crates/scrinium-bib/src/services/word_documents/drafts.rs)は，確認時のプロジェクトが現在も有効かを判定する関数を `with_publish_guard` に渡します。別名での保存を確定する直前に，原稿のハッシュと，渡された判定関数の結果を再確認します。原稿やプロジェクトが変わっていれば出力を中止し，元原稿も既存の出力先も上書きしません。

### PDF 閲覧

[PDF 描画サービス](../crates/scrinium-bib/src/services/renderer.rs)は開いた PDF ごとに描画用プロセスを起動します。[描画ライブラリ](../crates/reference-pdf/src/lib.rs)は指定範囲の画素や文字とその位置を返します。サービスがプロセスを管理し，画面は選択範囲を表示します。原稿のページプレビューには別の[原稿描画サービス](../crates/scrinium-bib/src/services/word_pages.rs)を使います。

## 変更時の検査と残る課題

[ルートの Mille 設定](../mille.toml)はクレート間の依存先を，各クレートの `crates/<クレート名>/mille.toml` は `src/` 内の依存先を定めます。新しい Rust ファイルは，各設定の対象範囲で一つの層だけに割り当ててください。相互参照が必要に見えたら，両者が使う型や規則を独立させるか，呼び出し側から必要な値や判定関数を渡せるかを検討します。

`mise run QA` で Mille の許可関係とファイルの割り当てを確認します。`mise run QA-full` に含まれる `mise run architecture:check` では，全クレートを対象とする cargo-bylaw の参照解析と [syn を使う構文検査](../crates/scrinium-bib/tests/architecture.rs)も行います。

研究画面は，[Mille](../crates/scrinium-bib/mille.toml) で画面制御，集計，表，ギャラリーの依存先を分けています。表とギャラリーの共通処理は [projection](../crates/scrinium-bib/src/ui/research/projection.rs) に，切替は [browse](../crates/scrinium-bib/src/ui/research/browse.rs) に置きます。[cargo-bylaw](../bylaw-desktop.toml) は研究画面から保存層への依存と，表，ギャラリー，分析画面をまたぐ循環を調べます。構文検査では研究画面の下位モジュール間の参照も調べます。

cargo-bylaw 0.1.1 は，再公開や `pub(super)` などの可視性指定だけでも参照を記録します。[検査プログラム](../tests/architecture.py)は，GUI 以外のクレート内の参照を報告用のルールで収集し，こうした参照だけで結ばれた辺を除いて循環と依存先を検査します。型や関数も参照している辺は検査対象です。循環が残ったら，互いに処理を呼んでいるのか，型を共有しているのかを参照元のコードで確認してください。

GUI 以外では，最上位モジュールの名前を層の名前に使います。ライブラリまたはメインの入口は `root`，`src/bin/` の比較プログラムはファイル名から拡張子を除いた名前です。テスト用の層は別に作れます。Mille は各ディレクトリで実行するため，パスはそれぞれの設定ファイルからの相対パスです。

解析する OS や機能設定によって有効なコードが変わります。ジェネリック型の内側の参照や，実行時に選ばれる呼び出し先もすべては追跡できません。特に，取込の再開時に承認内容が保たれることや，確認後に変わった原稿を出力しないことは[動作試験](development-ja.md#変更を提出する)で確かめます。

取込の再実行や取消には，照合の判断と SQLite の更新順が密接に関わります。今後この部分を変更するときは，保存先に依存しない判断を切り出せるか検討し，処理を中断した後の復旧も一緒に試験してください。
