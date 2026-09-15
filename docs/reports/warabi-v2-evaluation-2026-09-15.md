# Warabi v2 reranker評価レポート

評価日: 2026-09-15  
状態: 研究評価完了、日常profileへの昇格なし

## 要約

Warabi v2-lite/maxとWarabi EngineをLinux CPU環境で評価した。

- 日常利用の第一候補はFcitx5＋Mozcを維持する。
- v2-maxは変換Top-5の順位改善を示したため、非同期prediction、offline teacher、小型model再学習の研究候補にする。
- v2-liteはhazkey候補の精度を低下させたため、現在のweightを採用しない。
- Warabi Engineへの移行は精度、failure、latencyがFailであり、Linux・Wayland統合も未評価のため停止する。
- Warabi core辞書は再現benchmarkとcoverage監査に利用する。azooKey向け辞書の正にはせず、POS・左右IDを保持する元sourceを優先する。

## 評価対象

| 対象 | revision | 固定artifact |
|---|---|---|
| warabi-reranker-v2-lite | `c04cdc801d6c06ba22b2a34b7255b0efa6bc3605` | ONNX SHA-256 `fef3cef94c792fd2dc5e0d214b78bb19d09fc03fafbbf3dbbad0f62e78fc0a28` |
| warabi-reranker-v2-max | `82a874c536e75f5ecbaa3fff86bedcb5436c6c12` | ONNX SHA-256 `2dc06c5a73e1342734564ec1d519ef530a375f7a19f4082584480be8f47bc1f7` |
| Warabi Engine | `0219bedcfb0792ec1e5ef4a52e544f7340926a5f` | source archive SHA-256 `60c7f0b7afb4bafed5a762ef42c81ff34af06b3e99e466361305026809a3fbaa` |
| warabi-dictionary-core | `ea7b1e20291bf119a1e70bdd588fcf1e1d2ab880` | SQLite SHA-256 `affd82179c324934801b1bcbf64b0c503f81b754762bc714f0bc51f3c5139cd4` |

モデルは`model.onnx`、`vocab.txt`、設定、parity caseをhash検証した。core辞書はCC-BY-4.0 compilationの表示とthird-party noticeを固定した。Linux buildはWindows向けDirectML featureを固定patchで除外し、CPU用ONNX Runtimeを使用した。

## 評価方法

### Warabi Engine全体

AJIMEE-Bench 200件を候補上限5、deadline 2秒で評価した。古典変換、lite、maxをcontextあり・なしで比較した。

### hazkey候補の再順位付け

contextなしのhazkey A0が保存した全文Top-5を固定し、Warabiの純model logitで再順位付けした。context条件ではrerankerだけに左contextを渡した。Warabi固有のdictionary cost weightはhazkey scoreへ適用していない。

latencyは、保存済みA0の要求応答時間と、adapter・scorer間IPCを含むreranker要求応答時間をcase単位で加算した。live Fcitx5への統合時間ではない。

## 結果

### Warabi Engine全体

| 構成 | Top-1 | Recall@5 | MRR | failure | p95 |
|---|---:|---:|---:|---:|---:|
| 古典 | 3.5% | 42.0% | .200 | 70 | 2000.1ms |
| lite＋context | 16.5% | 37.0% | .238 | 79 | 2000.1ms |
| max＋context | 26.5% | 45.5% | .344 | 84 | 2000.1ms |

rerankerは古典変換よりTop-1を改善したが、候補生成を含む構成は全gateを満たさなかった。

### hazkey Top-5の再順位付け

| 構成 | Top-1 | A0比 | Recall@5 | 合成p95 | 合成p99 |
|---|---:|---:|---:|---:|---:|
| hazkey A0 | 43.0% | - | 70.0% | 34.7ms | 43.9ms |
| lite、contextなし | 39.0% | -4.0pt | 70.0% | 55.8ms | 74.9ms |
| lite、rerankerのみcontextあり | 36.5% | -6.5pt | 70.0% | 56.2ms | 75.9ms |
| max、contextなし | 50.5% | +7.5pt | 70.0% | 210.9ms | 274.9ms |
| max、rerankerのみcontextあり | 51.0% | +8.0pt | 70.0% | 224.0ms | 348.7ms |

max＋contextのA0比Top-1差は+8.0pt、95% bootstrap CIは+0.5〜+15.0ptだった。M0のTop-1 50.0%を点推定で上回ったが、候補生成器が異なり、AJIMEE 200件を既に探索へ使っているためMozc超えのrelease証拠にはしない。

A0単体のp95 34.7msが相対gate `M0 + 20ms = 24.96ms`を超える。maxは精度改善を示したが同期経路のlatency条件を満たさない。liteは精度とlatencyの両方で採用条件を満たさない。

### 起動・短入力memory probe

| 構成 | descriptorまで | 初回要求 | peak RSS |
|---|---:|---:|---:|
| Warabi古典 | 36.0ms | 2.7ms | 24.4MiB |
| lite | 106.4ms | 27.2ms | 92.6MiB |
| max | 566.2ms | 228.3ms | 346.1MiB |

単一の短入力probeであり、長時間のmemory上限を示す値ではない。

## 採用判断

| 対象 | 判断 | 次の用途 |
|---|---|---|
| v2-lite | 停止 | 候補分布を変えた再学習を行う場合だけ再評価 |
| v2-max同期rerank | 停止 | 同期変換から分離 |
| v2-max | 研究継続 | 非同期prediction、offline teacher、小型model再学習 |
| Warabi Engine | 移行停止 | engine単体の再評価は行わない |
| Warabi core辞書 | 限定利用 | benchmark、coverage監査、元source調査 |
| 日常IME | 維持 | Fcitx5＋Mozc |

## 実装した再現経路

- モデル・辞書のrevision、SHA-256、notice、許諾情報をlock fileへ保存。
- Warabi EngineのLinux CPU buildと固定patchを実装。
- Warabi C API adapterとhazkey trace rerank adapterを実装。
- lite/max、contextあり・なしの実験設定を追加。
- 要求応答latency合成、起動・RSS probe、release gateを追加。
- trace adapterでは、224 token上限を超える入力を古典候補順へ戻す。
- runnerは実体binaryとLinux patchのSHA-256をbuild IDへ含める。

## 許諾と配布

作者fa0311からWarabi辞書・model等の利用許可を得ているというユーザー申告をlockへ記録した。公開model repositoryではlicense表示を確認できない。公開再配布の許可範囲と表示条件を示す文書が未登録のため、`warabi-redistribution-authorization` gateはUnmeasuredとする。core辞書を配布する場合は、compilation全体の条件に加えてsource別noticeと条件の継承も確認する。

## release状態

release manifestは`promotable=false`。manifest SHA-256は`ce7cdda751041755cbfd70a464903425cf5a0972f956f8fc9d6f8bb45af781fb`である。

Warabi関連の停止条件は次のとおり。

- lite/max同期rerank: Fail
- Warabi Engine: Fail
- runtime provenance: Unmeasured。hash付きbuild IDでの再測定待ち
- 再配布条件: Unmeasured
- prediction品質: Unmeasured
- 複数run latency、長時間memory、Wayland実入力: Unmeasured

## 次の実装順

1. 固有名詞、技術語、新語を含む独立した時系列holdoutを固定する。
2. Mozc通常変換を維持した非同期predictionのadapter契約を実装する。
3. AJIMEEを探索用devとしてWarabi v2-maxの候補5件と32件を比較し、方式を固定する。
4. 固定した方式について、独立holdoutでprediction Recall@K、MRR、keystroke saving、採用率、古い結果の適用件数を測る。
5. 通常変換latency非劣化、古い結果0件、memory上限を同時に満たす場合だけ日常profileへの試験導入を検討する。

## 関連文書

- [Phase 7詳細結果](../results/phase7-warabi-reranker.md)
- [ADR 0006](../decisions/0006-evaluate-warabi-v2-rerankers-separately.md)
- [アーキテクチャ](../architecture.md)
- [ベンチマーク仕様](../benchmark-spec.md)
- [release gate](../results/phase5-release-gate.md)
- [エンジン調査](../research/ime-engine-investigation.md)
