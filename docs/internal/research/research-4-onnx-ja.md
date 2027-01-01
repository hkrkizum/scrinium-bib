# 段階 4　ローカルでの埋め込みモデルの実行と検証

[開発計画](../plans/research-plan-ja.md)のうち，ONNX Runtime によるオフライン推論の検証記録。以下の Python 環境は，設定画面で「ORT」または「手元のモデル」を選ぶ場合に必要。v0.13.0 は RTen と Candle を内蔵している。標準の RTen を使う場合は[学習済みモデルのダウンロードと配置](../../installation-ja.md#学習済みモデルのダウンロード)を参照する。

## 推論環境を用意する

検証には Linux x86_64，Python 3.12.14 と次のパッケージを使用した。ここに示す版は再現用。アプリは版番号の一致を起動条件にしていない。インストール時はパッケージの取得とライセンスの確認が必要になる。

次の例は Nushell で実行する。`py` には信頼できる Python 3.12 の実行ファイルの絶対パスを入力する。仮想環境には新しい専用ディレクトリを指定する。

```nu
let py = (input "Python 3.12: ")
let home = (input "New virtual environment: " | path expand)
^$py -m venv $home
let exe = if $nu.os-info.name == "windows" {
    $home | path join Scripts python.exe
} else {
    $home | path join bin python
}
^$exe -m pip install numpy==2.3.5 tokenizers==0.22.2 onnxruntime==1.23.2
^$exe -I -c 'import numpy, tokenizers, onnxruntime'
$env.SCRINIUM_EMBEDDING_PYTHON = $exe
let app = (input "Scrinium Bib executable: ")
^$app
```

環境変数はアプリの起動前に設定する。別のシェルやデスクトップから起動する場合も同じ変数を渡す。仮想環境内の `bin/python` がシンボリックリンクなら，リンクのパスをそのまま指定する。リンク先を指定すると，仮想環境のパッケージを見つけられないことがある。

[起動処理](../../../crates/reference-runtime/src/services/semantic/engine.rs)は変数が未設定のとき，`PATH` 内の絶対パスのディレクトリから `python3`（Windows では `python.exe`）を探す。Python の隔離モード `-I` では，利用者用の `site-packages` と `PYTHONPATH` が無効になる。

アプリの[推論処理](../../../crates/reference-runtime/embedding.py)は別プロセスで動く。起動時に指定の重みとトークナイザーを読み，実際に使うバイト列の SHA-256 を確認する。質問と候補は標準入出力で受け渡す。推論時にネットワーク接続は不要。隔離モードは OS のサンドボックスではないので，Python，依存パッケージ，モデルには信頼できる配布元を使う。

## E5 のファイルを選ぶ

公式配布元で次のリビジョンを選ぶ。いずれも MIT ライセンス。目的の精度に対応する重み 1 ファイルと，同じリビジョンの `tokenizer.json` を同じディレクトリに置く。small と base は別のディレクトリに分ける。

| プリセットと配布元 | リビジョン | 出力次元 | 重みとトークナイザーの合計 |
| --- | --- | ---: | ---: |
| [intfloat/multilingual-e5-small](https://huggingface.co/intfloat/multilingual-e5-small/tree/614241f622f53c4eeff9890bdc4f31cfecc418b3/onnx) | `614241f622f53c4eeff9890bdc4f31cfecc418b3` | 384 | INT8 129.16 MiB，FP32 464.77 MiB |
| [intfloat/multilingual-e5-base](https://huggingface.co/intfloat/multilingual-e5-base/tree/d128750597153bb5987e10b1c3493a34e5a4502a/onnx) | `d128750597153bb5987e10b1c3493a34e5a4502a` | 768 | INT8 282.07 MiB，FP32 1,074.93 MiB |

[プリセット定義](../../../crates/reference-inference/src/model.rs)が照合する SHA-256 は次のとおり。INT8 版は AVX-512 VNNI 向け。今回は同命令を利用できる CPU で試した。対応が不明な環境では FP32 版での動作を先に確認する。

```text
dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88  small/model_qint8_avx512_vnni.onnx
ca456c06b3a9505ddfd9131408916dd79290368331e7d76bb621f1cba6bc8665  small/model.onnx
0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39  small/tokenizer.json
2523551878658b305550d8759443822dbfda9ed9c8012ef2c354ba2c5b9de503  base/model_qint8_avx512_vnni.onnx
84a4d426f7e87a6bf5bf195f0bae2c4a7d15f675b23ca96f42fab8326d7a77aa  base/model.onnx
62c24cdc13d4c9952d63718d6c9fa4c287974249e16b7ade6d5a85e7bbb75626  base/tokenizer.json
```

INT8 のプリセットは，量子化版のファイル名がない場合に `model.onnx` を探す。その場合も INT8 版のハッシュを検査する。精度は自動変更しない。

## 手元のモデルを登録する

次は small INT8 相当の `model.toml`。モデルの設定ファイルは UTF-8 で 64 KiB 以下とし，アプリにはその絶対パスを渡す。ファイル内の相対パスは TOML のあるディレクトリが起点。プリセット以外に使う場合は，配布元の仕様に合わせて各項目を変更する。特に接頭辞末尾の空白は入力文字列の一部になる。

```toml
name = "intfloat/multilingual-e5-small"
revision = "614241f622f53c4eeff9890bdc4f31cfecc418b3"
model = "model_qint8_avx512_vnni.onnx"
tokenizer = "tokenizer.json"
model_sha256 = "dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88"
tokenizer_sha256 = "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39"
dimension = 384
max_length = 512
precision = "int8"
pooling = "mean"
normalization = "l2"
distance = "cosine"
query_prefix = "query: "
passage_prefix = "passage: "
recommendation_prefix = "query: "
threads = 1
batch = 2
```

- 対象は CPU 版 ONNX Runtime が処理できる単一グラフの ONNX ファイルと，Hugging Face Tokenizers が処理できる JSON。各ファイルは 2 GiB 未満。外部重み，入れ子のグラフ，独自プラグイン，追加の Python コード，学習用グラフは対象外。
- モデルは `input_ids` を受け取り，必要に応じて `attention_mask` と `token_type_ids` を使用する。各入力は 64 ビット整数で，形状はバッチ数 × トークン数。先頭の出力にバッチ数 × トークン数 × 次元数の隠れ状態が必要。文ごとに集約済みの 2 次元出力は扱わない。
- 宣言する次元数は 1〜32,768，最大トークン数は 16〜65,536。上限を超えた入力はトークナイザーで切り詰める。モデル自体の上限を超える設定では長文入力時に失敗することがある。
- `precision` は `int8` または `fp32`。重みの型と量子化演算を検査する。`mean` はパディングを除いた平均，`cls` は先頭トークンを使う。L2 正規化とコサイン類似度を使用する。起動時に `test` を入力して，出力の形状，有限性，ゼロベクトルでないことを検査する。
- CPU スレッド数とバッチ上限は各 1〜64。アプリでの指定を優先する。動的量子化では同じバッチの他の入力が尺度を変え得るため，INT8 は 1 件ずつ推論する。FP32 でもマスクやパディング用トークンがない場合は 1 件ずつ処理する。

## 通信を伴わない推論の検証

[実装テスト](../../../crates/reference-runtime/tests/test_semantic_worker.py)は検査対象のファイルを自動取得しない。手元に small INT8 がある場合は，量子化した重みを `model.onnx` という名前で専用ディレクトリに置き，対応する `tokenizer.json` と組み合わせる。上で作成した仮想環境を使い，リポジトリ直下で次を実行する。

```nu
let folder = (input "Local small INT8 directory: " | path expand)
with-env { SCRINIUM_TEST_ONNX_DIR: $folder } {
    ^$exe -I -B crates/reference-runtime/tests/test_semantic_worker.py
}
```

通常の検査は外部データへの参照，想定外の重みの精度，壊れたファイル等の拒否を確認する。モデルがある場合は，起動時の検査と反復推論も行う。今回の環境では 6 件すべて成功した。

### 日英の短文で出力とメモリを確認した結果

Linux x86_64 の AMD EPYC 9V74 で，1 モデルにつき 1 プロセスを起動した。CPU 1 スレッド，バッチ上限 2，最大 512 トークン，`mean` を指定。以下の質問と 2 候補を同じ順序で 8 回渡した。質問とのコサイン類似度を示す。

| 入力 | small INT8 | small FP32 | base INT8 | base FP32 |
| --- | ---: | ---: | ---: | ---: |
| `query: 睡眠` | 質問 | 質問 | 質問 | 質問 |
| `passage: Effects of sleep quality on memory consolidation` | 0.836565 | 0.835454 | 0.832874 | 0.834571 |
| `passage: Toward machine learning applications` | 0.754126 | 0.752732 | 0.772654 | 0.763471 |

4 通りとも，8 回の各出力が初回のベクトルと一致した。全ベクトルで L2 ノルムを小数第 6 位まで表示すると 1.000000 だった。質問 1 件の動作試験に限る。検索品質の比較には[公開論文 150 件の別試験](research-e5-ja.md)を参照。

| 測定項目 | small INT8 | small FP32 | base INT8 | base FP32 |
| --- | ---: | ---: | ---: | ---: |
| プロセス作成から起動時の確認完了まで | 11.721 秒 | 9.836 秒 | 9.399 秒 | 20.311 秒 |
| 3 入力 × 8 回の実時間 | 0.356 秒 | 0.365 秒 | 0.455 秒 | 2.547 秒 |
| 推論プロセスの最大 RSS（MiB，切り上げ） | 669 | 1,671 | 1,124 | 3,510 |
| 1 回目の直後の RSS（KiB） | 586,840 | 1,316,048 | 943,072 | 2,748,040 |
| 8 回目の直後の RSS（KiB） | 586,960 | 1,316,060 | 943,084 | 2,748,048 |

重みの検査後，検査したバイト列をそのまま ONNX Runtime に渡す。ファイルの再読込によるすり替えを避ける一方，重みを格納するメモリも必要になる。[先行試験のエンコーダー](../../../experiments/specter52/encode.py)とは読込方法が異なる。いずれも起動時の検査の時点で最大 RSS に達した。後半の反復で増加が続く様子は見られなかった。長文の大量処理や長時間の使用におけるメモリリークの有無は未判定。推論プロセスは処理後に終了する。

Rust のビルドと並行して計測した各 1 回の参考値。small と base INT8 の重みは通常のファイルシステム，base FP32 は tmpfs に置いた。実時間には Python の起動，標準入出力，数値の変換などが含まれる。アプリ本体や SQLite の処理，画面の描画は含まない。

次は Linux で再現する例。リポジトリ直下から仮想環境の Python で実行し，公式名でファイルを配置した small INT8，small FP32，base INT8，base FP32 の順でモデルのディレクトリを指定する。

```python
import json
import math
import subprocess
import sys
import time
from pathlib import Path

program = Path("crates/scrinium-bib/embedding.py").read_text(encoding="utf-8")
texts = [
    "query: \u7761\u7720",
    "passage: Effects of sleep quality on memory consolidation",
    "passage: Toward machine learning applications",
]

def send(child, request):
    print(json.dumps(request), file=child.stdin, flush=True)
    reply = json.loads(child.stdout.readline())
    if "error" in reply:
        raise ValueError(reply["error"])
    return reply

for precision, dimension, filename, weights, tokenizer in [
    ("int8", 384, "model_qint8_avx512_vnni.onnx",
     "dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88",
     "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39"),
    ("fp32", 384, "model.onnx",
     "ca456c06b3a9505ddfd9131408916dd79290368331e7d76bb621f1cba6bc8665",
     "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39"),
    ("int8", 768, "model_qint8_avx512_vnni.onnx",
     "2523551878658b305550d8759443822dbfda9ed9c8012ef2c354ba2c5b9de503",
     "62c24cdc13d4c9952d63718d6c9fa4c287974249e16b7ade6d5a85e7bbb75626"),
    ("fp32", 768, "model.onnx",
     "84a4d426f7e87a6bf5bf195f0bae2c4a7d15f675b23ca96f42fab8326d7a77aa",
     "62c24cdc13d4c9952d63718d6c9fa4c287974249e16b7ade6d5a85e7bbb75626"),
]:
    folder = Path(input(precision + " directory: ")).resolve()
    config = dict(
        model=str(folder / filename), model_sha256=weights,
        tokenizer=str(folder / "tokenizer.json"), tokenizer_sha256=tokenizer,
        precision=precision, dimension=dimension, max_length=512,
        pooling="mean", threads=1, batch=2,
    )
    start = time.monotonic()
    with subprocess.Popen(
        [sys.executable, "-I", "-c", program],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    ) as child:
        print(send(child, config), time.monotonic() - start)
        rows = []
        start = time.monotonic()
        for _ in range(8):
            rows.append(send(child, {"texts": texts})["vectors"])
            status = Path(f"/proc/{child.pid}/status").read_text().splitlines()
            print([s for s in status if s.startswith(("VmHWM:", "VmRSS:"))])
        print(time.monotonic() - start, all(row == rows[0] for row in rows))
        q, a, b = rows[0]
        print([math.hypot(*v) for v in (q, a, b)])
        print([sum(x*y for x, y in zip(q, v, strict=True)) for v in (a, b)])
```

### 別次元の確認と制限

ローカル設定の確認には 5 次元の小さな合成モデルも使った。WordLevel で単語 ID を作り，ONNX の `Gather` で固定値を取り出す。異なる長さの入力を含む 3 件を 3 回処理し，出力が 5 次元で毎回同じだった。実際の関連性を学習したモデルではない。

今回は large の品質，SPECTER2 の追加アダプター，GPU，Windows・macOS 上での実行は検証していない。Windows ではこのワーカーの最大 RSS の取得は未対応で，`peak_mib` の 0 は未計測を表す。

### 索引の再開と次元の切替を追試する

デスクトップ開発環境のリポジトリ直下で，上で設定した `$exe` を使う。合成モデルの[生成スクリプト](../../../experiments/discovery56/fixture.py)だけが追加の `onnx` を必要とする。出力先に既存のディレクトリは指定できない。

```nu
^$exe -m pip install onnx==1.24.0
let fixture = (mktemp --directory | path join tiny5)
^$exe -I -B experiments/discovery56/fixture.py $fixture
let local = {
    SCRINIUM_EMBEDDING_PYTHON: $exe
    SCRINIUM_TEST_CUSTOM: ($fixture | path join model.toml)
}
with-env $local {
    cargo nextest run --locked --manifest-path crates/scrinium-bib/Cargo.toml offline_switch_resume_and_japanese_query
}
```

これで 1 件保存後の中断と再開，日本語の検索，推薦対象の制限，次元が誤ったモデルの拒否，元の DB の保持を確認する。さらに small INT8 と base FP32 の両方があれば，次を同じセッションで実行する。

```nu
let models = {
    SCRINIUM_TEST_E5: (input "Small INT8 directory: " | path expand)
    SCRINIUM_TEST_BASE: (input "Base FP32 directory: " | path expand)
}
with-env ($local | merge $models) {
    cargo nextest run --locked --manifest-path crates/scrinium-bib/Cargo.toml --test-threads 1 semantic::tests::
}
```

[追加試験](../../../crates/reference-runtime/src/services/semantic/tests.rs)で 384 → 768 → 5 次元に切り替え，同じページと文字範囲が返ることを検査する。ページ本文はテストで直接登録する。モデルを指定する環境変数を省くと対応する試験は早期終了するので，通常のテスト件数だけでは実モデルでの成功を判断できない。
