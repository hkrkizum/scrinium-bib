# 英語論文 150 件で比較した E5 の大きさ・精度と BM25 の併用

**英語の質問では multilingual-E5-base FP32 が上位 10 件に正例の 94.17% を含めた。** 日本語の質問では small FP32 との差は 0.65 ポイントにとどまり，論文からの推薦では small FP32 が上回った。用途に合わせてモデル，精度，語句検索との併用を選べるようにする。[開発計画の段階 4](../plans/research-plan-ja.md) に反映した。large は候補に含むが，今回の実測範囲は base まで。

## 何を比較したか

[初回の 8 手法](research-specter-ja.md)に，BM25 と small FP32 の組合せ，base の FP32・INT8，それぞれと BM25 の組合せを加えた。[公開論文の標本](research-oa-ja.md)は精神医学，機械学習，運動生理学・生化学の各 50 件。2024 年の英語論文のタイトルと抄録を使った。**PDF 本文や根拠ページの検索精度はこの表から判断できない。**

[日英 18 主題の設問と暫定正例](../../../experiments/specter52/topics.json)を固定した。質問では同分野 50 件から検索し，推薦では正例の 62 論文を一つずつ起点にして自身を除いた同分野 49 件から主題の共通する論文を探した。採否の基準と正例は初回の検索前に AI が作成した。独立した専門家の判定は未実施。

各欄は **Recall@10 / nDCG@10** の平均を百分率で示す。前者は正例のうち上位 10 件に含まれた割合，後者は正例が先頭に近いほど高い指標。「＋」は両手法の上位 10 件を使い，各順位を 1 から数えて `1 / (60 + 順位)` を足した RRF。同点は論文 ID 順。候補がない手法も 0 点で集計した。

| 手法 | 英語で検索 | 日本語で検索 | 論文から推薦 |
| --- | ---: | ---: | ---: |
| BM25 | 77.87 / 69.48 | 0 / 0 | 63.74 / 48.08 |
| TF-IDF | 71.30 / 61.32 | 0 / 0 | 58.77 / 46.00 |
| LSA | 68.33 / 61.66 | 0 / 0 | 63.83 / 48.09 |
| SPECTER2 | 82.22 / 78.54 | 14.35 / 7.30 | 81.35 / 67.28 |
| BM25 ＋ SPECTER2 | 85.00 / 81.44 | 14.35 / 7.30 | **82.48 / 67.46** |
| E5 small INT8 | 87.31 / 83.47 | 80.00 / 67.42 | 79.81 / 64.12 |
| E5 small FP32 | 87.59 / 84.21 | 87.59 / 76.00 | 80.60 / 63.08 |
| BM25 ＋ small INT8 | 88.33 / 83.81 | 80.00 / 67.42 | 75.60 / 60.04 |
| BM25 ＋ small FP32 | 89.44 / 87.04 | 87.59 / 76.00 | 75.81 / 59.90 |
| E5 base INT8 | 86.94 / 82.87 | 76.02 / 66.73 | 76.68 / 62.51 |
| E5 base FP32 | **94.17 / 89.79** | **88.24 / 78.38** | 78.13 / 67.12 |
| BM25 ＋ base INT8 | 88.33 / 83.84 | 76.02 / 66.73 | 74.26 / 60.69 |
| BM25 ＋ base FP32 | 89.44 / 85.13 | **88.24 / 78.38** | 77.12 / 63.50 |

- **英語**　base FP32 は small FP32 に対し Recall@10 が 6 問で改善，11 問で同じ，1 問で低下した。1 主題ずつ集計から外しても平均差は ＋5.00〜＋8.43 ポイント。BM25 の併用で small FP32 は 1 問で改善したが，base FP32 は 4 問で低下し，改善はなかった。
- **日本語**　FP32 は INT8 に対して small で 7.59，base で 12.22 ポイント高い。一方，base FP32 と small FP32 の差は主題を一つ外すと −1.27〜＋2.65 ポイントに変わる。BM25 が各問で 0 件のため統合後もモデル単独と同順位だった。日本語の文献を検索した場合は別途確認が必要。
- **推薦**　BM25 と SPECTER2 の組合せが最も高かった。E5 base FP32 は small FP32 より正例を上位に並べる傾向がある一方で，上位 10 件に入った割合は小さかった。標本が小さく，主題を外した試験の幅は信頼区間ではない。

## CPU での負荷

Linux 共有環境，CPU 1 スレッド，1 件ずつ処理した。E5 は質問に `query: `，候補に `passage: `，推薦は両側に `query: ` を付け，マスク内の平均を L2 正規化した。最大 512 トークンで各版 31 件の抄録側の入力が打ち切られた。small は 384 次元，base は 768 次元。重みを INT8 にしてもベクトルは FP32 で保存した。

| E5 | 重み等 MiB | ピーク RSS MiB | 候補 150 件の実秒 | 質問の実時間中央値 ms 英 / 日 |
| --- | ---: | ---: | ---: | ---: |
| small INT8 | 129.16 | 539.55 | 65.31 | 19.89 / 17.22 |
| small FP32 | 464.77 | 1,149.70 | 205.09 | 33.72 / 30.13 |
| base INT8 | 282.07 | 782.98 | 119.39 | 32.74 / 32.02 |
| base FP32 | 1,074.93 | 2,125.33 | 315.59 | 102.42 / 164.29 |

重み等にはトークナイザーを含む。計時は起動後の初回測定で候補用ベクトルまたは質問を生成した時間。ファイル読込・照合，順位計算を除く。base では推薦用，候補用，質問用を別プロセスに分け，一部は他の推論と並行した。RSS は単一プロセスの最大値。共有環境の負荷や CPU 命令セットに左右されるため，アプリの常駐量や専有時の速度は別途測る。

## 再現と照合

[集計 JSON](../../../experiments/specter52/e5-results.json) に全 5 課題と分野別の成績，主題を除いた差，base の計測記録を残した。[初回の測定](../../../experiments/specter52/results.json) と照合できる。次の手順で保存済みベクトルから全手法の集計と主題ごとの差を再現した。base は別プロセスで再推論した質問ベクトルも各版 36 件すべてバイト単位で一致した。

配布した検証用 `Scrinium-Bib-E5-OA150.zip` を展開し，Python 3.12，NumPy 2.3.5，Nushell でリポジトリ直下から実行する。DB は研究用の独立したものを指定する。モデル，PDF，DB はリポジトリに含めない。

| 照合対象 | SHA-256 |
| --- | --- |
| ZIP | `727d26b44b3b735794b9ef7f6a12d1aba414bf087a7718c3edfd86bab30a45dc` |
| OA150-E5.sqlite3 | `c62b2cf45bd5b2eb503ba0522fff232d07135ac9ed5c6013ad118a0749acde61` |
| comparison.json | `596fbd9195de3e70f54ad611fe547687f4f21c84ca40e3533d8c941a97dd0bf7` |

```nu
let db = (input "OA150-E5.sqlite3: " | path expand)
cd experiments/specter52
with-env { OPENBLAS_NUM_THREADS: "1", OMP_NUM_THREADS: "1" } {
    python3 -B -m unittest
    python3 -B compare.py $db $db --extended
    python3 -B sensitivity.py $db --extended
}
```

推論から再現する場合は[初回の手順](research-specter-ja.md#標本の取得と埋め込みからやり直す)で新規に 3 モデルの埋め込みと質問再試行用 DB を作る。公式の [multilingual-E5-base ONNX 版](https://huggingface.co/intfloat/multilingual-e5-base/tree/d128750597153bb5987e10b1c3493a34e5a4502a/onnx)（MIT）の `model.onnx`，`model_qint8_avx512_vnni.onnx`，`tokenizer.json` を重みの親ディレクトリ直下の `base/` に置く。計測時の `base_runs` 内での相対パスは `e5/`。small と分けるため再現時は `base/` を使い，[encode.py](../../../experiments/specter52/encode.py) で同じハッシュを検査する。初回手順の `with-env` 内で `$repeat` の作成と検査が終わった後に以下を実行する。

```nu
for model in [e5-base-fp32 e5-base-int8] {
    for task in [query passage questions] {
        python3 -B encode.py $corpus $out $models $model $task
    }
    python3 -B encode.py $corpus $repeat $models $model questions
}
python3 -B compare.py $corpus $out --extended
python3 -B compare.py $corpus $out --extended --repeat $repeat
```
