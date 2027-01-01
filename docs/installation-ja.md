# Scrinium Bib のインストール

[Windows](#windows) · [Linux・WSL2](#linux) · [初回起動](#初回起動) · [学習済みモデルのダウンロード](#学習済みモデルのダウンロード) · [有効化](#意味検索を有効にする) · [困ったとき](#モデルを利用できないとき)

この手順は v0.13.2（Alpha）向けです。文献の登録，引用，研究ノート，PDF 本文の語句検索と BM25 は，**本体のインストールと初回起動**までで使えます。日本語で英語の論文を探すなど，意味検索を使う場合は，続けて学習済みモデルを用意してください。

> [!IMPORTANT]
> **旧版をお使いの方へ**　新版を初めて起動する前に，[旧版からの更新](distribution-ja.md#旧版からの更新)に従ってバックアップを作成してください。v0.12.0 のライブラリを開くとデータベース形式が 9 から 17 に更新され，旧版では開けなくなります。

## アプリを起動する

[GitHub Releases の v0.13.2](https://github.com/hkrkizum/scrinium-bib/releases/tag/v0.13.2) で **Assets** を開きます。下の表からお使いの環境に合うものを 1 つ選び，配布ファイルと，同じ名前の末尾に `.sha256` が付いた検証用ファイルの 2 つを同じフォルダーに保存します。ファイルが見えない場合は「Show all assets」を押してください。

| 対象 | 配布ファイル | 起動方法 |
| --- | --- | --- |
| [Windows 11 x64・インストーラ](#windows) | `scrinium-bib-x86_64-pc-windows-gnu-setup.exe` | スタートメニューの「Scrinium Bib」 |
| [Windows 11 x64・単体版](#windows) | `scrinium-bib-x86_64-pc-windows-gnu.zip` | `scrinium-bib.exe` |
| [Ubuntu 22.04・24.04 x64](#linux) | `scrinium-bib-x86_64-unknown-linux-gnu.tar.gz` | `scrinium-bib` |

下のコマンドはダウンロードしたファイルの SHA-256 を照合してから起動します。不一致の場合は実行を中止し，配布ファイルと検証用ファイルが同じ版の組み合わせか確認してください。

### Windows

インストーラと ZIP に含まれるアプリ本体は同じです。実行ファイルとインストーラにはコード署名を付けていません。選んだファイルと対応する `.sha256` の保存先で PowerShell を開き，次のいずれかを実行します。

#### スタートメニューから起動したい場合

```powershell
$setup = "scrinium-bib-x86_64-pc-windows-gnu-setup.exe"
$expected = ((Get-Content "$setup.sha256" -Raw -ErrorAction Stop) -split "\s+")[0]
if ((Get-FileHash $setup -Algorithm SHA256 -ErrorAction Stop).Hash -ne $expected) {
    throw "Checksum mismatch"
}
Start-Process -FilePath ".\$setup" -Wait
```

1. インストーラで [MIT ライセンス](../LICENSE)を読み，同意する場合はチェックを入れて次へ進みます。
2. インストール先を選びます。既定は現在のユーザーの `%LOCALAPPDATA%\Programs\Scrinium Bib` です。管理者権限を使わず書き込める場所を選んでください。文献の保存先は[ライブラリの設定](settings-ja.md#保存場所を変更する)で変更します。
3. スタートメニューの「Scrinium Bib」から起動します。更新時はアプリを閉じて新版のインストーラを実行します。登録済みの場所を使います。別の場所に移す場合は，設定を残してアンインストールし，再度インストールしてください。

**削除するとき**は Windows の「設定」→「アプリ」→「インストールされているアプリ」で Scrinium Bib を選びます。端末設定は通常残ります。削除を選択すると，既定の設定フォルダーのアプリ設定，ショートカット，最近開いたライブラリの履歴を削除します。同じユーザーの ZIP 版にも影響します。ライブラリ，添付 PDF，原稿，バックアップ，追加したスタイルは残ります。

#### 好きなフォルダーで使いたい場合

ZIP を展開して，実行ファイル 1 個で使えます。スタートメニューへの登録はありません。

```powershell
$zip = "scrinium-bib-x86_64-pc-windows-gnu.zip"
$expected = ((Get-Content "$zip.sha256" -Raw -ErrorAction Stop) -split "\s+")[0]
if ((Get-FileHash $zip -Algorithm SHA256 -ErrorAction Stop).Hash -ne $expected) {
    throw "Checksum mismatch"
}
Expand-Archive $zip -DestinationPath .\scrinium-bib -ErrorAction Stop
.\scrinium-bib\scrinium-bib.exe
```

### Linux

Ubuntu 22.04・24.04（x64）では，保存先のフォルダーで端末を開き，次の手順で展開して起動します。v0.10.2 からキーボード処理のライブラリを本体に組み込みました。`libxkbcommon-x11-0` を個別に入れる必要はありません。

```sh
sha256sum --check scrinium-bib-x86_64-unknown-linux-gnu.tar.gz.sha256 &&
  tar -xzf scrinium-bib-x86_64-unknown-linux-gnu.tar.gz &&
  ./scrinium-bib-x86_64-unknown-linux-gnu/scrinium-bib
```

### Ubuntu・WSL2 で起動できないとき

- **旧版で `libxkbcommon-x11.so.0` が見つからない**　v0.10.2 以降の実行ファイルに入れ替えます。複数のコピーがあるときは展開先で `./scrinium-bib` を実行します。
- **共有ライブラリの不足**　`ldd ./scrinium-bib` で `not found` の行を確認します。v0.13.2 は glibc 2.35 以降，GCC のランタイムと `libxcb.so.1` を使用します。Ubuntu 20.04 など古い環境では OS を更新してください。
- **ウィンドウを表示できない**　X11 または Wayland，グラフィックスドライバー，フォントを確認します。WSL2 では Windows 側で [WSLg の動作条件](https://learn.microsoft.com/ja-jp/windows/wsl/tutorials/gui-apps)を確認します。ドライバーも Windows 側で更新します。

最小構成の Ubuntu で描画環境や日本語フォントが不足している場合の例です。GPU を使用するときは機器に対応したドライバーを選びます。

```sh
sudo apt-get update
sudo apt-get install libxcb1 libgcc-s1 libfontconfig1 libwayland-client0 libvulkan1 libegl1 mesa-vulkan-drivers fonts-noto-cjk
```

## 初回起動

1. 「ライブラリを選択」で「新規作成」を押します。既存のデータを使う場合は「既存のライブラリ」で SQLite ファイルを選びます。
2. 新規作成では「参照」で「ドキュメント」など継続して使える保存先を指定し，ファイル名を `practice.sqlite3` などにして「作成して開く」を押します。画面例の `/tmp/Forest` は撮影用の一時フォルダーです。
3. 「文献一覧」が表示されたら起動は成功です。空のライブラリで検索を試す場合は，[見本の forest.bib](../examples/getting-started/forest.bib) を保存し，[ファイルから試す](getting-started-ja.md#ファイルから試す)の手順で「森林の観察」を取り込みます。

![新規作成でライブラリの保存先とファイル名を指定する画面](images/start-library.png)

ここから[最初の文献を登録して引用する](getting-started-ja.md#文献を登録する)ことができます。PDF ビューアーと原稿プレビューは本体に含まれます。[Word の DOCX](writing-ja.md#保存した-docx-と-odt-を整形する) と [Writer の ODT](writer-ja.md) の整形にアドインや拡張機能は不要です。

## 学習済みモデルのダウンロード

初めて意味検索を使う方には **RTen E5 small INT8（標準）** をおすすめします。推論エンジンの RTen は本体に含まれます。Python のインストールは不要です。アプリはモデルを自動取得しません。以下の 2 ファイルを一度用意すると，オフラインで検索できます。文献や PDF の処理は端末内で行います。

### ブラウザーで保存する

1. 下の表のリンクを **両方**開き，ファイル名を変えずに保存します。合計約 129 MiB です。
2. [配置例](#モデルを配置する)のフォルダーを作り，ダウンロードした 2 ファイルを移します。別の PC でダウンロードしてコピーする場合も同じです。

| ダウンロード | 容量 | 役割 |
| --- | ---: | --- |
| [model_qint8_avx512_vnni.onnx](https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/onnx/model_qint8_avx512_vnni.onnx?download=true) | 約 113 MiB | 文章の意味を数値で表す学習済みモデル |
| [tokenizer.json](https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/tokenizer.json?download=true) | 約 16 MiB | 入力した文章をモデルが扱える単位に分ける設定 |

配布元は Hugging Face の [intfloat/multilingual-e5-small の指定版](https://huggingface.co/intfloat/multilingual-e5-small/tree/614241f622f53c4eeff9890bdc4f31cfecc418b3)（MIT）です。JSON がブラウザー内に表示された場合はファイルとして保存してください。配布元から自分で探す場合，モデルは `onnx` フォルダー内，`tokenizer.json` は最上位にあります。

### モデルを配置する

保管場所は自由に選べます。アプリの更新やダウンロードフォルダーの整理で消えないように，専用のフォルダーを用意します。

| OS | 保存先の例 |
| --- | --- |
| Windows | エクスプローラーのアドレス欄に `%LOCALAPPDATA%` を入力し，その下に `Scrinium\Models\e5-small-int8` を作成 |
| Linux・WSL2 | ホームフォルダーの下に `Scrinium/Models/e5-small-int8` を作成 |

```text
e5-small-int8/
├── model_qint8_avx512_vnni.onnx
└── tokenizer.json
```

**2 ファイルを同じ階層に置きます。** 配布元の `onnx` フォルダーを間に挟むと読み込めません。索引作成後も検索に使うので，このフォルダーは残してください。

<details>
<summary>コマンドでダウンロードと配置をまとめて行う場合</summary>

ブラウザーで保存した方はこの操作を省略できます。次の例では既存のフォルダーへの上書きを避けるため，`e5-small-int8` が既にある場合は停止します。最後に SHA-256 とフォルダーの絶対パスを表示します。

**Windows（PowerShell）**

```powershell
& {
    $ErrorActionPreference = "Stop"
    $dir = Join-Path $env:LOCALAPPDATA "Scrinium\Models\e5-small-int8"
    $src = "https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3"
    New-Item -Path $dir -ItemType Directory | Out-Null
    $model = Join-Path $dir "model_qint8_avx512_vnni.onnx"
    $tokenizer = Join-Path $dir "tokenizer.json"
    Invoke-WebRequest -UseBasicParsing "$src/onnx/model_qint8_avx512_vnni.onnx?download=true" -OutFile $model
    Invoke-WebRequest -UseBasicParsing "$src/tokenizer.json?download=true" -OutFile $tokenizer
    Get-FileHash -Algorithm SHA256 -Path $model,$tokenizer | Format-List Hash,Path
    $dir
}
```

**Linux・WSL2（sh，curl を使用）**

```sh
(
  set -eu
  dir="$HOME/Scrinium/Models/e5-small-int8"
  src="https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3"
  mkdir -p "$(dirname "$dir")"
  mkdir "$dir"
  cd "$dir"
  curl -fL "$src/onnx/model_qint8_avx512_vnni.onnx?download=true" -o model_qint8_avx512_vnni.onnx
  curl -fL "$src/tokenizer.json?download=true" -o tokenizer.json
  sha256sum model_qint8_avx512_vnni.onnx tokenizer.json
  pwd
)
```

アプリも「検証・試行」で 2 ファイルの SHA-256 を確認します。手動で照合する場合は次の値を使います。英字の大文字と小文字は同じ値を表します。

```text
dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88  model_qint8_avx512_vnni.onnx
0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39  tokenizer.json
```

</details>

## 意味検索を有効にする

1. 検索したいライブラリを開き，「設定」左下の「検索・推薦」を押します。初期状態はライブラリごとに「使用しない」です。
2. 「RTen E5 small INT8（標準）」を選び，「参照」で **2 ファイルが入ったフォルダー**（例では `e5-small-int8`）を指定します。手入力する場合は絶対パスを使います。WSL2 で Linux 版を起動した場合は Linux 側のパスを指定します。
3. 初回は「索引済みの PDF 本文も含める」をオフのまま「検証・試行」を押します。試行時間，ピークメモリ，追加容量の目安を確認します。執筆中の負荷を抑えたいときは「執筆優先」を選んで試してください。
4. **「索引を作成・再開して有効化」** を押し，完了を待ちます。画面上部の「このライブラリで使用中」にモデル名が表示されたら利用できます。

![検証・試行の直後。上部はまだ「使用しない」で，下部の「索引を作成・再開して有効化」から有効にする](images/research-model.png)

試行後にモデル，保存先，CPU 設定，PDF の対象や自動更新を変更したときは，もう一度「検証・試行」を押してから有効化します。試行と有効化では，ごみ箱を除くライブラリ全体の表題と抄録が対象になります。

### 検索で確かめる

設定画面の「文献・PDF 検索」を押します。「研究プロジェクト」の「検索と分析」からも開けます。「タイトル・抄録」と「ライブラリ全体」を選びます。「一覧の書誌絞り込みを併用」は外します。研究の作成は不要です。見本文献を取り込んだ場合は `森林` と入力し，**「意味」→「検索」** を押します。「森林の観察」の候補に意味の近さを示す `cos` が表示されることを確認します。「統合」はモデルを使えないときにも BM25 で結果を返すため，初回の確認には「意味」が適しています。

[英語の見本文献 3 報で試す](search-ja.md#日本語の問いから候補を見つける)と，日本語の問いで順位が変わる様子を確認できます。

PDF も事前に計算する場合は「PDF 本文」で[「PDF 索引を準備」](research-ja.md#pdf-本文だけにある語句を探す)を実行し，モデル設定で「索引済みの PDF 本文も含める」を選んで再度試行・有効化します。文献を追加したときの処理は[負荷と自動更新](research-ja.md#負荷と自動更新を設定する)で調整できます。

### モデルを利用できないとき

| 症状 | 確認すること |
| --- | --- |
| ファイルが見つからない | 「参照」で選んだフォルダーを開き，2 ファイルが並んでいるか確認します。拡張子を表示し，`.json.txt` や ` (1)` が付いていたら直します。 |
| SHA-256 が一致しない | [指定版のリンク](#ブラウザーで保存する)から取り直します。別の版や精度のファイル，配布ページの HTML，Git LFS のポインターでは検証に失敗します。 |
| 試行に成功しても「使用しない」のまま | 試行の後に「索引を作成・再開して有効化」を押します。中断した場合は同じ設定で試行して再開できます。 |
| PC の移行や復元後に検索できない | [完全バックアップ](settings-ja.md#自動保存と完全バックアップ)にもモデル，トークナイザー，ベクトル索引は含まれません。2 ファイルをコピーするか再取得し，復元したライブラリで配置先を選んで索引を作成します。 |

## ほかの学習済みモデルを使う

各行の 2 ファイルを組にして，種類ごとに別のフォルダーに置きます。small と [base](https://huggingface.co/intfloat/multilingual-e5-base/tree/d128750597153bb5987e10b1c3493a34e5a4502a) では，同名の `tokenizer.json` も内容が異なります。設定画面では表の左端と同じ名前を選んで[検証・有効化](#意味検索を有効にする)します。

| 設定画面の選択肢 | モデル | トークナイザー | 合計の目安 |
| --- | --- | --- | ---: |
| Candle E5 small FP32 | [model.safetensors](https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/model.safetensors?download=true) | [tokenizer.json](https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/tokenizer.json?download=true) | 465 MiB |
| ORT E5 small INT8 | [model_qint8_avx512_vnni.onnx](https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/onnx/model_qint8_avx512_vnni.onnx?download=true) | [tokenizer.json](https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/tokenizer.json?download=true) | 129 MiB |
| ORT E5 small FP32 | [model.onnx](https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/onnx/model.onnx?download=true) | [tokenizer.json](https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/tokenizer.json?download=true) | 465 MiB |
| ORT E5 base INT8 | [model_qint8_avx512_vnni.onnx](https://huggingface.co/intfloat/multilingual-e5-base/resolve/d128750597153bb5987e10b1c3493a34e5a4502a/onnx/model_qint8_avx512_vnni.onnx?download=true) | [tokenizer.json](https://huggingface.co/intfloat/multilingual-e5-base/resolve/d128750597153bb5987e10b1c3493a34e5a4502a/tokenizer.json?download=true) | 282 MiB |
| ORT E5 base FP32 | [model.onnx](https://huggingface.co/intfloat/multilingual-e5-base/resolve/d128750597153bb5987e10b1c3493a34e5a4502a/onnx/model.onnx?download=true) | [tokenizer.json](https://huggingface.co/intfloat/multilingual-e5-base/resolve/d128750597153bb5987e10b1c3493a34e5a4502a/tokenizer.json?download=true) | 1,075 MiB |

Candle は本体に含まれ，Python は不要です。ORT E5 small INT8 は標準の RTen と同じフォルダーを使えます。エンジンを変更したときは索引を作り直します。

「ORT」で始まる選択肢と「手元のモデル」では，[ONNX Runtime の準備](internal/research/research-4-onnx-ja.md)に従って Python，NumPy，tokenizers，ONNX Runtime を用意し，`SCRINIUM_EMBEDDING_PYTHON` に Python 実行ファイルの絶対パスを設定してから起動します。「手元のモデル」では [TOML ファイル](internal/research/research-4-onnx-ja.md#手元のモデルを登録する)を指定します。

## アイコンとライセンス

### アイコンを使う

Windows では GUI の実行ファイルに 16〜256 px のアイコンを埋め込んでいます。X11 ではウィンドウに画像を設定します。ショートカット用の [scrinium-bib.svg](../assets/scrinium-bib.svg) は必要に応じて実行ファイルの隣に保存してください。

Wayland のランチャーに登録する場合は，次の例の 2 つのパスを展開先の絶対パスに変更して，`~/.local/share/applications/scrinium-bib.desktop` に保存します。ファイル名をウィンドウのアプリ ID に合わせます。

```ini
[Desktop Entry]
Type=Application
Name=Scrinium Bib
Exec=/opt/scrinium-bib/scrinium-bib
Icon=/opt/scrinium-bib/scrinium-bib.svg
Categories=Office;Science;
Terminal=false
```

### OSS ライセンスを確認する

[「ライブラリ」→「OSSライセンス」](library-guide-ja.md#oss-ライセンスを確認する)で本体と第三者のソフトウェアやデータの権利表示を検索できます。`option-ext` には MPL 2.0 に基づくソースと[配布元](https://crates.io/api/v1/crates/option-ext/0.2.0/download)を収録しています。実行ファイルに `--licenses-json` を付けて起動すると，一覧を JSON 形式で標準出力に書き出します。
