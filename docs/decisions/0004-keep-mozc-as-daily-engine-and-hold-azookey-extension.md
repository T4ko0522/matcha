# ADR 0004: 日常利用エンジンはMozcを維持し、azooKey辞書拡張を保留する

## Status

- Accepted

## Decision Drivers

- 日常変換の精度とtail latencyを同時に満たすこと。
- 標準辞書のCID、MID、word value、接続行列を壊さないこと。
- POS、接続、costを人手で調整せず、独立holdoutで検証すること。
- Linux / Wayland統合と学習・predictionを既存資産から利用すること。

## Context

- AJIMEE 200件では、Mozc M0のTop-1は50.0%、変換trigger p95は5.0msだった。
- hazkey classical A0はTop-1 43.0%、p95 30.8msで、M0に対する精度gateを満たさなかった。
- Zenzai常時実行B0はTop-1 83.5%まで改善したが、p95 250.0msでlatency gateを満たさなかった。
- azooKey標準辞書583,078 entryは、読出し、再build、再読込み後も全entryと全辞書バイナリがbit単位で一致した。`cb/`、`p/`、`mm.binary`も不変だった。
- MozcとazooKeyの一意な共通語226,365 pairから左右ID→LCID/RCID/MIDを学習した。devで選んだjoint ruleのtest精度は78.6%、coverageは0.041%だった。
- 個別診断ではCID pairはtest精度99.19%、coverage 19.91%だった。一方、MIDはtest精度88.46%、coverage 0.076%で、joint mappingを実用語彙へ適用できない。

## Options Considered

- Fcitx5 + Mozcを日常利用の基準として維持し、独立した学習・prediction・Wayland試験を進める。
- hazkey + azooKey標準辞書へ切り替える。
- Mozc由来語彙をazooKey形式へ変換し、MID fallbackまたは一般MIDで投入する。
- Zenzaiを全変換で同期実行する。

## Decision

- 日常利用の第一候補はFcitx5 + Mozcとする。
- hazkey + azooKey系は研究用比較構成として維持する。
- Mozc由来のazooKey追加辞書D0は、MID mappingと全文変換benchmarkがgateを満たすまでHoldとする。一般MIDへの一括fallbackや低精度MIDを使った辞書を生成・配布しない。
- Zenzaiは常時同期経路へ入れない。小型モデル、条件付き実行、非同期predictionを独立variantとして測定する。
- azooKeyのbit同一roundtrip実装は、将来の安全な辞書実験に再利用する。

## Consequences

- Positive: 既存のLinux統合、学習、predictionと低遅延なclassical conversionを利用できる。
- Positive: 不完全なMIDや未校正costでazooKey標準辞書の順位・分割を退行させない。
- Negative: ZenzaiがAJIMEEで示した精度向上は、標準の同期変換では利用しない。
- Negative: azooKey拡張用に実装したimport、mapping、calibration、builderは、直ちに日常IMEへ入らない。
- Follow-up: Mozc baselineのWayland実機、学習trace、prediction、memory、startupを測定する。
- Follow-up: MIDはPOSの単純写像から切り離し、文脈またはazooKey側の意味クラスタ教師を使う方式だけを再評価する。

## Adoption and Exceptions

- D0を再開するには、独立testでLCID/RCID/MID tuple精度99%以上かつcoverageを事前定義し、標準辞書不変・一般文非劣性・対象カテゴリ改善・latency gateをすべて満たす。
- AI variantを標準化するには、通常変換p95がM0 + 20ms以内かつ50ms以下、p99 100ms以下を満たし、classicalに対する精度改善を独立holdoutで確認する。
- gate未達のvariantはartifactを研究結果として保存できるが、配布辞書や日常profileへ昇格させない。
- 例外は新しいADRで、固定データ・コード・モデル・辞書hashと再現可能なbenchmarkを示す。
