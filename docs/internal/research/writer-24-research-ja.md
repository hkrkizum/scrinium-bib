# LibreOffice Writer と Word の引用を比較した予備検証

## 目的

Word をインストールできない Linux 上で，空の文書に繰り返し引用を挿入し，文献一覧を更新して再起動後の内容まで自動判定できるか調べた。比較対象は [Word COM の検証](../reviews/word-21-results-ja.md)と[合成 DOCX](../../../crates/scrinium-e2e/src/documents/manuscripts.rs)である。

## Writer 標準の引用で実測した結果

Linux 上で LibreOfficeDev 26.8.0.0.alpha0（2c87e51e），OpenJDK 21，[LibreOffice Java バインディング 25.2.3](https://repo.maven.apache.org/maven2/org/libreoffice/libreoffice/25.2.3/) を使用した。専用の一時プロファイルで Writer をヘッドレス起動し，Java から UNO を操作した。既存の利用者文書は開いていない。

1. 空の文書に [Bibliography フィールド](https://api.libreoffice.org/docs/idl/ref/servicecom_1_1sun_1_1star_1_1text_1_1textfield_1_1Bibliography.html)を挿入した。架空の A（Aster）と B（Birch）は著者 Kiri, Nao と年 2024 を共通にした。識別子の順は A，B，A とした。
2. 文末に文献一覧を作成して初回の生成を行い，続けて 2 回更新した。各段階で別名の ODT を保存した。
3. Writer を終了し，別プロセスで最後の ODT を開き直して保存した。表示を読み戻し，独立した Python 処理で ODT 内の `content.xml` を検査した。

| 検査時点 | 本文の識別子 | 文献一覧の数 | 一覧内の表題の出現数 |
| --- | --- | --- | --- |
| 初回生成 | A，B，A | 1 | Aster 1，Birch 1 |
| 1 回目の更新 | A，B，A | 1 | Aster 1，Birch 1 |
| 2 回目の更新 | A，B，A | 1 | Aster 1，Birch 1 |
| 再起動後 | A，B，A | 1 | Aster 1，Birch 1 |

この段階で検証できたのは Writer 標準機能と保存結果である。Scrinium の書誌処理と接続した試験は [v0.8.0 の合格条件](../plans/v0.8.x-plan-ja.md)で別に扱う。

## DOCX を介した場合

- 上記の ODT を Office Open XML Text 形式で保存すると，`CITATION` 3 個と `BIBLIOGRAPHY` 1 個が生成された。本文の表示は Aster，Birch，Aster に変わり，Word の資料を格納する `customXml` の書誌部品は出力されなかった。
- 反対に，Word 標準のフィールドと資料 2 件を入れた合成 DOCX を Writer で保存し直すと，フィールドコードと 2 件の資料は残った。表示には以前の値 `Old result` が残った。UNO からフィールドと索引の更新を 2 回指示しても，元の資料の表題 Cloud atlas，Rain atlas を使った一覧にはならなかった。

以上は上記バージョンと見本での観察であり，他の版や実際の Word 文書全般の互換性を保証しない。Word で発生した，別ライブラリ由来の未引用資料まで一覧に入る事象も，この試験だけでは判断できない。

## 設計への反映

引用位置の識別子と文献の識別子を分け，文書順，表示の組み立て，引用された文献の選択を Rust 側で共有する。Writer 側では [ReferenceMark](https://api.libreoffice.org/docs/idl/ref/servicecom_1_1sun_1_1star_1_1text_1_1ReferenceMark.html) で範囲を特定し，まず ODT で再起動後の保持を確かめる。Word の COM 操作や資料管理は Windows で独立に検証する。相互変換の結果だけで編集可能な引用として扱わない。

## v0.8.0 の自動試験で確認した結果

Writer 標準の引用を使った予備検証に続き，Scrinium の [Rust の整形処理](../../../crates/reference-citation/src/document.rs)と [UNO 操作](https://github.com/hkrkizum/scrinium-bib/blob/v0.9.0/tests/writer/WriterHost.java)を接続した。試験方法は[当時の開発者向けマニュアル](https://github.com/hkrkizum/scrinium-bib/blob/v0.9.0/docs/development-ja.md#libreoffice-writer-で引用から再起動までを確認する)を参照。

[見本文献](../../../tests/fixtures/references.json)の先頭 2 件は同じ著者，同じ年で表題が異なる。試験では A と同じ書誌情報を持つ別 ID の資料も用意し，引用しないまま残した。スタイルは組込みの NLM を使用した。

| 工程 | 照合方法 | Linux での結果 |
| --- | --- | --- |
| B1 | 1 件挿入するたびに文書全体と各参照マーク内の文字列を読み戻す | `(1)`，`(2)`，`(1)` が別々の位置に残った |
| B2 | 文献一覧を挿入し，同じ位置を 2 回書き換える | 3 回とも一覧は 1 つ。A と B が 1 件ずつあり，未引用の資料は含まれなかった |
| B3 | 保存して Writer を終了し，ODT の XML を検査してから別プロセスで読み取り専用で開く | 本文と 4 つの参照範囲が一致した。XML ではマークの順序も照合した |

上記の LibreOfficeDev では，文字列を設定してから参照マークを挿入する際，Writer が異常終了することがあった。短い文字列 `PHQ-9` でも再現した。文字列とマークの置換中に限り [XModel.lockControllers](https://api.libreoffice.org/docs/idl/ref/interfacecom_1_1sun_1_1star_1_1frame_1_1XModel.html) で表示の更新を保留し，例外時も解除するようにした。同じ見本文献で B1～B3 が 3 回連続で通った。Writer 内部の原因は未特定である。

[GitHub Actions の実行記録](https://github.com/hkrkizum/scrinium-bib/actions/runs/52401712551)では，Ubuntu 24.04 の LibreOffice 24.2.7.2 でもオフライン試験 11 件と B1～B3 が通り，プロセスの終了と一時ファイルの後片付けまで完了した。

この試験の対象はプレーンテキストと参照範囲の保持である。同じ文献が一覧に 2 件出たときや，保存後に同じ番号の参照マークだけが入れ替わったときに，試験が失敗することも[異常系のテスト](https://github.com/hkrkizum/scrinium-bib/blob/v0.9.0/tests/writer/test_journey.py)で確認した。実際の原稿の編集と拡張機能の導入は[後続の実装](../plans/v0.8.x-plan-ja.md)に含める。
