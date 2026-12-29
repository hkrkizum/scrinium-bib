# Linux 配布版の外部ライブラリ

[licenses](licenses/) には実行ファイルに組み込む libxkbcommon，libxkbcommon-x11，libxcb-xkb とプロトコル定義の権利表示を収録する。[リンク方式と検証手順](../docs/internal/linux-29-runtime-ja.md)を参照。

D-Bus の通信に使う zbus 5 系は，上流で修正されたため v0.10.2 から crates.io の配布版を使う。以前のローカルコピーと Rust の検査対象から外していたファイルの一覧は廃止した。5 系と 6 系の両方を Cargo.lock で固定し，`mise run library:check` で検査する。
