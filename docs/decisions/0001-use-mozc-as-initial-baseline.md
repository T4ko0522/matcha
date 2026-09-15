# ADR 0001: Mozcを初期baselineにする

## 状態

Proposed — 2026-09-15。調査に基づく初期方針案。最終エンジンの採用決定ではない。

## 背景

日常利用には変換だけでなく単語登録・学習・予測・Linux統合が必要になる。Mozcには既存実装がある。調査時のhazkeyは学習・予測・Zenzaiを利用できる一方、ユーザー辞書は未実装。WarabiのFcitx5 shellと確定履歴学習は公開コードで確認できない。[調査結果](../research/ime-engine-investigation.md)

変換精度・latencyの横断比較は未実施であり、Mozcの品質優位は確認していない。

## 決定案

固定revisionのFcitx5＋Mozcを初期baselineと日常利用候補にする。初期版では標準辞書・既存学習を利用し、辞書拡張やAIは評価後に採用する。

日常利用profileと評価用M0は分離する。M0の基礎精度は空profile・学習無効で測定し、既存学習の効果は独立したtraceで評価する。

hazkey＋元ソース由来追加辞書を対抗実験、ZenzaiをAIの効果確認に残す。未測定の段階で最終エンジンを固定する案は採らない。

## 影響

- 利点: Linux shellや学習を再実装せず、評価と語彙更新から始められる。
- 負担: Mozcのbuild・追加辞書形式へ対応する必要がある。
- 後続: [評価仕様](../benchmark-spec.md)に沿ってM0とhazkey各条件を測る。拡張版は独立variantにする。

## 適用と見直し

baselineのrevision・辞書・設定をmanifestで固定し、比較時に混在させない。最終選定は[ADR 0003](0003-benchmark-before-engine-selection.md)に従う。

変更案には同条件の品質・操作・遅延・保守負担の証拠を添え、プロジェクト管理者が新しいADRで判断する。基準と測定結果の未確定事項は[アーキテクチャ](../architecture.md)から参照する。
