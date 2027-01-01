# 5G 追加調査の再現手順

対象は scrinium-bib の 8025f8d。[選定案](../../docs/internal/research/research-5-inference-decision-ja.md) を先に参照してください。実験専用で，リポジトリのファイル，モデル，コーパスを書き換えません。コードは測定時のスクリプトからパス指定を環境変数に変更しました。データと重みは含みません。

1. リポジトリのルートを作業ディレクトリにします。測定時は Python 3.12，tokenizers 0.22.2，onnxruntime 1.23.2，NumPy 2.3.5。比較コードは experiments/specter52 と crates/reference-runtime/embedding.py を直接読みます。
2. 環境変数 OA_DB に [公開論文 150 件の評価 DB](https://github.com/hkrkizum/scrinium-bib/blob/8025f8d/docs/internal/research-oa-ja.md) の corpus.sqlite3 の絶対パス，E5_DIR に E5-small の指定版の tokenizer.json と AVX-512 VNNI 向け量子化モデルを保存したディレクトリを指定します。モデルのファイル名は model.onnx です。公式リビジョンは 614241f622f53c4eeff9890bdc4f31cfecc418b3。INT8 の SHA-256 は dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88。実行中の DB は使用せず静止したコピーを使ってください。
3. TOKENIZERS_PARALLELISM=false，OPENBLAS_NUM_THREADS=1 を設定し，仮想環境の Python で次を実行します。

```sh
python3 -I -B /path/to/lengths.py
python3 -I -B /path/to/int8.py
```

lengths.txt と int8.txt は実行記録です。lengths.txt の False は入力順，True は長さ順，relative attention は Σ(B×Lmax²) / Σ(Li²) の見積もりです。int8.txt の trial 0 は単件，1 は入力順 4 件，2 は長さ順 4 件。後者 2 つは実験用インスタンス内でのみバッチサイズとパディングを変更します。時間は 1 回ずつの参考値です。


## 実装後の比較

Linux の /proc を利用する。前節の動的量子化実験とは別のディレクトリに，同じリビジョンの tokenizer.json，model.safetensors，model.onnx（FP32），model_qint8_avx512_vnni.onnx（INT8）を配置する。実行時に各ワーカーが SHA-256 を照合する。書誌が同じ順序であることが必要なので，すべての実行で同じ読み取り専用 DB を使う。論文・モデル・保存したベクトルはリポジトリに含めない。

```sh
P=experiments/inference64
M=crates/inference-compare/Cargo.toml
export OPENBLAS_NUM_THREADS=1 TOKENIZERS_PARALLELISM=false
python3 -B "$P/test_bench.py"
python3 -B "$P/bench.py" ort32 fp32 "$OA_DB" "$E5_DIR" --batch 1 --save /tmp/ort32.npy --pdf
python3 -B "$P/bench.py" ort8 int8 "$OA_DB" "$E5_DIR" --batch 1 --save /tmp/ort8.npy --pdf
cargo build --release --locked --manifest-path "$M" --no-default-features --features rten
BIN=crates/inference-compare/target/release/inference-compare
python3 -B "$P/bench.py" rten32 fp32 "$OA_DB" "$E5_DIR" --binary "$BIN" --backend rten --batch 4 --reference /tmp/ort32.npy --save /tmp/rten32.npy --mixed --pdf
python3 -B "$P/rankings.py" "$OA_DB" /tmp/ort32.npy /tmp/rten32.npy /tmp/ort8.npy
```

CARGO_TARGET_DIR を指定した場合は BIN をビルド先に合わせる。ワーカーは標準入力で設定とテキストを受け取る。比較対象を切り替えるごとに Cargo の feature を一つだけ指定して作り直す。製品は通常のデスクトップを使用する。

| 対象 | feature | --backend | 重みの引数 |
| --- | --- | --- | --- |
| 製品の Candle | library（scrinium-bib） | candle | candle |
| RTen | rten | rten | fp32 または int8 |
| tract | tract | tract | fp32 または int8 |
| Rust＋ORT 静的リンク | ort-static | ort | fp32 または int8 |
| Rust＋ORT 共有ライブラリ | ort-dynamic | ort-dynamic | fp32 または int8 |
| Burn Flex | flex | flex | candle |
| Burn wgpu | gpu | gpu | candle |

- candle は SafeTensors の入力形式も示す。計測したエンジンは起動応答の backend で確認する。INT8 は必ず --batch 1 とする。--reference は同じ精度の基準を指定し，186 行の最小コサイン類似度が 0.9999 以下なら停止する。異なる世代として独立に評価するときだけ省略し，rankings.py で別途差を報告する。
- --pdf は全断片，--sample は各論文の中央の 1 断片のみ。両方指定しても別に集計する。--mixed は順序を逆転した短文と長文を単件結果と照合する。標準出力が JSON Lines，標準エラー出力が進捗。時刻にはプロセス間通信を含む。計測を再現するときはビルドを済ませ，ほかの負荷を避けて繰り返す。
- ort-dynamic は実験者が信頼する ORT 1.23.2 の共有ライブラリの絶対パスを ORT_DYLIB_PATH で指定する。Linux では libstdc++.so.6 も必要。静的版は API 1.24 を使用するため同時に有効にしない。
- GPU は SCRINIUM_GPU_KIND で discrete（既定）または integrated を選ぶ。物理 GPU が利用できない場合は失敗とする。上限超過を事前に予測できる場合だけ小分けにする。実際の割当失敗，デバイス切断，応答停止の結果を CPU 計測と混ぜない。
- ベクトル保存だけを比較するには，TMPDIR を実際に評価したいファイルシステムに設定し，cargo test --locked -p reference-storage --test vectors measure_vector_checkpoints -- --ignored --nocapture を実行する。DB は一時ディレクトリに作成する。

### バッチ幅の単独試験

前節の bench.py コマンドで --pdf，--mixed，--reference，--save を取り除き，--sweep を指定する。FP32 は --batch 16，INT8 は --batch 1。起動後，検索語 36 件を 1 件ずつ処理してから，先頭 16 論文の中央の断片を各 1 件，合計 16 件で測定する。FP32 の要求幅は 1，4，8，16 の順，逆順，正順の 3 周。実際の forward はエンジン内でさらに分割される場合がある。初回の単件出力に対する cos を毎回確認する。検索順位の判定には前節の全件試験を使う。

### 全行の入力照合

Python 版の tokenizers で作った特殊トークン込みの ID を，Rust の比較クレートが推論時に使うトークナイザーと突き合わせる。現行の Candle も同じ重みハッシュ，ライブラリ版，切詰め規則で，パディングを後から付ける。本文を含む一時ファイルは外部に共有せず，実行終了時に削除する。

```sh
export OA_DB E5_DIR
python3 -B experiments/inference64/token_ids.py
```

### 記録の読み方

- results.jsonl は全件測定，solo.jsonl はビルドや別エンジンの推論との重複を避けた書誌・各論文の中央断片の測定。後者は --pdf の代わりに --sample --mixed を指定し，FP32 は --batch 4，INT8 は --batch 1。--reference は同じエンジンの全件測定で出力した 186 行を使う。
- rankings.jsonl は全件測定で保存した 186 行の比較。上位 10 件の順序一致が order，集合一致が set，首位一致が first。初回の動的 INT8 は単件でも互換性条件を満たさない場合があるため別世代で測った。
- sweep.jsonl は単独のバッチ幅試験。エンジン名は測定を通して共通で，candle4 の 4 は試験名の一部。各送信の要求幅は requested，設定した上限は batch。時刻の単位は ms，メモリは MiB。
- reverse.jsonl は sweep.jsonl と同じオプションで起動順を逆転した実行。最初の順序は ort32，ort8，candle4，rten32，rten8own，flex32，tract32，tract8，bridge32，bridge8。起動と検索語の統計は solo，sweep，reverse の中央値。幅ごとの統計は sweep と reverse の合計 6 回の中央値。
- [比較結果と採用案](../../docs/internal/reviews/research-5-inference-results-ja.md)に測定名とエンジン名の対応，実行環境，対象とした範囲を記載した。
