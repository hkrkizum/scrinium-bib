# 5G 追加調査の再現手順

対象は scrinium-bib の 8025f8d。[選定案](../../research-5-inference-decision-ja.md) を先に参照してください。実験専用で，リポジトリのファイル，モデル，コーパスを書き換えません。コードは測定時のスクリプトからパス指定を環境変数に変更しました。データと重みは含みません。

1. リポジトリのルートを作業ディレクトリにします。測定時は Python 3.12，tokenizers 0.22.2，onnxruntime 1.23.2，NumPy 2.3.5。比較コードは docs/internal/probes/specter52 と crates/scrinium-bib/embedding.py を直接読みます。
2. 環境変数 OA_DB に [公開論文 150 件の評価 DB](https://github.com/hkrkizum/scrinium-bib/blob/8025f8d/docs/internal/research-oa-ja.md) の corpus.sqlite3 の絶対パス，E5_DIR に E5-small の指定版の tokenizer.json と AVX-512 VNNI 向け量子化モデルを保存したディレクトリを指定します。モデルのファイル名は model.onnx です。公式リビジョンは 614241f622f53c4eeff9890bdc4f31cfecc418b3。INT8 の SHA-256 は dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88。実行中の DB は使用せず静止したコピーを使ってください。
3. TOKENIZERS_PARALLELISM=false，OPENBLAS_NUM_THREADS=1 を設定し，仮想環境の Python で次を実行します。

```sh
python3 -I -B /path/to/lengths.py
python3 -I -B /path/to/int8.py
```

lengths.txt と int8.txt は実行記録です。lengths.txt の False は入力順，True は長さ順，relative attention は Σ(B×Lmax²) / Σ(Li²) の見積もりです。int8.txt の trial 0 は単件，1 は入力順 4 件，2 は長さ順 4 件。後者 2 つは実験用インスタンス内でのみバッチサイズとパディングを変更します。時間は 1 回ずつの参考値です。

