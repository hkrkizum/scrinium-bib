# 日英検索，推薦と感度分析

記録は 72ac4e1。Python 3.12 と NumPy 2.3.5 で，論文と埋め込みを統合した評価 DB を使います。DB と[主題一覧](topics.json)は同じ標本が必要です。[評価 DB の作り方](../../docs/internal/research/research-specter-ja.md#再実行)にはモデル，ライブラリと重みの版を記載しています。

`python3 -B experiments/specter52/sensitivity.py ../scrinium-oa52/evaluation.sqlite3` は標本内の順位を再計算し，[保存した成績](results.json)と照合して方式間の差を表示します。[モデルのサイズと精度の比較](../../docs/internal/research/research-e5-ja.md)には追加の重みが必要です。
