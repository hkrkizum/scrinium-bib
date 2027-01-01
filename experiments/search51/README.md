# 架空の文献で検索を比較する

記録は 21ffdc8。Python 3.12 で `python3 -B experiments/search51/probe.py bm25 100` を実行します。[固定した文献と質問](cases.json)から 100 件を作り，12 問の検索を測定します。標準出力の JSON で順位とページの正しさ，所要時間を確認します。

[測定結果](results.jsonl)には TF-IDF と LSA も含みます。[モデルによる追加測定](e5-results.jsonl)には別途 E5 のファイルが必要です。[依存物と各方式の測り方](../../docs/internal/research/research-search-ja.md)を参照してください。
