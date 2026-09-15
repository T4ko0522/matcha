# matchaのアーキテクチャ

状態: Phase 0からPhase 7まで実行した。日常利用の第一候補はFcitx5 + Mozc、azooKey追加辞書はHold、ニューラル推論は通常変換の同期経路へ入れない。Warabi v2-maxは非同期prediction・offline teacherの研究対象に限定する。latencyの複数run、prediction、長時間memory、Wayland実入力が未測定のため候補版は昇格不可。[Phase 1結果](results/phase1-ajimee.md)、[Phase 2結果](results/phase2-dictionary-poc.md)、[Phase 3結果](results/phase3-mozc-learning.md)、[Phase 4結果](results/phase4-zenzai.md)、[Phase 5結果](results/phase5-release-gate.md)、[Wayland preflight](results/phase6-wayland-preflight.md)、[Phase 7結果](results/phase7-warabi-reranker.md)、[ADR 0004](decisions/0004-keep-mozc-as-daily-engine-and-hold-azookey-extension.md)、[ADR 0005](decisions/0005-keep-neural-inference-out-of-synchronous-conversion.md)、[ADR 0006](decisions/0006-evaluate-warabi-v2-rerankers-separately.md)を参照。

## 目的

Linuxで日常利用できる日本語IMEを、既存資産を利用して構築する。変換精度、自然な候補順位、長文・固有名詞・技術用語への対応、学習、低遅延、Waylandでの安定性、辞書・モデル更新の再現性を評価する。

辞書やエンジンの採用そのものを目的にしない。新たなcostやmapping係数はデータから推定し、大量の人手評価や単語ごとの調整を開発ループにしない。既存エンジンの内部係数はbaselineとして固定し、その再実装・再調整から始めない。

## 文書の役割

| 文書 | 記録する内容 |
|---|---|
| [調査結果](research/ime-engine-investigation.md) | 確認済みの実装、revision、一次資料、未確認事項 |
| [ベンチマーク仕様](benchmark-spec.md) | 比較条件、データ、指標、採用gate |
| [評価基盤設計](evaluation-architecture.md) | adapter、runner、結果形式、状態の分離 |
| [辞書pipeline仕様](dictionary-pipeline-spec.md) | 情報保持、mapping、calibration、build、更新 |
| [Warabi v2評価レポート](reports/warabi-v2-evaluation-2026-09-15.md) | Warabi v2の実測、採否、許諾境界、次の実装順 |
| [ADR 0001](decisions/0001-use-mozc-as-initial-baseline.md) | Mozcを初期baselineにする提案 |
| [ADR 0002](decisions/0002-do-not-use-warabi-sqlite-as-source-of-truth.md) | Warabi完成SQLiteを辞書の正にしない提案 |
| [ADR 0003](decisions/0003-benchmark-before-engine-selection.md) | 最終選定より先に比較基盤を構築する方針 |
| [ADR 0004](decisions/0004-keep-mozc-as-daily-engine-and-hold-azookey-extension.md) | Mozcを日常利用候補として維持し、azooKey拡張を保留する判断 |
| [ADR 0005](decisions/0005-keep-neural-inference-out-of-synchronous-conversion.md) | ニューラル推論を通常変換の同期経路へ入れない判断 |
| [ADR 0006](decisions/0006-evaluate-warabi-v2-rerankers-separately.md) | Warabi v2 rerankerを辞書・エンジン移行から分離して評価する方針と結果 |

## 初期構成と責務

初期baseline・日常利用の第一候補は既存のFcitx5＋Mozcとする。Phase 1でhazkey classicalは精度gate、Zenzai常時同期はlatency gateを満たさなかった。Phase 2ではMozc→azooKeyのMID mappingが独立testを満たさなかった。追加辞書・AIは標準で有効化しない。

日常利用のprofileでは既存学習を利用する。評価用M0の基礎精度は空の隔離profile・学習無効で測り、学習評価は別の固定traceを使う。日常の履歴をM0へ持ち込まない。

```text
アプリケーション / Wayland・XWayland
    ↓
Fcitx5 + 既存Mozc integration
    ↓
Mozcの変換・予測・学習
    ├─ 固定revisionの標準辞書
    ├─ 評価を通過した追加語彙（後続Phase）
    └─ ユーザー辞書・履歴

オフライン: 元辞書 → 構築・校正 → 評価 → version付きartifact
```

- Fcitx5と既存integrationにキーイベント、preedit、候補UI、確定を任せる。
- エンジンに候補生成、順位付け、文節、学習・予測を任せる。
- matchaはまず評価基盤と辞書buildを所有し、既存機能の不足が測定された場合だけruntimeを変更する。
- ユーザー辞書・履歴は配布辞書から分離する。辞書更新・rollbackで上書きしない。

## 比較候補

AはZenzaiを明示的に無効にしたhazkeyと定義する。配布設定のvanilla hazkeyはモデルがあればBになり得るため、別条件で記録する。

| 案 | 品質・coverageの見通し | 学習・prediction・AI | latency・memoryの検証点 |
|---|---|---|---|
| A: hazkey＋azooKey標準辞書 | 古典的変換の基準 | 学習・予測あり、AIなし | 同期IPCと初回辞書読込み |
| B: A＋Zenzai | 文脈・長文での改善を検証 | AI統合済み、学習との相互作用あり | 推論のp95/p99・常駐メモリ |
| C: A＋Warabi由来追加語 | coverage増加と情報欠落の影響を検証 | Aを継承、予測ノイズに注意 | 辞書増大・候補増加 |
| D: A＋元ソース由来追加語 | azooKey系拡張の第一候補 | Aを継承、Bとの組合せも評価可能 | mapping後の分割・検索量 |
| E: Fcitx5＋Warabi Engine | Phase 7で精度・failure・遅延gateを不通過 | 調査revisionで学習・ユーザー辞書・Fcitx5 shellを確認できず | SQLite cacheと同期rerank |
| F: Fcitx5＋Mozc | 初期baseline。拡張効果は未測定 | 既存学習・予測を利用、初期AIなし | 標準版と拡張版の差 |
| G: F＋Warabi v2-max非同期prediction実験 | 変換Top-5で改善の兆候。prediction品質は未測定 | 通常変換と分離してAIを評価 | 鮮度、取消し、常駐memory |

| 案 | 実装コスト | 保守性・Linux統合 | 主なリスク |
|---|---|---|---|
| A | 中 | 既存addon、converter fork依存 | hazkeyのユーザー辞書未実装 |
| B | 試用は低、遅延制御は中〜高 | 推論backendも管理 | 同期推論、要求取消し |
| C | 中〜高 | 欠落情報の補完が必要 | 接続・分割・予測の悪化 |
| D | 高 | 辞書形式とmappingに追随 | 標準辞書の完全な生成レシピは未確認 |
| E | 非常に高い | Fcitx5 shell等の整備が必要 | 日常IME機能の不足 |
| F | 低〜中 | 既存Fcitx5実装、build工程中心 | 拡張語彙による品質退行 |
| G | 中〜高 | 非同期境界とmodel更新を管理 | 古い結果、候補生成上限、約346MiBの短入力peak RSS |

Fを初期基盤とする。Dはmapping gate通過後の対抗実験、Gは独立したpredictionデータを用いる次のAI実験とする。Cは比較用に留め、EのLinux shell開発とBの同期利用は停止する。

## AIの境界

classical、Zenzai常時、ambiguity-based Zenzai、固定top-N rerankをcontextあり・なしで比較する。Zenzaiの既存処理は候補再探索を含み、固定top-N rerankと同一ではない。

Phase 4では推論前に取得できたreading長、空文字を除くcontext有無、候補数、古典変換時間の単一条件を比較した。A0だけのdev p95がM0 + 20msの相対gateを超えたため、実行可能な選択規則はなかった。候補score差、上位候補entropy、分割差、学習候補の有無を使う選択器は、adapterから必要な値を取得して独立データを固定できるまで実装しない。候補entropyをラティス全体のentropyとは呼ばない。

Phase 7では、Warabi v2-liteは保存済みhazkey候補のTop-1を低下させた。v2-maxは43.0%から51.0%へ改善したが、候補生成込み要求応答p95は224.0msで同期gateを満たさなかった。maxは非同期prediction、offline teacher、候補分布を合わせた小型modelの再学習で評価を続ける候補とする。prediction改善はまだ測定していない。この結果は既に探索に使ったAJIMEE 200件の単一runであり、release証拠には使わない。

非同期predictionを導入する場合は要求番号で古い結果を破棄する。確定済みテキストと選択中の候補を後着結果で変更しない。呼出し頻度の削減とモデル常駐メモリの削減は別に評価する。

## ロードマップ

| Phase | 変更箇所・成果物 | gate | rollback・停止条件 |
|---|---|---|---|
| 0: 評価契約 | 共通schema、データ固定、指標・adapter契約 | 単位・順位が比較可能、ラベル漏洩なし | 契約不一致・データ混入 |
| 1: baseline | Mozc/hazkeyの再現build・adapter・実アプリ測定 | M0/A0/B0/B1のheadless再現、次に実アプリ測定 | A0は精度不合格、B0/B1常時同期は遅延不合格 |
| 2: 辞書PoC | Mozc/azooKey import、mapping、校正、標準辞書roundtrip | serializationと校正はPass。MID mappingでD0を停止 | MID/joint精度・coverage不足 |
| 3: 学習 | 隔離profileの自動trace。2位候補の反復確定 | 順位改善・helper再起動後保持・control不変はPass | 取消し・訂正・長期traceは未評価 |
| 4: 文脈・AI | xsmall常時同期、単一条件の選択実行 | A0単体でM0相対p95を超過し、実行可能規則なし | 同期AIを停止。次は非同期predictionだけを検討 |
| 5: 自動更新 | hash照合、JSON gate、昇格判定、rollback先を持つmanifest | 決定的生成Pass、候補版はblocking gateにより昇格不可 | Fail・Unmeasured・schema不一致で停止 |
| 6: Wayland preflight | session・Fcitx5・Mozc・対象appの読取検査 | 実機試験を開始できる状態を確認 | 自動入力・画面反映は未測定 |
| 7: Warabi v2 | model/dictionary lock、Linux build、engine比較、A0 trace rerank | maxの精度改善を観測、全同期構成は遅延gate不通過 | lite・Warabi Engineを停止。maxは非同期研究だけ継続 |
| 8: 非同期prediction | Mozc通常変換を維持したrequest ID付きprediction PoC。候補5/32件を分離比較 | keystroke saving改善、古い結果0、通常変換latency非劣化 | 鮮度違反、UIちらつき、memory超過で停止 |

数値gateの正は[ベンチマーク仕様](benchmark-spec.md)とする。既存機能がgateを満たす場合、その機能を作り直さない。最終エンジンの変更は、比較結果と新しいADRで記録する。
