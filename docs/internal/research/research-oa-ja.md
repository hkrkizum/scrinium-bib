# 検索評価用の英語オープンアクセス論文 150 件

2026 年 12 月 31 日（UTC）に，精神医学，機械学習，運動生理学・生化学から **各 50 件の異なる原著 PDF** を取得した。タイトル，抄録，本文，索引語を実際の論文から取り出して SQLite に保存した。評価用の独立した DB であり，利用者のライブラリや検索履歴は使っていない。

| 分野 | 抽出対象 | 調査 | 採用 | PDF バイト数 | ページ数 | MeSH あり | キーワードあり |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 精神医学 | 2,357 | 50 | 50 | 72,859,271 | 536 | 23 | 42 |
| 機械学習 | 2,309 | 51 | 50 | 175,237,583 | 857 | 34 | 21 |
| 運動生理学・生化学 | 994 | 51 | 50 | 143,170,616 | 733 | 32 | 41 |
| 合計 | 5,660 | 152 | 150 | 391,267,470 | 2,126 | 89 | 104 |

抽出対象の合計は分野間の重なりを含みうる。採用分は DOI，PMCID，PDF の SHA-256 がそれぞれ 150 種類あり，タイトル，抄録にも完全一致の重複がない。ページごとの抽出結果は計 9,033,660 文字。空のページはなかった。

## 選び方と限界

[Europe PMC の検索 API](https://europepmc.org/RestfulWebService) で初出日が 2024 年，英語，研究論文，抄録と PDF あり，オープンアクセス，CC BY という共通条件を指定した。分野ごとに次の条件を加えた。[取得処理](../../../experiments/oa52/corpus.py)の `QUERIES` と `FILTER` に検索式がある。

- **精神医学**　Frontiers in Psychiatry，BMC Psychiatry，Translational Psychiatry，BJPsych Open，Psychiatry Research を対象にした。心理的要因，予防，教育や臨床に関する研究も含む。
- **機械学習**　計算機科学や応用研究の 6 誌で，題名に machine learning，deep learning または neural network の単数形・複数形を含むもの。医療を含む応用研究が多い。機械学習の主要国際会議の代表標本とはいえない。
- **運動生理学・生化学**　題名に exercise または筋力・インターバル・持久力・身体トレーニングを示す語句，抄録に筋，糖，酸素，代謝，乳酸，持久力，酸化，ミトコンドリア，生理に関する語のいずれかを求めた。予備抽出では aerobic のみで触媒による酸化なども混入したため，その条件を取り除いて全件を抽出し直した。

全件の PMCID を取得して分野内で重複を取り除いた。`scrinium-oa52-v1/分野名/PMCID` の SHA-256 の昇順を固定した疑似乱数順に使い，資格を満たすものから 50 件ずつ採用した。分野名は順に `psychiatry`，`machine_learning`，`exercise`。同一論文が他分野で既に採用済みなら飛ばす。分野のラベルは収集経路を示し，検索に対する個別の適合判定を保証しない。例として，精神疾患の運動療法や機械学習による診断には複数分野の関連がある。

[PMC Open Access Subset](https://pmc.ncbi.nlm.nih.gov/tools/openftlist/) の公開 S3 から版 1 の原本を取得した。アーカイブの PMCID，DOI，ライセンス，撤回フラグ，PDF の配信元のチェックサムを照合した。抄録は 120 文字以上，PDF は 20 MiB 以下，抽出本文は 1,200 文字以上で，先頭 2 ページ以内に DOI があることを条件とした。機械学習の 35 位（PMC11548320）は容量制限，運動の 36 位（PMC10849678）は冒頭の DOI を確認できず除外した。この条件で，大きな論文やスキャン画像の多い資料が除外されやすい。

## 保存内容と権利

- `corpus.sqlite3` の `papers` は ID，分野，タイトル，抄録，著者，誌名，日付，識別子，JSON 配列のキーワードと MeSH，PDF 相対パス，原本 URL，ハッシュなどを保持する。`pages` は論文 ID と 1 始まりの物理ページ番号ごとの本文，`attempts` は調査順位と採否。`pdf/` に原本をそのまま置く。
- [権利情報の取得処理](../../../experiments/oa52/attribute.py)で，論文ごとの著者，題名，DOI，出典，変更内容，JATS のライセンス表記と URL，原文にある場合は著作権表示を `attribution.jsonl` に保存した。[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) が 149 件，[CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) が 1 件。図表など第三者の権利条件は各原本でも確認する。
- [標本一覧](../../../experiments/oa52/sample.csv)は採用した ID，分野，順位，PMCID，PDF と検索入力の各 SHA-256 を収める。入力のハッシュは整形済みタイトル，抄録，キーワード配列の文字列，MeSH 配列の文字列をこの順で JSON 化して求めた。PDF，本文，DB はリポジトリの外に保存する。

## 再現手順

Python 3.12 と Poppler 25.03.0 の `pdftotext`，`pdfinfo` を使用した。空の出力先で，リポジトリのルートから次を実行する。2，3 番目のコマンドは公開 API と S3 に接続する。

```sh
python3 -B -m unittest discover -s experiments/oa52
python3 -B experiments/oa52/corpus.py --snapshot ../scrinium-oa52
python3 -B experiments/oa52/attribute.py ../scrinium-oa52
python3 -B experiments/oa52/verify.py ../scrinium-oa52
```

`--snapshot` は標本一覧を固定し，原本や検索入力が変わった場合は停止する。候補から抽出し直す場合は別の空の出力先でこの指定を省く。候補集合と検索式が分野別の JSON に残る。再索引やライセンス変更で候補が変わることがある。

[オフライン検査](../../../experiments/oa52/verify.py)は SQLite の整合性と外部キーを調べ，標本一覧，出典表示，PDF のハッシュを突き合わせる。さらに各原本を読み直し，ページ数と全ページの抽出文字列を DB と照合する。抽出には Poppler を使っており，製品の Hayro の抽出品質や OCR の評価は含まない。
