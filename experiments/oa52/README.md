# 研究評価用の標本を再現する

記録は c2e0517。Python 3.12 と Poppler の pdfinfo，pdftotext を使います。[標本一覧](sample.csv)を固定し，[再現手順](../../docs/internal/research/research-oa-ja.md#再現手順)で論文と権利情報を新しい出力先に取得します。Europe PMC と S3 への接続が必要です。

`python3 -B experiments/oa52/verify.py ../scrinium-oa52` は手元の 150 件の PDF，権利情報，コーパス DB を照合し，件数，ページ数，文字数を表示します。[評価用 DB の生成](package_db.py)では別途 [SPECTER2 と E5 の埋め込み](../specter52/README.md)と主題の一覧が必要です。
