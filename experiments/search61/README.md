# 検索の実測値を読み直す

改修前の ce46206 と段階 5A〜5F の記録（f0c8e81）です。[条件と各試行の意味](../../docs/internal/reviews/research-5-maturity-results-ja.md)を先に確認してください。この調査では実行ログだけを保存しました。

Nushell で `open --raw experiments/search61/search.jsonl | from json --objects | group-by op | columns` を実行します。書誌，PDF 全文などの操作名が得られます。時間の比較では初回と再利用，改修前後を分けます。元の実測には実論文 150 件とベクトルが必要でした。ログの読み直しに実データは不要です。
