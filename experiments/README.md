# 比較実験の再現と記録

各手順はリポジトリのルートから実行します。手順のコミットは測定対象または記録の出典です。現在の配置は[移行表](../qa/docs-migration-77.tsv)で確認できます。結果を保存する場合はリポジトリの外に新しい出力先を作ってください。原本の PDF，評価 DB，モデル本体，利用者の設定は登録しません。

## 実験を選ぶ

| 手順 | 確認すること | 報告書 |
| --- | --- | --- |
| [db51](db51/README.md) | SQLite，DuckDB，併用時の復旧と検索 | [データベースの選定](../docs/internal/research/research-db-ja.md) |
| [pdf51](pdf51/README.md) | 合字，段組み，ページの抽出 | [原文と位置](../docs/internal/research/research-pdf-ja.md) |
| [search51](search51/README.md) | 合成データによる日英検索 | [順位と根拠](../docs/internal/research/research-search-ja.md) |
| [oa52](oa52/README.md) | 公開論文 150 件の抽出と照合 | [選定と権利](../docs/internal/research/research-oa-ja.md) |
| [oa-library52](oa-library52/README.md) | 3 研究を含むバックアップの生成と復元 | [試用方法](../docs/internal/research/research-oa-library-ja.md) |
| [specter52](specter52/README.md) | 類似文献推薦，検索と感度分析 | [SPECTER2 と E5](../docs/internal/research/research-specter-ja.md) |
| [discovery56](discovery56/README.md) | 合成モデルで検索条件を切り替える | [ONNX の検証](../docs/internal/research/research-4-onnx-ja.md) |
| [atlas57](atlas57/README.md) | テーマのまとまりと選別の優先順位 | [評価方法](../docs/internal/research/research-5-evaluation-ja.md) |
| [search61](search61/README.md) | 改修前後の応答と資源の変化 | [段階 5A〜5F](../docs/internal/reviews/research-5-maturity-results-ja.md) |
| [search62](search62/README.md) | CPU 推論と検索の事前準備 | [段階 5G](../docs/internal/reviews/research-5-candle-results-ja.md) |
| [inference64](inference64/README.md) | エンジン，精度，バッチ幅と検索順位 | [推論方式の比較](../docs/internal/reviews/research-5-inference-results-ja.md) |

[旧スキーマの並べ替え](sort-0.5/README.md)，[PDFium と Hayro](pdf-17/README.md)，[v0.11.0](review-36/README.md)，[v0.11.1](review-37/README.md)，[v0.11.4](review-48/README.md) の測定記録も出典ごとに保管しています。継続測定と基準値の更新には[性能試験](../docs/performance-ja.md)を使います。

## 外部資産がなくても確認できる範囲

デスクトップ用の Nix 環境で `mise run test:experiments` を実行します。各実験の `test_*.py` を別々のプロセスで検出し，合格数とスキップ数を表示します。Python の標準ライブラリと NumPy を使います。LSA の 1 件は scikit-learn がある環境で実行できます。実論文の再収集やモデルの推論は個別手順から実行してください。

Rust のひな型は製品のビルド対象に含めません。オフライン試験では構文を検査し，DB と PDF の一時プロジェクトの生成，Atlas のコンパイルと入力不足時の停止を確認します。OA 用のひな型を含め，個別手順では実験時にコンパイルします。
