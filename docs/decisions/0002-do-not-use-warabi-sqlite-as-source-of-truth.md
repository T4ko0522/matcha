# ADR 0002: Warabi完成SQLiteを辞書の正にしない

## 状態

Proposed — 2026-09-15。調査に基づく辞書構築方針案。

## 背景

Warabiの完成SQLiteはreading/surface/cost等を保持するが、POS・左右ID・接続行列・元costを保持しない。Mozc importerで左右IDを破棄している。統計的calibrationに固定penaltyも併用する。[schema](https://github.com/fa0311/warabi-tools/blob/4189adff66a44612a691dcd88b34f28b25279543/src/ime_context_tools/dictionary/build_dictionary_packs.py#L329)、[importer](https://github.com/fa0311/warabi-tools/blob/4189adff66a44612a691dcd88b34f28b25279543/src/ime_context_tools/dictionary/build_ime_dictionary.py#L99)

標準辞書の高品質な情報を維持し、新しい係数をデータから算出するという要件に対し、欠落後の形式を正にすると不要な復元が必要になる。

## 決定案

追加辞書は必要な元ソースを直接取得し、情報を保持する中間形式から構築する。標準辞書の既存解析・score・接続行列を優先する。

完成SQLiteはcoverage比較用には使えるが、統合の正としない。Warabiのソース一覧・出典管理・共通語calibrationの考え方は参考にする。許諾未確認のtoolsコードを直接流用しない。

## 影響

- 利点: 左右ID・POS・活用・元costを利用でき、後の校正を再現できる。
- 負担: sourceごとのimporter・license管理・mappingが必要になる。
- 限界: 元情報を保持しても、異なるエンジンへ完全に写せる保証はない。
- 後続: [辞書pipeline仕様](../dictionary-pipeline-spec.md)に沿い、まず1ソースで検証する。

## 適用と見直し

中間データとartifactのmanifestに元revision・hash・変換履歴を残す。情報欠落、標準語の改変、評価退行があれば採用しない。

Warabi側で必要情報の保持と再現buildが提供された場合は、同条件の評価と出典を添えてプロジェクト管理者が再検討し、新しいADRへ記録する。
