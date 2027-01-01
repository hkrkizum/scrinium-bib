# Scrinium Bib　書誌項目と文献タイプの比較

[実装計画に戻る](../plans/scrinium-plan-ja.md)　／　対象は EndNote 2025 macOS の既定表，Zotero 公開スキーマ v42，Mendeley 開発資料，PubMed の書式表，Google Scholar の公開ヘルプと出力例。

**判断の要点**　利用者が選ぶ文献タイプ，提供元が付けた分類，利用者の整理用タグは別に扱う。たとえば 1 本の雑誌論文に研究助成の区分や複数の MeSH が付いても，論文は 1 件のままである。取込ファイルにない項目を推測で補わない。

## 1　調査で確認した違い

| 調査先 | 公開資料で確認できること | Scrinium Bib での扱い |
| --- | --- | --- |
| [PubMed のタグ表](https://pubmed.ncbi.nlm.nih.gov/help/#pubmed-format) | 確認時の表は 90 タグ。任意項目や繰り返しがあり，テキストと NBIB で出力できる | 改行継続と反復を別々に解釈する。正式名，略記，所属，語彙の出所を保つ |
| [Google Scholar の引用出力](https://scholar.google.com/intl/en/scholar/help.html#export) | 検索結果から BibTeX，EndNote，RefMan，RefWorks を選べる。[プロフィール](https://scholar.google.com/intl/en/scholar/citations.html)の出力には CSV もある | 今回は利用者が保存した BibTeX を扱う。サービスへの自動アクセスは行わない |
| [EndNote の種別一覧](https://docs.endnote.com/docs/endnote/2025/macos/v1/content/17reftypes/reference_types_tables/reference_types_and_fields.htm#h1) | 名前のある 54 種，未使用 3 枠，別途 Generic。[設定で各欄を変更できる](https://docs.endnote.com/docs/endnote/2025/macos/v1/content/17reftypes/ref_types.htm#h1) | 元のタイプと項目の位置・名称を残す。既定表と利用者の設定が異なる可能性をプレビューで示す |
| [Zotero のスキーマ](https://api.zotero.org/schema) | 40 エントリから注釈・添付・メモを除いた書誌 37 種。書誌の項目名は重複を除くと 121 個，関与者の役割は 37 種 | タイプごとの欄と関与者の役割を定義する。添付，メモ，注釈は文献タイプ数に加えない |
| [Mendeley Documents API](https://dev.mendeley.com/methods#documents) | 20 種と基本属性・[追加属性](https://dev.mendeley.com/methods#additional-document-attributes)。著者キーワードと利用者タグを別々に持つ | [デスクトップ版の出力](https://www.mendeley.com/guides/mendeley-reference-manager/08-exporting-references)は BibTeX，EndNote XML，RIS。出力は書誌情報であり，添付実体の移行は別に確認する |

上の数値は公開資料に基づく比較である。各アプリの全項目が 4 形式から復元できるという意味ではない。今回調査したのは公開資料と提示例で，実製品からの移行試験は実装後に行う。

## 2　提示された NBIB をどう扱うか

PMID `33228965` の例を読み取り条件に使う。リポジトリに入れる自動試験データは同じ構造の合成文献にする。

| 元の情報 | 期待する挙動 |
| --- | --- |
| FAU，AU，AD | 10 人を著者順に表示する。正式名と略記を合わせて 20 人に増やさない。所属を対応する著者に関連付け，複数行と原文を保持する。対応が不明な所属は保留する |
| DP，DEP，PHST | 冊子発行 2021-01-01，電子公開 2020-11-20，原稿の受付・受理などの履歴 5 行を区別する。出版年は 2021 年。入力にない精度で日付を埋めない |
| JT，TA，JID，IS | 正式誌名，略誌名，先頭ゼロを含む NLM ID，Electronic と Linking の ISSN 2 件を別々に持つ。Linking を紙版と決めつけない |
| VI，PG，LID，AID | 巻 534，頁 610–616，PII と DOI を保存する。LID と AID に同じ DOI があれば検索上は 1 個にまとめ，両方の元タグをたどれるようにする |
| PT，MH，OT，RN | PT 2 件，MeSH 22 件，キーワード 5 件，物質等 7 件。MeSH の主要トピック記号と副標目を保ち，個人タグと混ぜない |
| TI，AB，CI，COIS，SO | 継続行は本文として結合できるようにし，原表記も残す。抄録，著作権，利益相反，引用表示原文をそれぞれ参照できるようにする |

### PubMed の全タグを実装時に照合するための分類

以下は [NLM の書式表](https://pubmed.ncbi.nlm.nih.gov/help/#pubmed-format) に掲載された 90 タグを本計画の用途で分類したもの。表の `COI` と，[検索ヘルプ](https://pubmed.ncbi.nlm.nih.gov/help/#cois)および提示例の `COIS` の両方を試す。未知のタグも元の綴りと順序を保つ。

| 用途 | タグ | 保持する内容 |
| --- | --- | --- |
| 書誌・巻号・出版元 | `TI`，`TT`，`BTI`，`CTI`，`VTI`，`CP`，`EN`，`PB`，`PL`，`VI`，`IP`，`PG`，`SO` | 原題，翻字，書名，巻題，章，版，掲載頁，書誌の表示原文を分ける |
| 人・組織と役割 | `FAU`，`AU`，`CN`，`AUID`，`AD`，`FED`，`ED`，`FIR`，`IR`，`IRAD`，`FPS`，`PS` | 正式名・略記・団体，識別子，所属，編者，研究者，主題としての人物を区別する |
| 誌名と番号 | `JT`，`TA`，`JID`，`IS`，`ISBN` | 正式誌名・略誌名，NLM ID，ISSN の種別と複数値，ISBN を保持する |
| 文献識別子 | `PMID`，`PMC`，`MID`，`OID`，`LID`，`AID`，`SI` | 名前空間と原表記を保持する。DOI・PII はタグと末尾の種別で解釈する |
| 出版日・出版状態 | `DP`，`DEP`，`PHST`，`PST` | 年月・季節・日付の精度を保持する。投稿・受理などの履歴は複数行を許す |
| 抄録・言語・権利 | `AB`，`OAB`，`OABL`，`LA`，`CI`，`OCI`，`COI` | 主抄録・別言語の抄録と権利・利益相反を分ける。実例の COIS も認識する |
| 索引語・資金・分類 | `PT`，`MH`，`OT`，`OTO`，`RN`，`NM`，`GS`，`GR`，`SB`，`SFM` | 出版物特性，MeSH，キーワードと提供者，物質・登録番号，遺伝子，助成，サブセット |
| 関連資料・訂正・撤回 | `CIN`，`CON`，`CRF`，`CRI`，`DDIN`，`DRIN`，`ECF`，`ECI`，`EFR`，`EIN`，`ORI`，`RIN`，`ROF`，`RPF`，`RPI`，`RRI`，`RRF`，`SPIN`，`UIN`，`UOF` | 関係の向き，識別子，原文を保持する。関連文献を自動で同一文献にしない |
| 管理・履歴・補足 | `OWN`，`STAT`，`DCOM`，`LR`，`CRDT`，`CTDT`，`DRDT`，`EDAT`，`MHDA`，`PMCR`，`GN`，`RF` | レコードの提供元，収載情報，作成・更新日，注記，参考文献数を分ける |

[所属の説明](https://pubmed.ncbi.nlm.nih.gov/help/#ad)によると，古い記録では筆頭著者の所属しかない場合がある。1 人分しかない所属を全著者に複製しない。

## 3　雑誌論文で比べる項目

[EndNote Journal Article](https://docs.endnote.com/docs/endnote/2025/macos/v1/content/17reftypes/reference_types_tables/journal_article.htm#h) の名称がある 44 欄は編集できる 42 欄と[読取専用の日時 2 欄](https://docs.endnote.com/docs/endnote/2025/macos/v1/content/17reftypes/special_fields.htm#h)で構成される。[Zotero の journalArticle](https://api.zotero.org/itemTypeFields?itemType=journalArticle) は 31 欄で，関与者は別枠。Mendeley 欄は API の関連属性を抜粋した。各行は用途が近い項目をまとめたもので，機械的な代入関係は表していない。

| 用途 | EndNote | Zotero | Mendeley |
| --- | --- | --- | --- |
| 表題・別表記 | Title，Short Title，Translated Title | `title`，`shortTitle` | `title`，`short_title` |
| 人名・所属 | Author，Author Address，Translated Author | 別枠で `author`，`contributor`，`editor`，`translator`，`reviewedAuthor` | `authors`，`editors`，`translators`，`series_editor` |
| 掲載誌と収録先 | Journal，Alternate Journal | `publicationTitle`，`journalAbbreviation`，`publisher`，`place`，`series`，`seriesTitle`，`seriesText` | `source`，`publisher`，`city`，`series` |
| 年月・日付 | Year，Date，Epub Date，Access Date | `date`，`accessDate` | `year`，`month`，`day`，`accessed` |
| 巻号・頁・論文番号 | Volume，Part/Supplement，Issue，Pages，Start Page，Article Number | `volume`，`issue`，`section`，`partNumber`，`partTitle`，`pages` | `volume`，`issue`，`pages` |
| 識別子・所蔵 | ISSN，DOI，PMCID，NIHMSID，Accession Number，Call Number | `ISSN`，`DOI`，`PMID`，`PMCID`，`callNumber` | `identifiers` |
| 種別と来歴 | Type of Article，Original Publication，Reprint Edition，Reviewed Item，Errata | — | `type`，`source_type`，`reprint_edition`，`genre` |
| 抄録・主題・本文言語 | Abstract，Keywords，Language | `abstractNote`，`language` | `abstract`，`keywords`，`language` |
| 参照・権利・資料 | URL，Name of Database，Database Provider，Legal Note | `url`，`libraryCatalog`，`archive`，`archiveLocation`，`rights` | `websites` |
| 図版・添付 | File Attachments，Figure，Caption | — | `file_attached` |
| 管理情報・メモ | Label，Notes，Research Notes | `citationKey`，`extra` | `citation_key`，`tags` |
| 取込元の日付 | Added to Library，Last Updated | — | `created`，`last_modified` |

### 誤変換を避ける規則

- EndNote の [Journal Article](https://docs.endnote.com/docs/endnote/2025/macos/v1/content/17reftypes/reference_types_tables/journal_article.htm#h) は `Custom 2` が PMCID，[Electronic Article](https://docs.endnote.com/docs/endnote/2025/macos/v1/content/17reftypes/reference_types_tables/electronic_article.htm#h) は `Custom 3` が PMCID。前者の `Edition` は Epub Date，[Book Section](https://docs.endnote.com/docs/endnote/2025/macos/v1/content/17reftypes/reference_types_tables/book_section.htm#h) では版を表す。タイプを確認してから解釈する。
- PMID，PMCID，NIHMSID，Accession Number，元レコード番号，Label，アプリ内 ID，引用キーは独立して保持する。EndNote の Journal Article の既定表に PMID という欄名はない。Accession Number の値を数字だけで PMID と断定しない。
- Zotero の Extra，EndNote の Notes と Research Notes，Mendeley のタグや利用者固有の状態は意味が異なる。外部ファイルに出ていなければ「未取得」とする。
- Mendeley の識別子は arXiv，DOI，ISBN，ISSN，PMID，Scopus，SSRN などを区別する。API の項目長制限を本アプリの保存制限に流用しない。

### Google Scholar の扱い

[収録ガイド](https://scholar.google.com/intl/en/scholar/inclusion.html) は出版社側が渡す表題・著者・発行日，誌名または会議名，ISBN・ISSN，巻号，先頭頁・末尾頁，研究機関，報告番号，PDF URL などを説明する。引用出力での収録を保証する表ではない。

[公開された BibTeX 出力例](https://tex.stackexchange.com/questions/381046)には `@article`，エントリキー，`title`，`author`，`journal`，`volume`，`number`，`pages`，`year`，`publisher` がある。[会議の例](https://tex.stackexchange.com/questions/394936)では `booktitle` や `organization` もある。いずれも利用者による過去の例である。実装では抄録・DOI のないファイルも扱い，取得できた項目だけをプレビューする。

## 4　標準タイプの照合範囲

表は近い用途を並べたもの。各タイプの意味を区別できるようにし，原タイプ名・亜種・媒体・役割を残す。たとえば予稿集全体を 1 件の発表論文に縮めない。書誌の区分を付けられない場合は「その他」と元の情報を表示し，後から訂正できるようにする。

| 分類 | EndNote 既定 54 種 | Zotero 書誌 37 種 | Mendeley API 20 種 | 設計上の留意点 |
| --- | --- | --- | --- | --- |
| 論文・掲載先 | Journal Article，Electronic Article，Serial，Magazine Article，Newspaper Article | `journalArticle`，`magazineArticle`，`newspaperArticle` | `journal`，`magazine_article`，`newspaper_article` | 雑誌論文と一般誌記事を区別する。電子媒体と逐次刊行物全体の情報も残す |
| 書籍とその一部 | Book，Edited Book，Electronic Book，Book Section，Electronic Book Section，Pamphlet | `book`，`bookSection` | `book`，`book_section` | 本と章，章著者と編者，原著と版を分ける |
| 会議 | Conference Paper，Conference Proceeding | `conferencePaper`，`presentation` | `conference_proceedings` | 個別論文，予稿集全体，発表を区別する。名称だけで一律変換しない |
| 学位・報告・研究途中 | Thesis，Report，Government Document，Manuscript，Unpublished Work，Grant | `thesis`，`report`，`manuscript`，`preprint` | `thesis`，`report`，`working_paper` | 学位，大学，報告番号，プレプリントの版・リポジトリ，研究助成を区別する |
| データ・プログラム | Dataset，Computer Program，Multimedia Application，Aggregated Database，Online Database | `dataset`，`computerProgram` | `computer_program` | データセットと収録データベースを分け，識別子・版・配布元を持つ |
| 規格・知的財産 | Patent，Standard | `patent`，`standard` | `patent` | 出願・公開・登録の番号と日付を区別する |
| 法令・判例 | Bill，Case，Hearing，Legal Rule or Regulation，Statute | `bill`，`case`，`hearing`，`statute` | `bill`，`case`，`hearing`，`statute` | 裁判所，事件番号，法域，制定日などを使う |
| 辞典・歴史資料 | Dictionary，Encyclopedia，Catalog，Ancient Text，Classical Work | `dictionaryEntry`，`encyclopediaArticle` | `encyclopedia_article` | 資料全体とその中の項目を区別する |
| Web・投稿 | Web Page，Blog，Discussion Forum，Social Media | `webpage`，`blogPost`，`forumPost` | `web_page` | サイト名，投稿者，公開日，閲覧日，URL を持つ |
| 連絡・記録 | Personal Communication，Interview，Press Release | `email`，`letter`，`instantMessage`，`interview` | — | 送信者・受信者，聞き手・話し手を区別する |
| 音声・映像 | Audiovisual Material，Film or Broadcast，Music，Online Multimedia，Podcast，Television Episode | `film`，`podcast`，`radioBroadcast`，`tvBroadcast`，`audioRecording`，`videoRecording` | `film`，`television_broadcast` | 番組，エピソード，演者・監督，収録時間を持つ |
| 図版・地図 | Artwork，Chart or Table，Equation，Figure，Map | `artwork`，`map` | — | 作品・図表・数式の区別と媒体，縮尺，キャプションを保つ |
| 汎用・その他 | — | `document` | `generic` | 既存の「その他」を維持する。判定できない種別は元の型名も残す |

利用者が独自のタイプや項目を定義する機能は後続で扱う。元アプリの独自タイプ，独自の欄名と値，未対応の役割は今回から保持し，項目名で検索できるようにする。

## 5　実装時の確認方法

1. 各標準タイプに対して表示名，対応する元タイプ，役割，識別子，日付，推奨欄，検索対象，表示順を定義する。入力欄と取込処理は同じ定義を参照する。
2. 対応表の各欄を「構造化して利用」「原文として保持」「入力に存在しない」「要確認」に分ける。原文だけを保存した欄を編集対応済みと数えない。
3. 雑誌論文，書籍の章，学位論文，会議論文，データセット，特許で，それぞれ異なる役割・日付・番号が保存，編集，再起動，検索，復元を通じて一致することを検査する。
4. ファイルの形式と出力元アプリを独立に記録する。同じ拡張子のファイルでも実際の出力内容を照合し，未確認の版に互換性を保証しない。
