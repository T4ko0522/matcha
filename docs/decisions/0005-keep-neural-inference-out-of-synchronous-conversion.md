# ADR 0005: ニューラル推論を通常変換の同期経路へ入れない

## Status

- Accepted

## Decision Drivers

- 通常変換のp95を50ms以下、p99を100ms以下に保つこと。
- AIが返るまで入力、候補移動、確定を止めないこと。
- 精度改善と追加遅延を同じ固定データで評価すること。
- 古い推論結果で確定済みテキストや選択中候補を変更しないこと。

## Context

- zenz-v3.1-smallの常時同期実行はTop-1 83.5%だったが、変換trigger p95 250.0ms、p99 378.0msだった。
- zenz-v3.1-xsmallはcontextなしでTop-1 65.0%、p95 156.9ms、p99 214.2ms、contextありでTop-1 69.5%、p95 144.3ms、p99 264.1msだった。
- 選択実行の相対p95上限はM0 4.96ms + 20ms = 24.96msである。A0だけのdev p95が32.49msだったため、AIを呼ばない状態でも制約を超え、実行可能な規則はなかった。testのA0 Top-1は42.2%でMozc基準50.0%にも届かなかった。
- 正解を使うoracleではAI呼出budget 10%でTop-1 51.4%となり、より良い選択器の余地はある。ただし実運用で正解は利用できない。
- Phase 7でWarabi v2も分離評価した。hazkey Top-5へのv2-max rerankはTop-1 51.0%だったが候補生成込み要求応答p95 224.0ms、v2-liteはTop-1 36.5%だったため、同期経路へ入れない判断は変わらない。

## Options Considered

- smallまたはxsmall Zenzaiを全変換で同期実行する。
- 安価な単一条件でZenzaiを選択実行する。
- 複数特徴の選択器を学習し、通常変換で同期実行する。
- Zenzaiを通常変換から外し、非同期predictionだけで評価する。

## Decision

- small・xsmall Zenzaiを通常変換の同期経路へ入れない。
- 今回のA0ベース選択実行を日常profileへ採用しない。
- 日常利用の通常変換はFcitx5 + Mozcを維持する。
- 次のAI実験は非同期predictionとして分離する。要求番号を付け、古い結果を破棄し、ユーザーが候補移動または確定した後は結果を適用しない。
- 複数特徴の同期選択器は、新しい独立評価データと推論前特徴が揃うまで実装しない。

## Consequences

- Positive: 通常変換の応答時間と既存のMozc学習を保てる。
- Positive: AI障害やmodel更新を基本変換から分離できる。
- Negative: AJIMEEで確認したZenzaiのTop-1改善を通常変換へ直接利用しない。
- Negative: 非同期predictionには要求取消し、結果の鮮度、候補UI更新の実装と実機検証が必要になる。
- Follow-up: 固有名詞、技術語、新語、長文を含む独立データを追加する。
- Follow-up: 非同期predictionを実装する場合は品質、初回・常駐memory、p95/p99、ちらつき、取消しを測定する。
- Follow-up: 非同期predictionの最初の比較対象には、Phase 7で精度改善の兆候があったWarabi v2-maxを含める。

## Adoption and Exceptions

- 同期AIを再検討するには、独立testでMozc以上のTop-1、p95がM0 + 20ms以内かつ50ms以下、p99 100ms以下を同時に満たす必要がある。
- 非同期predictionを標準化するには、通常変換のlatencyを退行させず、prediction採用率またはkeystroke savingを独立testで改善し、古い結果の適用が0件であることを確認する。
- 例外は新しいADRで、固定したデータ、モデル、実装revision、結果artifactを示す。
