# テーマ分類と選別の優先順位

記録は c0d5e52。Rust と Python 3.12 で `python3 -B experiments/atlas57/atlas.py --timings` を実行します。現行のドメインと[試作用コード](probe.rs.in)を一時ディレクトリでコンパイルし，100〜10,000 件の合成入力で処理時間と採点数を表示します。

[分野別の評価](../../docs/internal/research/research-5-evaluation-ja.md#再現方法)には [OA150](../oa-library52/README.md) の閉じたライブラリと E5-small INT8 のベクトルが必要です。`--library` で DB を指定し，標準出力を[保存した指標](results.json)と照合します。
