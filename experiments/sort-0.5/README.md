# v0.5.0 の列ソート比較

[当時の結果](../../docs/internal/reviews/v0.5.0-review-ja.md)を再現するための単発の分析です。対象は v0.5.0（2f47229），Python 3 と SQLite 3.37 以降を使います。測定時の SQLite は 3.53.1 です。

空いている場所に旧版のスキーマを展開し，ルートを引数に渡します。タグが手元にある環境で，リポジトリのルートから次を実行します。

```nu
let source = mktemp --directory
git archive v0.5.0 crates/reference-storage/src | tar -x -C $source
python3 -B experiments/sort-0.5/sort_probe.py $source
```

4 つの SQL ファイルを読み込み，メモリ上に 10 万件の架空文献を作ります。6 条件と索引変更後の 2 条件で 30 回の中央値・p95 を表示し，ID と順序が一致すれば最後に `Both alternative queries returned identical IDs and order` と出ます。実際のライブラリは開きません。継続測定には [現行の性能試験](../../docs/performance-ja.md)を使います。
