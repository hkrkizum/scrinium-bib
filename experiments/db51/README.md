# 絞り込み検索と復旧の比較

記録は be79fac。[再現手順](../../docs/internal/research/research-db-ja.md#再現)に従い，Linux 用 DuckDB 2.0.1 のライブラリを照合し，環境変数を指定します。Rust と Nushell が必要です。初回は Cargo の依存取得も必要です。

`nu --no-config-file experiments/db51/run.nu` は [Rust のひな型](probe.rs.in)を一時プロジェクトに配置してテストし，100〜10,000 件の合成入力を生成します。3 方式の順序を周ごとに入れ替え，3 周分を標準出力に書きます。[保存済みの CSV](results.csv) と同じ 216 行の結果と見出しを確認します。
