# 設計，実装計画と検証記録

このディレクトリには，検討時点の仕様や試験結果を残しています。現行の操作と検証コマンドは [利用者向けマニュアル](../README.md) と [開発者マニュアル](../development-ja.md) を参照してください。

[見本・実験・文書の移行記録](reviews/documentation-77-ja.md) · [比較実験の再現手順](../../experiments/README.md)

## v0.13.2 公開後の独立レビュー

[設計・データ保全・QA の再レビュー](reviews/architecture-qa-82-ja.md) · [行カバレッジとプロパティベーステストの試行](research/coverage-properties-82-ja.md) · [ドメイン規則の試験設計と対象範囲](research/domain-properties-83-ja.md)

## マージ前の独立レビュー

[発見した問題と再現結果](reviews/merge-review-79-ja.md) · [R01〜R14 の修正計画](plans/merge-fixes-80-ja.md)

## QA の移行と検証

[QA の移行結果と未確認項目](reviews/qa-results-77-ja.md) · [旧実行経路と検査台帳](research/qa-inventory-ja.md) · [文献登録の比較試験](research/qa-parity-ja.md) · [移行前の Build の所要時間](research/qa-timing-ja.md)

## 画面に依存しないサービスと保存の境界

[今回のレビューと判断](reviews/headless-75-ja.md) · [画面ごとの処理](reviews/gui-boundaries-75-ja.md) · [保存側の判断と制約](reviews/storage-boundaries-75-ja.md) · [サービスごとの依存先と差し替え](plans/injection-75-ja.md)

[残課題と優先順位](reviews/headless-review-76-ja.md) · [v0.13.2〜v0.13.5 の実装計画](plans/headless-plan-76-ja.md) · [実装結果と検証記録](reviews/headless-results-76-ja.md) · [性能結果の確認と基準値の収集](../performance-ja.md)

## v0.13.x の改善

[画面とサービスの責務分離・回帰確認](plans/service-boundaries-ja.md) · [性能 QA の運用と測定条件](plans/performance-qa-ja.md)

[実装レビュー](reviews/v0.13.0-review-ja.md) · [実装計画と受入条件](plans/v0.13.x-plan-ja.md) · [改善結果と再測定](reviews/v0.13.x-results-ja.md)

## 研究プロジェクトと文献分析

[v0.13.0](https://github.com/hkrkizum/scrinium-bib/releases/tag/v0.13.0) で研究プロジェクト，PDF 全文索引，レビューと文献分析を公開しました。現行の[操作手順](../research-ja.md)と[依存方向](../architecture-ja.md#研究プロジェクトの判定と共有文献)を先に参照してください。下記は各段階での記録です。意味検索の初回設定には RTen INT8 を採用し，ONNX Runtime と Candle も選べます。

- [要求仕様書 草案 1.0](plans/research-requirements-ja.md) · [現行実装との対応と開発計画](plans/research-plan-ja.md)
- [最初の実装と検証結果](reviews/research-results-ja.md) · [DB と復旧](research/research-db-ja.md) · [PDF の原文と位置](research/research-pdf-ja.md) · [日英検索と CPU 推論](research/research-search-ja.md)
- [段階 1B・1C の実装と試験](reviews/research-1bc-results-ja.md) · [段階 2 の PDF 全文索引と根拠の確認](reviews/research-2-results-ja.md) · [段階 3 の二段階選別と PRISMA](reviews/research-3-results-ja.md) · [研究プロジェクトの操作](../research-ja.md)
- [段階 4 の検索・推薦の実装と試験](reviews/research-4-results-ja.md) · [ローカル ONNX モデルの設定と推論試験](research/research-4-onnx-ja.md)
- [段階 5 の文献マップ，関係の表示と選別支援](reviews/research-5-results-ja.md) · [公開論文でのテーマ分類と優先順位の評価](research/research-5-evaluation-ja.md)
- [段階 5 終了時の設計レビュー](reviews/research-5-architecture-review-ja.md) · [段階 6 に進む前の修正計画](plans/research-5-repair-plan-ja.md)
- [段階 5 の設計と性能のレビュー](research/research-5-performance-ja.md) · [5A〜5H の実装計画](plans/research-5-maturity-plan-ja.md) · [5A〜5F の実装結果と性能比較](reviews/research-5-maturity-results-ja.md) · [Candle と Rust 版 tokenizers の試験](research/research-5-candle-ja.md) · [5G の実装結果と実論文 150 件の比較](reviews/research-5-candle-results-ja.md)
- [段階 5G-1〜5G-6 の実論文・PDF 全文での推論比較と採用案](reviews/research-5-inference-results-ja.md)
- [段階 5G の推論比較と高速化の実装計画](plans/research-5-inference-plan-ja.md)
- [推論エンジンの比較仕様](plans/research-5-inference-spec-ja.md) · [選定案と判断理由](research/research-5-inference-decision-ja.md)
- [公開論文 150 件の選定](research/research-oa-ja.md) · [実験用ライブラリ](research/research-oa-library-ja.md) · [SPECTER2・E5・従来手法の比較](research/research-specter-ja.md) · [E5 の大きさ・精度と BM25 の追加比較](research/research-e5-ja.md)

## v0.12.x の開発

- [引用 ID と表示ラベルの技術検証](research/citation-id-q2-ja.md) · [v0.12.0 の実装計画](plans/v0.12.0-plan-ja.md)
- [v0.11.6 と v0.12.0 の実装・検証記録](reviews/v0.12.0-results-ja.md)

## v0.11.x の開発

- [v0.11.5 の安定性レビュー](reviews/v0.11.5-review-ja.md) · [v0.11.6 の修正計画](plans/v0.11.6-plan-ja.md)

- [v0.11.4 の再レビュー](reviews/v0.11.4-review-ja.md) · [取込・投稿記録・応答性の計画](plans/v0.11.5-plan-ja.md)
- [v0.11.5 の実装と検証記録](reviews/v0.11.5-results-ja.md)

- [コマンドの実行結果と通知の視認性](research/notifications-41-ja.md)

- [Windows 単体版とインストーラの配布](research/windows-installer-39-ja.md) · [同意画面，インストール先と設定の削除](research/windows-installer-41-ja.md)

- [v0.10.5 の再レビュー](reviews/v0.10.5-review-ja.md) · [データ保全と引用管理の実装計画](plans/v0.11.x-plan-ja.md)
- [v0.11.0 の実装と検証記録](reviews/v0.11.0-results-ja.md) · [10 万件の検索計測](research/search-35-ja.md)
- [v0.11.0 の再レビュー](reviews/v0.11.0-review-ja.md) · [投稿・改訂とデータ保全の計画](plans/v0.11.1-plan-ja.md)
- [v0.11.1 の実装と検証記録](reviews/v0.11.1-results-ja.md)
- [v0.11.1 の再レビュー](reviews/v0.11.1-review-ja.md) · [取込・復元の保護と投稿前チェックの計画](plans/v0.11.2-plan-ja.md)
- [v0.11.2 向けの修正と検証記録](reviews/v0.11.2-results-ja.md) · [原稿プレビューを閉じた後のメモリ](research/memory-37-ja.md)
- [画面試験の並列化と GitHub Actions での計測](research/ci-38-ja.md)

## v0.10.x の保守

- [v0.10.5 の検索・執筆・安定化と計測](reviews/v0.10.5-results-ja.md) · [依存ライブラリの保守状況](reviews/v0.10.5-dependencies-ja.md)
- [v0.10.4 の保全とキーボード操作](plans/v0.10.4-plan-ja.md) · [v0.10.3 の再レビューとロードマップ](reviews/v0.10.3-review-ja.md)

- [GitHub Actions の実行時間とキャッシュの効果](research/ci-31-ja.md)
- [v0.10.2 の Linux 配布と起動試験](research/linux-29-runtime-ja.md)
- [v0.10.1 の再レビュー，修正と残課題](reviews/v0.10.1-review-ja.md)

## v0.10.0 向けの実装と検証

Scrinium Bib は Word や Writer で保存した原稿を読み取り，仮引用を整形して別名で出力します。計画書の 0.10.0～0.10.12 は開発の区切りを示します。

- [実装範囲と回帰試験](plans/v0.10.x-plan-ja.md) · [Linux での検証手順](../development-ja.md#原稿ファイルを検証する)
- [GPUI による本文の更新と WordCraft によるページ表示・PDF 出力](reviews/docx-27-preview-ja.md) · [ODT の設計と検証](plans/v0.10.x-plan-ja.md#odt-の設計と検証)
- [DOCX の計測結果](plans/v0.10.x-plan-ja.md#計測結果) · [ODT 対応後の配布検査と計測](plans/v0.10.x-plan-ja.md#odt-対応後の配布検査と計測)

## 過去の設計と試験記録

以下には廃止した実装や当時のコマンドも含まれます。Word COM アドインと Writer の UNO 拡張機能は v0.10.0 のビルド・配布対象外です。[旧版からの更新手順](../distribution-ja.md#旧版からの更新)を参照してください。

### v0.9.x　アドイン不要の Word 執筆

- [WordCraft と DOCX の調査](research/docx-25-research-ja.md) · [実装計画と合格条件](plans/v0.9.x-plan-ja.md) · [往復試験と採否](reviews/docx-25-results-ja.md)

### v0.8.x　LibreOffice Writer 拡張機能

- [技術検証と DOCX の互換性](research/writer-24-research-ja.md) · [実装計画と合格条件](plans/v0.8.x-plan-ja.md)

### v0.7.x　執筆プロジェクト

- [画面構成と執筆フロー](plans/writing-projects-ux-ja.md) · [実装計画と合格条件](plans/v0.7.x-plan-ja.md)

### v0.6.x　Word COM アドインの試作

- [方式と引用データの調査](research/word-19-research-ja.md) · [実装計画と合格条件](plans/v0.6.x-plan-ja.md) · [初回検証](reviews/word-19-results-ja.md) · [引用挿入と試験版の検証](reviews/word-20-results-ja.md) · [複数引用・原稿の整形・Word 標準 DOCX](reviews/word-21-results-ja.md)

### 執筆支援と性能改善

- [単体配布と Hayro 統合後の検証](research/pdf-18-ja.md) · [PDFium と Hayro の初回比較](research/pdf-17-ja.md)
- [v0.5.0 のレビューと列ソートの予備計測](reviews/v0.5.0-review-ja.md)
- [v0.5.x 実装計画と検証結果](plans/v0.5.x-plan-ja.md)
- [13 列の昇降順と検索の実測](research/search-15-ja.md) · [設定の読込と待機中のメモリ](research/memory-15-ja.md)
- [10 万件の検索と一覧取得](research/search-14-ja.md)
- [文献選択と PDF 閲覧時のメモリ使用量](research/memory-14-ja.md)
- [保存ビュー，原稿と Quarto の操作](../writing-ja.md) · [オフラインの出力試験](../development-ja.md#quarto-で文献の対応を確認する)

### v0.4.x

- [v0.4.2 公開後の残課題と v0.5.0 の開発計画案](plans/v0.4.3-v0.5.0-plan-ja.md)
- [v0.4.1 の全体レビュー](reviews/v0.4.x-review-ja.md) と [改修計画](plans/v0.4.x-plan-ja.md)
- [v0.4.2 の実装結果と再レビュー](reviews/v0.4.x-results-ja.md)
- [PDF 拡大時の描画比較](reviews/v0.4.x-pdf-review-ja.md)

### 機能別の調査と計測

| 機能 | 設計と評価 |
| --- | --- |
| 文献管理 | [書誌項目と文献タイプの比較](research/scrinium-metadata-ja.md) · [実装計画](plans/scrinium-plan-ja.md) · [統合試験と 10 万件の計測](reviews/library-results-ja.md) |
| 出力スタイル | [競合調査と実装計画](plans/scrinium-style-plan-ja.md)（[6 書式の比較](plans/scrinium-style-plan-ja.md#出力スタイルの比較と実装計画)） · [整形時間とメモリの計測](research/style-performance-ja.md) |

### 初期の要求と試験記録

- [要求仕様書](plans/rust_reference_manager_requirements_ja.md) · [初回の実装計画](plans/initial_implementation_plan_ja.md) · [開発環境の検証記録](reviews/environment.md)
- P1 の [文献登録](reviews/p1_registration_ja.md) · [文献検索](reviews/p1_search_ja.md) · [登録画面](reviews/p1_library_ja.md) · [書誌編集](reviews/p1_edit_ja.md)
- P1 の [分類](reviews/p1_labels_ja.md) · [ごみ箱と復元](reviews/p1_trash_ja.md) · [10 万件の検索とページ移動](reviews/p1_performance_ja.md)
