# 検索モデルの切り替え試験

記録は 75aa2a3。Python 3，onnx 1.24.0 と tokenizers 0.22.2 を使います。[固定語彙と重み](fixture.py)から 5 次元の合成モデルを作ります。存在しないディレクトリを指定して `python3 -I -B experiments/discovery56/fixture.py ../tiny5` を実行します。

出力は `model.onnx`，`tokenizer.json` と両方の SHA-256 を記載した `model.toml` です。[検索と再開の確認](../../docs/internal/research/research-4-onnx-ja.md)で使います。
