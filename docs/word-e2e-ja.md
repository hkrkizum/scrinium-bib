# Word の引用をローカルで自動試験する

試験版の COM アドインを使い，Word の起動から文書を開き直すところまでを検査します。見本文献専用です。原稿を指定する必要はありません。

対象は Windows 11 x64，デスクトップ版 Word x64，CPython 3.12 x64 です。通常配布版にはアドインがありません。試験用の Windows ユーザーでサインインし，認証と初回設定を済ませてください。試験中はデスクトップをロックせず，ほかのウィンドウを操作しません。

## 初回の準備

1. 試験版の EXE を自分だけが書き込めるローカルフォルダーに置きます。以下の例では R4 を使います。すでに見本文献を登録した場合は同じ試験版と DB を使えます。
2. リポジトリまたは検査キットのルートで PowerShell を開き，次のコマンドを実行します。試験版を別の場所に置いた場合は 1 行目を変更してください。R3 の DB を引き継ぐ場合は，2 行目の代入先の値を `Split-Path -Parent $env:SCRINIUM_WORD_TRIAL` に変更します。

   ```powershell
   $env:SCRINIUM_WORD_TRIAL = Join-Path $env:LOCALAPPDATA 'Scrinium-WordTrial-065-R4'
   $library = $env:SCRINIUM_WORD_TRIAL
   $env:SCRINIUM_CONFIG_DIR = Join-Path $library 'trial-config'
   & (Join-Path $env:SCRINIUM_WORD_TRIAL 'scrinium-bib.exe') (Join-Path $library 'trial.sqlite3')
   ```

3. 空のライブラリに [WordTrial.bib](../tests/fixtures/WordTrial.bib) を BibTeX として取り込みます。Aster と Birch の 2 件だけがあることを確認します。既存の 2 件を再度取り込む必要はありません。
4. 「設定」→「PDF と引用」→「Microsoft Word 連携」で，対象が `trial.sqlite3` であることを確認し，「登録・更新」を選びます。既存の業務用登録を置き換えないでください。Word のリボンは展開しておき，文献一覧に表題が出るスタイルを選んでください。
5. Word と Scrinium Bib を終了します。以下のコマンドで，検査用の Python 環境を作ります。依存ライブラリの取得にはネットワーク接続が必要です。

   ```powershell
   py -3.12 -m venv .\local\word-qa
   .\local\word-qa\Scripts\python.exe -m pip install -r tests\word_e2e\requirements.txt
   ```

## 実行

同じ PowerShell で実行します。新しい PowerShell では先に `SCRINIUM_WORD_TRIAL` を設定してください。試験用ライブラリを開き直す必要はありません。

```powershell
.\local\word-qa\Scripts\python.exe -B tests\run_word_e2e.py --word-e2e
```

リポジトリに mise と Nushell を導入した場合は，次の方法でも実行できます。

```powershell
$env:Path = "$(Resolve-Path .\local\word-qa\Scripts);$env:Path"
mise run word:qa -- --word-e2e
```

| コマンド | 検査範囲 |
|---|---|
| `mise run word:qa` | Word の模擬操作，合成 DOCX，失敗時の停止とレポート |
| `mise run word:qa -- --word-e2e` | 上記の検査に成功したら実機で B1〜B3 を実行 |
| `mise run word:e2e` | 実機で B1〜B3 のみを実行 |
| `mise run QA-full` | Nix 環境で全体 QA と Word を必要としない検査を実行 |
| `mise run QA-full -- --word-e2e` | WSL の Nix 環境で全体 QA の後に Windows の Word も検査 |

WSL から実行する場合，Windows の仮想環境にある `python.exe` を WSL 形式の絶対パスで指定します。次の例では Windows と WSL から同じ作業ツリーを参照しています。Windows のプロセスに渡す試験版のフォルダーは Windows 形式で指定します。

```bash
export SCRINIUM_WORD_PYTHON="$(realpath local/word-qa/Scripts/python.exe)"
export SCRINIUM_WORD_TRIAL='C:\Users\Tester\AppData\Local\Scrinium-WordTrial-065-R4'
export WSLENV="${WSLENV:+$WSLENV:}SCRINIUM_WORD_TRIAL"
mise run QA-full -- --word-e2e
```

実機を要求した場合，未登録，環境の不足，ほかの Word の起動，予期しない確認画面はすべて失敗になります。設定の変更やダイアログの承認は自動化していません。GitHub Actions では実機を起動できません。

## 合格条件

| 工程 | 操作と確認内容 |
|---|---|
| B1 | 白紙の原稿を用意し，「引用を挿入」で Aster → Birch → Aster を検索して確定します。引用は 1，2，3 箇所と増え，文書内の資料は 1，2，2 件です。最初と最後のタグが一致します。 |
| B2 | 文献一覧を 1 回挿入し，2 回更新します。挿入直後と各更新後に一覧が 1 つあり，両方の表題が各 1 回表示されることを確認します。 |
| B3 | 保存して Word を終了し，DOCX 内の資料，フィールド，表示結果を照合します。別の Word プロセスで同じファイルを開き，引用タグと件数を再確認します。 |

更新の直前に試験用文書の一覧の表示だけを一時的に変更し，Aster を `QAOLD` に置き換えます。リボンからの更新で表題が再生成されるかを確認するためです。資料そのものには触れません。この操作を Word が許可しない場合は，その段階で失敗と記録します。

この試験は白紙から始めます。未引用の重複資料を削除する W13 が出た場合は停止します。過去の失敗原稿での W13 の承認・取消や，他社製品との互換性は対象外です。

## 結果を読む

実行時に表示される `%LOCALAPPDATA%\Scrinium\WordQA\run-…` に毎回別のフォルダーを作ります。

- `report.json` に，判定，最後の工程，所要時間，Word のバージョン・スタイル，試験版のハッシュ，引用タグと文献の集計を記録します。取得できた場合は，アドインの診断番号と工程数も記録します。
- `junit.xml` は B1〜B3 の一連の試験結果です。
- `trial.docx` は試験用文書です。失敗した時点で未保存の操作は含まれません。文書作成前に停止すればファイルはありません。

終了コードは合格が 0，検査失敗が 1，実行条件の不足や対象外の DOCX が 2 です。警告が出た場合は同じ原稿への再挿入を避けてください。異常時には Word が開いたまま残ることがあります。必要な画面を確認してから試験文書を閉じ，次回は新しい試験を開始します。

保存済みの見本を調べるだけなら，Word のない環境で以下を実行できます。見本の表題を省略するスタイルや，一般の原稿には使用しません。

```sh
python -B tests/run_word_e2e.py --check trial.docx
```
