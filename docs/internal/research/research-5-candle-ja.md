# 段階 5G の予備検証　Multilingual-E5 を Rust で実行する

## 判断

このページは予備検証時の記録。採用版は[5G の実装結果と実論文 150 件の比較](../reviews/research-5-candle-results-ja.md)を参照。

**small FP32 は Candle と Rust 版 tokenizers で推論できた。** Linux x86_64 CPU で検証用の別実行ファイルを作った。モデルの読込から埋め込みの出力まで Python，ONNX Runtime，外部 BLAS を呼び出さない。製品への採用は保留する。現行の INT8 に対する速度，ピーク RSS，精度と配布上の差がまだある。

ONNX Runtime は実行エンジンで，モデルの提供元は intfloat。以下の同じリビジョンに ONNX と Safetensors の重みがある。検証時点でモデルカードのライセンスは両方とも MIT。今回，重みや tokenizer 自体は再配布しない。

| 配布モデル | 構造 | 判定 |
| --- | --- | --- |
| [small の設定](https://huggingface.co/intfloat/multilingual-e5-small/blob/614241f622f53c4eeff9890bdc4f31cfecc418b3/config.json) | BertModel，12 層，384 次元，512 位置 | [Candle の BertModel](https://docs.rs/candle-transformers/0.9.2/candle_transformers/models/bert/struct.BertModel.html) で実行済み |
| [base の設定](https://huggingface.co/intfloat/multilingual-e5-base/blob/d128750597153bb5987e10b1c3493a34e5a4502a/config.json) | XLMRobertaModel，12 層，768 次元，514 位置 | [対応実装](https://docs.rs/candle-transformers/0.9.2/candle_transformers/models/xlm_roberta/struct.XLMRobertaModel.html) を確認。位置 ID，マスク，重み名を含む実際の比較は未実施 |

現行の small INT8 の演算一覧に DynamicQuantizeLinear と MatMulInteger があった。[candle-onnx 0.9.2 の評価処理](https://docs.rs/crate/candle-onnx/0.9.2/source/src/eval.rs) にこの組合せの処理はなく，未知の演算で失敗する。INT8 のファイルをそのままロードできる前提を置かない。別の量子化を採用する場合は既存の順位との差を測り，別世代で構築する。

## 実験手順

1. [公式の small](https://huggingface.co/intfloat/multilingual-e5-small/tree/614241f622f53c4eeff9890bdc4f31cfecc418b3) の config.json と model.safetensors を使用。比較側は onnx/model.onnx。両方に現行の small で検証済みの tokenizer.json を使用した。
2. candle-core，candle-nn，candle-transformers は各 0.9.2 の CPU 構成。[tokenizers 0.22.2](https://docs.rs/crate/tokenizers/0.22.2/features) は既定機能を無効にし，fancy-regex を指定した。既定の onig はネイティブコードに依存する。Candle は行列計算を受け持ち，トークン化は別の処理である。モデル固有の分割規則を再実装せず，公式の JSON を読めるこの構成を推奨する。
3. Rust 側で安全な VarBuilder::from_buffered_safetensors から F32 の重みを読み，BertModel::load に渡した。メモリマップ用の unsafe は使用しない。入力に query または passage の接頭辞と半角のコロン・空白を付けて，特殊トークンを有効にし，最大 512 トークンで切り詰めた。1 件ずつパディングなし，token type はゼロ，attention mask を指定して forward を実行した。
4. 最終隠れ層のトークン方向の平均を取り，L2 正規化した。バッチ化する場合はパディングのベクトルを分子と分母から除く必要がある。比較専用に Python 3.12 と ONNX Runtime 1.23.2 CPU で同じ入力を計算した。事前の合格基準はトークン ID の完全一致とコサイン類似度 0.9999 超。
5. Linux の release 版の検証バイナリは約 8.6 MiB。readelf の NEEDED は libgcc_s，libm，libc，動的ローダーのみ。Rust で推論経路を実装できることと，OS の実行時依存が全くないことは区別する。アプリ全体への増分は未計測。

## 比較結果

8 件ともトークン ID が一致し，コサイン類似度は 0.9999999999998 を超えた。成分の最大絶対差は約 1.27 × 10⁻⁷。小規模な数値互換試験であり，文献検索の正解率や INT8 との互換性は判定していない。

| 入力（接頭辞の後） | トークン数 | 最大絶対差 |
| --- | ---: | ---: |
| query　sleep quality | 7 | 5.96e-8 |
| query　運動による睡眠の改善 | 11 | 1.27e-7 |
| passage　Exercise improves sleep. | 10 | 8.20e-8 |
| passage　睡眠の質を運動習慣から検討した。 | 15 | 8.57e-8 |
| passage　We propose a novel algorithm for mesh partitioning. | 16 | 7.08e-8 |
| query　ニューラルネットワーク | 10 | 1.01e-7 |
| passage　β-amyloid, naïve — ２０２６ | 16 | 7.82e-8 |
| passage　word と空白の組を 550 回 | 512 | 5.22e-8 |

### SHA-256

- Safetensors FP32　`1a55775f53449dac10a2bcbc312469fac40b96d53198c407081a831f81c98477`
- ONNX FP32　`ca456c06b3a9505ddfd9131408916dd79290368331e7d76bb621f1cba6bc8665`
- tokenizer.json　`0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39`

## 組込み前に残る条件

- 現行の推論境界に，アプリ自身の子プロセスを起動する実装を追加する。モデルファイルは検証したローカルデータのみを許可する。任意コードの実行は認めない。
- FP32 の重みだけで約 449 MiB を要する。起動時のコピー，連続処理，解放後の RSS，入力待ち，CPU スレッド制限を比較する。base，カスタム ONNX，既存 INT8 は別々に採否を決める。
- 埋め込みのキーにエンジン・形式・規則の版を含める。切替前の索引を維持したまま再構築し，途中取消と復旧を試験する。利用ライセンスを再確認し，依存一覧とアプリ内の表示を更新する。

## 再現用の最小構成

独立した Rust 2024 のプロジェクトで，次の依存を設定する。検証時のコードは入力ファイルのパスと体裁を整えて掲載した。作業ディレクトリに照合済みの 3 ファイルを置き，標準入力に `query: sleep quality` など接頭辞を含む 1 行を渡す。出力の 1 要素目がトークン ID，2 要素目が埋め込みとなる。製品の依存には追加しない。

```toml
[dependencies]
candle-core = "=0.9.2"
candle-nn = "=0.9.2"
candle-transformers = "=0.9.2"
tokenizers = { version = "=0.22.2", default-features = false, features = ["fancy-regex"] }
serde_json = "1"
```

```rust
#![forbid(unsafe_code)]
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let config: Config = serde_json::from_slice(&std::fs::read("config.json")?)?;
    let device = &Device::Cpu;
    let mut tokenizer = tokenizers::Tokenizer::from_file("tokenizer.json")?;
    tokenizer.with_padding(None);
    tokenizer.with_truncation(Some(tokenizers::TruncationParams {
        max_length: 512,
        ..Default::default()
    }))?;
    let weights = std::fs::read("model.safetensors")?;
    let vb = VarBuilder::from_buffered_safetensors(weights, DType::F32, device)?;
    let model = BertModel::load(vb, &config)?;
    for line in std::io::stdin().lines() {
        let enc = tokenizer.encode(line?, true)?;
        let tokens = Tensor::new(enc.get_ids(), device)?.unsqueeze(0)?;
        let masks = Tensor::new(enc.get_attention_mask(), device)?.unsqueeze(0)?;
        let hidden = model.forward(&tokens, &tokens.zeros_like()?, Some(&masks))?;
        let row = hidden.squeeze(0)?.mean(0)?;
        let vector = row.broadcast_div(&row.sqr()?.sum_all()?.sqrt()?)?.to_vec1::<f32>()?;
        assert_eq!(vector.len(), 384);
        println!("{}", serde_json::json!([enc.get_ids(), vector]));
    }
    Ok(())
}
```
