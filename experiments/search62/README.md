# Candle と ONNX Runtime の比較

測定記録は 8025f8d。Linux，Python 3 と NumPy に加え，[測定時のモデルと ONNX 環境](../../docs/internal/reviews/research-5-candle-results-ja.md#実装と再測定)，デスクトップの実行ファイル，[公開論文 DB](../oa52/README.md)を用意します。

`python3 -I -B experiments/search62/measure.py /path/to/scrinium-bib /path/to/models /path/to/corpus.sqlite3 --order candle fp32 int8` を実行します。数値差と上位 10 件の一致数を[ワーカーの結果](workers.jsonl)と比べます。[検索サービスの測定](services.jsonl)は別に実施した記録です。
