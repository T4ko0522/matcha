# Phase 2 辞書PoC結果

実行日: 2026-09-15。目的は、Mozc元辞書からazooKey標準辞書を保護した追加辞書を機械的に構築できるか判定すること。結果は**D0 Hold**である。serializationとcost calibrationはgateを通ったが、MID mappingが通らなかったため追加辞書は生成・評価していない。

## 固定入力

| 入力 | revision | 固定hash |
|---|---|---|
| Google Mozc | `225996e67fa694a005a108a425a4186f618784a8`（2.30.5544.102） | archive `0676a273900acc358c22fc05a40617d2254da500e6a4dcae8941230a18d52e5d` |
| azooKey標準辞書 | `e9796e052793c0d4ac304a27f9db4b7beb7cd43c` | Dictionary tree `c15f5a2562fc773214524b5f3343d914eeee671a27276f611579ca8a7a04a213` |
| Mozc normalized manifest | 同上 | `4ddde3dd3a4e0262592e6aaccb0246dde936571e2d280a746d24e4828ff28704` |
| azooKey import manifest | 同上 | `ace0d522e8b2352f942462072fd9fba021fda2a339187de787cb8f1758b53b0c` |

Mozcは10 shard、1,471,491 entryを読み、左右ID、`id.def`の左右feature、cost、optional labelを保持した。azooKeyは434 `loudstxt3` shard、583,078 entryを読み、LCID、RCID、MID、Float32 valueの元bit列を保持した。

## 共通語と追加候補

| 項目 | 件数 |
|---|---:|
| azooKeyのreading/surface pair | 521,396 |
| Mozcのreading/surface pair | 1,341,444 |
| 共通pair | 288,725 |
| mapping用一意教師 | 226,365 |
| cost calibration教師 | 226,362 |
| Mozcにだけ存在するpair | 1,052,719 |

同一pairに複数のsource ID、target LCID/RCID/MID、異なるcost/valueがある場合は、対応を一つに決めず教師から除外した。共通pairは標準辞書を上書きする追加候補には使わない。

## POS / CID / MID mapping

固定70/15/15 splitを使い、trainでsource `(left ID, right ID)`ごとの多数決ruleを作り、dev精度99%以上を満たす候補からcoverage最大のsupport/confidence閾値を選んだ。testは閾値選択後に一度だけ評価した。

| target | 選択閾値 support / confidence | dev 精度 / coverage | test 精度 / coverage | 判定 |
|---|---:|---:|---:|---|
| LCID/RCID | 2 / 0.95 | 99.12% / 19.73% | 99.19% / 19.91% | 診断上は利用可能 |
| MID | 10 / 0.95 | 100.00% / 0.073% | 88.46% / 0.076% | Fail |
| LCID/RCID/MID tuple | 10 / 0.95 | 100.00% / 0.038% | 78.57% / 0.041% | Fail |

devで13件だけに適合したjoint ruleはtestで14件中11件しか正解せず、coverageも0.041%だった。MIDはPOSの別名ではなく、Mozc左右IDだけからの多数決では復元できない。全語を一般MIDへ落とすfallbackは実行していない。

mapping artifact SHA-256: `2fb6a359e2712df145870dcb06d8ba72c4181477e6fb5c4ff4471636438ed0ec`。

## Cost calibration

source/targetでcost/valueが一意な共通pairを使った。同じreadingまたはsurfaceを共有する教師をunion-findで同一familyにし、family単位で70/15/15へ分割した。trainだけで `x = -Mozc cost` からazooKey valueへのweighted isotonic regressionを学習した。

| split | 指標 | isotonic | train平均baseline |
|---|---|---:|---:|
| dev 33,824件 | MAE | 1.5497 | 2.1360 |
| dev 33,824件 | RMSE | 2.0962 | 2.6899 |
| test 33,498件 | MAE | 1.5531 | 2.1440 |
| test 33,498件 | RMSE | 2.0873 | 2.6848 |

全226,362教師は150,951 familyになり、train 159,040、dev 33,824、test 33,498件だった。dev/testのtrain support範囲外は0件。devでMAE/RMSEを両方改善し、範囲外率1%以下という回帰gateはPassした。別出力で4 artifactのSHA-256完全一致を確認した。

model artifact SHA-256: `7379455ef04277fd6818825d64d8becc0a6e198caa20cd71cb2ccae89a0783f0`。

## azooKey標準辞書roundtrip

標準辞書の全entryを読み、`charID.chid`を使ってLOUDSを再生成した。`cb/`、`p/`、`mm.binary`は元ファイルをcopyした。

| 検査 | 結果 |
|---|---|
| input / output entry | 583,078 / 583,078 |
| 原本と一致する実ファイル | 3,397 |
| changed / added | 0 / 0 |
| removed | `louds/.gitkeep` 1件のみ |
| 再import JSONL | 434 / 434 shardがbyte一致 |
| metadata/value | 全entryでLCID/RCID/MID/value bits一致 |

roundtrip manifest SHA-256: `c14626382f92a9514cf25c0f76bf47509d3f3370553502d1ea513f224727bbc3`。

## 判定

- **R0 serialization gate: Pass。** 標準辞書を壊さず再生成できる。
- **Cost calibration回帰gate: Pass。** Mozc costをそのまま比較せず、再現可能な変換を作れる。
- **MID / joint mapping gate: Fail。** 追加候補へ安全なLCID/RCID/MIDを付与できない。
- **D0全文変換benchmark: 未実施。** mapping gateで停止したため、低品質辞書をbuildして後段の精度評価へ流していない。

[ADR 0004](../decisions/0004-keep-mozc-as-daily-engine-and-hold-azookey-extension.md)に従い、日常利用の第一候補はFcitx5 + Mozcを維持する。D0を再開する場合は、MIDを独立に推定できる教師・特徴を用意し、独立testと全文変換gateを通す。

## 制約

- calibrationのreading/surface componentは同音・同表記の漏洩を防ぐが、読みも表記も異なる活用familyを完全には束ねない。
- 回帰誤差の改善は、候補順位・segmentation・predictionの改善を意味しない。
- 実測artifactは`.gitignore`対象であり、コードrevisionを固定したrelease manifestは未作成。
- Warabi、JMdict、JMnedict、SKK、Sudachi由来語彙はこのPoCへ投入していない。
