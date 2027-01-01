# WordCraft と Scrinium の DOCX 往復試験

## 採否

製品では既存の XML 部分更新を採用する。WordCraft の DOCX 処理を比較用ツールに限定した。調査した版では，表示文字列，引用命令，資料タグと表題，埋め込み PNG がすべて一致しても，書誌の識別情報が 2 件とも失われた。Scrinium で再読込すると `Foreign` となり，安全に編集を続けられない。表題や著者名から所有関係を推測して補う処理は行わない。

結果は試験した文書と固定リビジョンに限る。採用を再検討する際は，`b:Comments` の保持と Scrinium での再読込の両方を確認する。

## 試験条件

[調査対象](../research/docx-25-research-ja.md)のうち，WordCraft 0.22.0 が使う [craft-docx](https://github.com/storytold/craft-libs/tree/c09cc994ba803972cbf7ae7f0c911035a6f43ce4/crates/docx) を Linux x86-64 でビルドした。比較対象は Scrinium Bib v0.8.0 の `reference-word-docx`。前者は `read` と `write` で文書モデルを介して再構成し，後者は `Document::open` と `word_standard_copy` で所有関係を検証して各部品を複製する。どちらも引用を変更しない場合の比較である。

[既存の試験用原稿](../../../crates/scrinium-e2e/src/documents/manuscripts.rs)に，書式で分割した仮引用を含む日英混在の段落と，埋め込み PNG を加えた。引用フィールドは A，B，A，A と B のグループの計 4 箇所。文献一覧は 1 箇所で，2 件の書誌にはそれぞれ `b:Comments` に Scrinium の識別情報が入っている。実在の原稿や個人のライブラリは使っていない。

[比較プログラム](../../../crates/scrinium-e2e/src/documents/comparison.rs)は各出力を独立に展開し，段落の表示文字列，フィールド命令，資料タグと表題，タグと識別情報，図の数と画像データを入力と照合する。さらに Scrinium でも再度開いて Word 標準版を作成できるか検査する。識別情報だけが落ちた例と，表題だけが変化した例を検出する[単体テスト](../../../crates/scrinium-e2e/src/documents/comparison.rs)を用意した。

## 結果

| 処理 | 追加段落 | 実行ファイル（B） | 入力（B） | 出力（B） | 最大常駐量（KiB） | 一致部品 | 識別情報 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Scrinium | 1 | 1,476,352 | 2,933 | 2,952 | 3,360 | 8/8 | 2/2 |
| craft-docx | 1 | 5,417,504 | 2,933 | 8,712 | 7,584 | 1/8 | 0/2 |
| Scrinium | 1,000 | 1,476,352 | 3,431 | 3,907 | 4,104 | 8/8 | 2/2 |
| craft-docx | 1,000 | 5,417,504 | 3,431 | 10,116 | 10,844 | 1/8 | 0/2 |

一致部品は，入力に含まれる ZIP 内の各部品について，同名の展開後バイト列が完全に一致した件数を示す。XML の名前空間の付け替えや空白の違いも不一致として数えるため，これだけで機能の欠損は判断できない。識別情報は資料タグと `b:Comments` の組で別途判定した。

## 再現手順

リポジトリのルートで開発シェルに入り，以下を実行する。比較ツールは独立した Cargo ワークスペースで，本体と CI にこのビルドは不要である。

```sh
python3 -B -m unittest discover -s crates/docx-compare
cargo build --locked --release --bins --manifest-path crates/docx-compare/Cargo.toml
cargo run --locked -p scrinium-e2e --bin desktop-qa -- docx-compare crates/docx-compare/target/release
```

`CARGO_TARGET_DIR` を設定している場合は，最後の引数にその下の `release` ディレクトリを指定する。基準版と同じ条件にする場合は v0.8.0 の作業ツリーに `crates/docx-compare` を複製して実行する。

## 測定範囲

Rust 1.100.1，Python 3.14.10，最適化レベル 1，シンボル除去あり。処理ごとに独立した実行ファイルを起動し，終了直前の `/proc/self/status` の `VmHWM` を 3 回測って中央値を採用した。メモリは各プログラムのプロセス全体の最大常駐量である。サイズは比較用バイナリの値で，本体に追加した場合の増分やアイドル時の使用量は測っていない。Microsoft Word 実機の表示，組版，フィールド再計算もこの試験の範囲外である。
