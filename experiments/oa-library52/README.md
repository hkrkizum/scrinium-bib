# 3 研究のバックアップを検証する

記録は e7e0717。Rust，Python 3.12 と [OA150 の取得済み資料](../oa52/README.md)を使います。出力先は標本ディレクトリの外で，まだ存在しない場所を選びます。

`python3 -B experiments/oa-library52/run.py ../scrinium-oa52 ../scrinium-oa52-library` で権利情報と PDF を照合し，[Rust の生成処理](probe.rs.in)をコンパイルして単体試験と復元検査を行います。出力先に完全バックアップができます。[利用方法](../../docs/internal/research/research-oa-library-ja.md)を参照してください。
