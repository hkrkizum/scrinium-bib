# ページの原文と位置を照合する

v0.12.0 系の初回調査と，段組み修正後の 7e90c02 が対象です。[調査時の挙動](../../docs/internal/research/research-pdf-ja.md)と現行の判定を区別します。

Nushell と Rust を使い，`nu --no-config-file experiments/pdf51/run.nu` を実行します。[計測処理](probe.rs.in)を一時コピーのテストに組み込んで合成 PDF を作ります。合字の一致範囲と左右の列の分離を確認し，文字数，抽出時間とメモリを表示します。対象のテストは 1 件です。
