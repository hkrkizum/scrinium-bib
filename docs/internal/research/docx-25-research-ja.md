# Word を起動せずに引用を整形するための調査

## 読み書きの仕組み

[WordCraft](https://github.com/storytold/wordcraft) は独立したワードプロセッサーである。[wordcraft-docx](https://github.com/storytold/wordcraft/blob/main/crates/docx/src/lib.rs) は文書モデルを変換し，実際の読み書きを [craft-libs](https://github.com/storytold/craft-libs/tree/c09cc994ba803972cbf7ae7f0c911035a6f43ce4) に委ねる。調査対象は WordCraft 0.22.0 の Cargo.toml が固定する同リビジョンである。

| 候補 | 用途と確認点 |
| --- | --- |
| craft-docx | DOCX と書誌 XML を読み書きする。未知の要素を含む原稿で保持範囲を確認する |
| craft-wordmodel | 段落，文字位置，フィールド，文献を表現する。原稿の文字位置と XML の対応を検証する |
| craft-opc | ZIP 内の部品と関連を処理する。変更しない部品の保存，展開量の制限を確認する |
| wordcraft-zotero | Zotero から WordCraft を操作する接続例。Microsoft Word の実行中の選択や未保存原稿にはアクセスできない |

[ワークスペース](https://github.com/storytold/craft-libs/blob/c09cc994ba803972cbf7ae7f0c911035a6f43ce4/Cargo.toml) のライセンスは MIT または Apache-2.0。製品に組み込む場合は推移依存と権利表示，サイズも確認する。試験用の依存は本体から分離する。

## 既存の引用を壊さない条件

Scrinium は [Word 資料の Comments](../../../crates/reference-word/src/xml.rs) にライブラリと文献の識別子，書誌の変更を検出する情報を記録する。craft-docx の [読込](https://github.com/storytold/craft-libs/blob/c09cc994ba803972cbf7ae7f0c911035a6f43ce4/crates/docx/src/bibliography.rs#L155-L190) と [出力](https://github.com/storytold/craft-libs/blob/c09cc994ba803972cbf7ae7f0c911035a6f43ce4/crates/docx/src/write/bibliography.rs#L108-L207) にはこの項目が見当たらず，タグで同一視した資料はまとめられる。識別子が消えると，元のライブラリの引用として安全に再編集できない。読み書きの実測を採否の条件にする。

v0.8.0 の [reference-word-docx](../../../crates/reference-word-docx/src/lib.rs) は，試験アドインの引用フィールドを含む保存済み文書の検査，CSL による整形，Word 標準形式，投稿用複製の作成に対応する。仮引用を文献と照合してフィールドを作る工程を補い，既存の比較画面，書誌生成，重複判定，別名保存を再利用する。Word と LibreOffice の機能差は [既存調査](writer-24-research-ja.md) も参照。

## 執筆方法

執筆先を選び，文献をコピーして Word に `[@Aoki2024]` を貼る。複数件は `[@Aoki2024; @Reed2023]`，ページ指定は `[@Aoki2024, p. 145]` とする。保存で解析し，引用箇所と異なる文献数，照合できないキー，未使用文献を確認する。原稿から仮引用を消せば次の整形にも反映される。スタイルと表示を確認して別名で出力し，執筆は原本で続ける。投稿先へ渡す際には通常の文書プロパティにも注意する。
