# 設計，実装計画と検証記録

このディレクトリには，検討時点の仕様や試験結果を残しています。現行の操作と検証コマンドは [利用者向けマニュアル](../README.md) と [開発者マニュアル](../development-ja.md) を参照してください。

## 画面に依存しないサービスと保存の境界

[今回のレビューと判断](headless-75-ja.md) · [画面ごとの処理](gui-boundaries-75-ja.md) · [保存側の判断と制約](storage-boundaries-75-ja.md) · [サービスごとの依存先と差し替え](injection-75-ja.md)

[残課題と優先順位](headless-review-76-ja.md) · [v0.13.2〜v0.13.5 の実装計画](headless-plan-76-ja.md) · [実装結果と検証記録](headless-results-76-ja.md) · [性能結果の確認と基準値の収集](../performance-ja.md)

## v0.13.x の改善

[画面とサービスの責務分離・回帰確認](service-boundaries-ja.md) · [性能 QA の運用と測定条件](performance-qa-ja.md)

[実装レビュー](v0.13.0-review-ja.md) · [実装計画と受入条件](v0.13.x-plan-ja.md) · [改善結果と再測定](v0.13.x-results-ja.md)

## 研究プロジェクトと文献分析

[v0.13.0](https://github.com/hkrkizum/scrinium-bib/releases/tag/v0.13.0) で研究プロジェクト，PDF 全文索引，レビューと文献分析を公開しました。現行の[操作手順](../research-ja.md)と[依存方向](../architecture-ja.md#研究プロジェクトの判定と共有文献)を先に参照してください。下記は各段階での記録です。意味検索の初回設定には RTen INT8 を採用し，ONNX Runtime と Candle も選べます。

- [要求仕様書 草案 1.0](research-requirements-ja.md) · [現行実装との対応と開発計画](research-plan-ja.md)
- [最初の実装と検証結果](research-results-ja.md) · [DB と復旧](research-db-ja.md) · [PDF の原文と位置](research-pdf-ja.md) · [日英検索と CPU 推論](research-search-ja.md)
- [段階 1B・1C の実装と試験](research-1bc-results-ja.md) · [段階 2 の PDF 全文索引と根拠の確認](research-2-results-ja.md) · [段階 3 の二段階選別と PRISMA](research-3-results-ja.md) · [研究プロジェクトの操作](../research-ja.md)
- [段階 4 の検索・推薦の実装と試験](research-4-results-ja.md) · [ローカル ONNX モデルの設定と推論試験](research-4-onnx-ja.md)
- [段階 5 の文献マップ，関係の表示と選別支援](research-5-results-ja.md) · [公開論文でのテーマ分類と優先順位の評価](research-5-evaluation-ja.md)
- [段階 5 終了時の設計レビュー](research-5-architecture-review-ja.md) · [段階 6 に進む前の修正計画](research-5-repair-plan-ja.md)
- [段階 5 の設計と性能のレビュー](research-5-performance-ja.md) · [5A〜5H の実装計画](research-5-maturity-plan-ja.md) · [5A〜5F の実装結果と性能比較](research-5-maturity-results-ja.md) · [Candle と Rust 版 tokenizers の試験](research-5-candle-ja.md) · [5G の実装結果と実論文 150 件の比較](research-5-candle-results-ja.md)
- [段階 5G-1〜5G-6 の実論文・PDF 全文での推論比較と採用案](research-5-inference-results-ja.md)
- [段階 5G の推論比較と高速化の実装計画](research-5-inference-plan-ja.md)
- [公開論文 150 件の選定](research-oa-ja.md) · [実験用ライブラリ](research-oa-library-ja.md) · [SPECTER2・E5・従来手法の比較](research-specter-ja.md) · [E5 の大きさ・精度と BM25 の追加比較](research-e5-ja.md)

## v0.12.x の開発

- [引用 ID と表示ラベルの技術検証](citation-id-q2-ja.md) · [v0.12.0 の実装計画](v0.12.0-plan-ja.md)
- [v0.11.6 と v0.12.0 の実装・検証記録](v0.12.0-results-ja.md)

## v0.11.x の開発

- [v0.11.5 の安定性レビュー](v0.11.5-review-ja.md) · [v0.11.6 の修正計画](v0.11.6-plan-ja.md)

- [v0.11.4 の再レビュー](v0.11.4-review-ja.md) · [取込・投稿記録・応答性の計画](v0.11.5-plan-ja.md)
- [v0.11.5 の実装と検証記録](v0.11.5-results-ja.md)

- [コマンドの実行結果と通知の視認性](notifications-41-ja.md)

- [Windows 単体版とインストーラの配布](windows-installer-39-ja.md) · [同意画面，インストール先と設定の削除](windows-installer-41-ja.md)

- [v0.10.5 の再レビュー](v0.10.5-review-ja.md) · [データ保全と引用管理の実装計画](v0.11.x-plan-ja.md)
- [v0.11.0 の実装と検証記録](v0.11.0-results-ja.md) · [10 万件の検索計測](search-35-ja.md)
- [v0.11.0 の再レビュー](v0.11.0-review-ja.md) · [投稿・改訂とデータ保全の計画](v0.11.1-plan-ja.md)
- [v0.11.1 の実装と検証記録](v0.11.1-results-ja.md)
- [v0.11.1 の再レビュー](v0.11.1-review-ja.md) · [取込・復元の保護と投稿前チェックの計画](v0.11.2-plan-ja.md)
- [v0.11.2 向けの修正と検証記録](v0.11.2-results-ja.md) · [原稿プレビューを閉じた後のメモリ](memory-37-ja.md)
- [画面試験の並列化と GitHub Actions での計測](ci-38-ja.md)

## v0.10.x の保守

- [v0.10.5 の検索・執筆・安定化と計測](v0.10.5-results-ja.md) · [依存ライブラリの保守状況](v0.10.5-dependencies-ja.md)
- [v0.10.4 の保全とキーボード操作](v0.10.4-plan-ja.md) · [v0.10.3 の再レビューとロードマップ](v0.10.3-review-ja.md)

- [GitHub Actions の実行時間とキャッシュの効果](ci-31-ja.md)
- [v0.10.2 の Linux 配布と起動試験](linux-29-runtime-ja.md)
- [v0.10.1 の再レビュー，修正と残課題](v0.10.1-review-ja.md)

## v0.10.0 向けの実装と検証

Scrinium Bib は Word や Writer で保存した原稿を読み取り，仮引用を整形して別名で出力します。計画書の 0.10.0～0.10.12 は開発の区切りを示します。

- [実装範囲と回帰試験](v0.10.x-plan-ja.md) · [Linux での検証手順](../development-ja.md#原稿ファイルを検証する)
- [GPUI による本文の更新と WordCraft によるページ表示・PDF 出力](docx-27-preview-ja.md) · [ODT の設計と検証](v0.10.x-plan-ja.md#odt-の設計と検証)
- [DOCX の計測結果](v0.10.x-plan-ja.md#計測結果) · [ODT 対応後の配布検査と計測](v0.10.x-plan-ja.md#odt-対応後の配布検査と計測)

## 過去の設計と試験記録

以下には廃止した実装や当時のコマンドも含まれます。Word COM アドインと Writer の UNO 拡張機能は v0.10.0 のビルド・配布対象外です。[旧版からの更新手順](../distribution-ja.md#旧版からの更新)を参照してください。

### v0.9.x　アドイン不要の Word 執筆

- [WordCraft と DOCX の調査](docx-25-research-ja.md) · [実装計画と合格条件](v0.9.x-plan-ja.md) · [往復試験と採否](docx-25-results-ja.md)

### v0.8.x　LibreOffice Writer 拡張機能

- [技術検証と DOCX の互換性](writer-24-research-ja.md) · [実装計画と合格条件](v0.8.x-plan-ja.md)

### v0.7.x　執筆プロジェクト

- [画面構成と執筆フロー](writing-projects-ux-ja.md) · [実装計画と合格条件](v0.7.x-plan-ja.md)

### v0.6.x　Word COM アドインの試作

- [方式と引用データの調査](word-19-research-ja.md) · [実装計画と合格条件](v0.6.x-plan-ja.md) · [初回検証](word-19-results-ja.md) · [引用挿入と試験版の検証](word-20-results-ja.md) · [複数引用・原稿の整形・Word 標準 DOCX](word-21-results-ja.md)

### 執筆支援と性能改善

- [単体配布と Hayro 統合後の検証](pdf-18-ja.md) · [PDFium と Hayro の初回比較](pdf-17/README.md)
- [v0.5.0 のレビューと列ソートの予備計測](v0.5.0-review-ja.md)
- [v0.5.x 実装計画と検証結果](v0.5.x-plan-ja.md)
- [13 列の昇降順と検索の実測](search-15-ja.md) · [設定の読込と待機中のメモリ](memory-15-ja.md)
- [10 万件の検索と一覧取得](search-14-ja.md)
- [文献選択と PDF 閲覧時のメモリ使用量](memory-14-ja.md)
- [保存ビュー，原稿と Quarto の操作](../writing-ja.md) · [オフラインの出力試験](../development-ja.md#quarto-で文献の対応を確認する)

### v0.4.x

- [v0.4.2 公開後の残課題と v0.5.0 の開発計画案](v0.4.3-v0.5.0-plan-ja.md)
- [v0.4.1 の全体レビュー](v0.4.x-review-ja.md) と [改修計画](v0.4.x-plan-ja.md)
- [v0.4.2 の実装結果と再レビュー](v0.4.x-results-ja.md)
- [PDF 拡大時の描画比較](v0.4.x-pdf-review-ja.md)

### 機能別の調査と計測

| 機能 | 設計と評価 |
| --- | --- |
| 文献管理 | [書誌項目と文献タイプの比較](scrinium-metadata-ja.md) · [実装計画](scrinium-plan-ja.md) · [統合試験と 10 万件の計測](library-results-ja.md) |
| 出力スタイル | [競合調査と実装計画](scrinium-style-plan-ja.md)（[6 書式の比較](scrinium-style-plan-ja.md#出力スタイルの比較と実装計画)） · [整形時間とメモリの計測](style-performance-ja.md) |

### 初期の要求と試験記録

- [要求仕様書](rust_reference_manager_requirements_ja.md) · [初回の実装計画](initial_implementation_plan_ja.md) · [開発環境の検証記録](environment.md)
- P1 の [文献登録](p1_registration_ja.md) · [文献検索](p1_search_ja.md) · [登録画面](p1_library_ja.md) · [書誌編集](p1_edit_ja.md)
- P1 の [分類](p1_labels_ja.md) · [ごみ箱と復元](p1_trash_ja.md) · [10 万件の検索とページ移動](p1_performance_ja.md)
