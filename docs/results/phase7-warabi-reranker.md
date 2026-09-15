# Phase 7 Warabi v2 reranker結果

## 結論

Warabi v2のweightを認証なしで取得でき、作者fa0311から利用許可を得ているというユーザー申告を受け、固定revisionでlite/maxを実測した。公開再配布の許可範囲と表示条件は未記録である。**日常profileはFcitx5＋Mozcを維持する。Warabi v2-maxは非同期predictionまたは候補分布を合わせた再学習の研究候補として残し、同期変換には採用しない。v2-liteとWarabi Engine全面採用は停止する。**

## 固定artifact

| 対象 | revision | ONNX SHA-256 | サイズ |
|---|---|---|---:|
| v2-lite | `c04cdc801d6c06ba22b2a34b7255b0efa6bc3605` | `fef3cef94c792fd2dc5e0d214b78bb19d09fc03fafbbf3dbbad0f62e78fc0a28` | 30,024,103 bytes |
| v2-max | `82a874c536e75f5ecbaa3fff86bedcb5436c6c12` | `2dc06c5a73e1342734564ec1d519ef530a375f7a19f4082584480be8f47bc1f7` | 223,715,693 bytes |
| Warabi Engine | `0219bedcfb0792ec1e5ef4a52e544f7340926a5f` | source archive `60c7f0b7…fbaa` | - |
| core辞書 | `ea7b1e20291bf119a1e70bdd588fcf1e1d2ab880` | `affd8217…9cd4` | 496,467,968 bytes |

モデルは`model.onnx`、`vocab.txt`、`ime_reranker.json`、`parity_cases.json`をhash検証し、load時parityとwarm-upを通した。core辞書はCC-BY-4.0 compilationと全third-party noticeを固定した。モデルrepositoryには公開license表示を確認できないため、ユーザーが明示した作者fa0311からの利用許可をlock fileへ記録し、公開再配布条件は未記録として分離した。

Linux buildでは上流の非Android共通dependencyにWindows向け`directml` featureが含まれ、対応ORT配布物を選べなかった。固定patchでこのfeatureを外し、CPU用ONNX Runtimeを静的linkした。

## Warabi Engine全体

AJIMEE 200件、候補5、request deadline 2秒。readingはadapter境界でNFKC、小文字化、カタカナからひらがなへ正規化した。

| ID | 構成 | Top-1 | Recall@5 | MRR | failure | p50 | p95 | p99 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| W0 | 古典 | 3.5% | 42.0% | .200 | 70 | 178.8ms | 2000.1ms | 2000.2ms |
| WL0 | lite、contextなし | 16.0% | 36.5% | .239 | 79 | 638.4ms | 2000.1ms | 2000.1ms |
| WL1 | lite、contextあり | 16.5% | 37.0% | .238 | 79 | 655.7ms | 2000.1ms | 2000.2ms |
| WM0 | max、contextなし | 29.5% | 43.5% | .352 | 83 | 952.8ms | 2000.1ms | 2000.1ms |
| WM1 | max、contextあり | 26.5% | 45.5% | .344 | 84 | 1063.7ms | 2000.1ms | 2000.1ms |

liteはW0比Top-1を+12.5pt（95% bootstrap CI +7.5〜+17.5pt）、maxは+26.0pt（+20.0〜+32.5pt）改善した。しかし候補生成と同期推論の合計は精度・失敗率・遅延gateをすべて満たさない。調査したrevisionでは学習、ユーザー辞書管理、Fcitx5 frontendを確認できず今回の評価対象にも含まれないため、案Eを停止する。

## hazkey候補のtrace rerank

A0がcontextなしで保存した同一の全文Top-5を固定し、Warabiの純model logitだけで再順位付けした。HL1/HM1はrerankerだけに左contextを与え、候補生成器はcontextを使っていない。Warabi辞書costとの融合は使用していない。reranker要求応答時間と保存済みA0要求応答時間をcaseごとに加算した。

| ID | reranker | context | Top-1 | A0比 | Recall@5 | 合成p50 | 合成p95 | 合成p99 |
|---|---|---|---:|---:|---:|---:|---:|---:|
| A0 | なし | なし | 43.0% | - | 70.0% | 12.3ms | 34.7ms | 43.9ms |
| HL0 | lite | なし | 39.0% | -4.0pt | 70.0% | 20.1ms | 55.8ms | 74.9ms |
| HL1 | lite | あり | 36.5% | -6.5pt | 70.0% | 20.6ms | 56.2ms | 75.9ms |
| HM0 | max | なし | 50.5% | +7.5pt | 70.0% | 71.0ms | 210.9ms | 274.9ms |
| HM1 | max | あり | 51.0% | +8.0pt | 70.0% | 80.3ms | 224.0ms | 348.7ms |

表のlatencyは要求応答時間のcase別合成であり、engine内部時間だけを合成したHM1 p95は218.7msだった。HM1のA0比+8.0ptの95% bootstrap CIは+0.5〜+15.0ptだった。Top-1はM0の50.0%を1.0pt上回るが、同じ候補生成器ではなく、AJIMEEを既に探索に使っているためMozc超えのrelease証拠にはしない。A0単体の要求応答p95 34.7msが既にM0 + 20ms = 24.96msを超えているので、合成latencyはreranker増分の診断値であり、この候補生成経路では追加遅延が0でも相対gateを通過できない。maxはさらに大幅な遅延を加え、liteは絶対p95 50msを超えたうえで精度も低下した。

## 起動・短入力memory probe

`にほんごにゅうりょく`を1回変換した単一probeであり、長時間のpeak RSSではない。

| 構成 | descriptorまで | 初回要求 | engine時間 | peak RSS |
|---|---:|---:|---:|---:|
| W0 | 36.0ms | 2.7ms | 2.4ms | 24.4MiB |
| WL0 | 106.4ms | 27.2ms | 26.9ms | 92.6MiB |
| WM0 | 566.2ms | 228.3ms | 227.9ms | 346.1MiB |

## 採用判断

- v2-lite: 現weightをそのままhazkey候補へ適用しない。Warabi Engineごとの採用もしない。
- v2-max: 同期変換には採用しない。非同期prediction、offline teacher、または対象候補分布で再学習した小型modelの比較対象として残す。prediction品質の改善は未測定である。
- Warabi core辞書: Warabi Engineの再現benchmarkとcoverage監査に利用する。azooKeyのCID/MIDへ必要な元情報がないため、ADR 0002どおり辞書の正にはしない。
- 日常構成: Fcitx5＋Mozcを維持する。

## 制約

- AJIMEE 200件は過去Phaseでも使っており、独立release testではない。
- 各条件は単一runで、max実行の一部は別build負荷と重なった。精度には利用し、厳密なlatency比較には隔離した複数runを要求する。
- trace rerankはlive hazkey/Fcitx5統合、要求取消し、候補UI更新を含まない。
- A0のTop-5だけを再順位付けしたため、Recall@5 70%を超えられない。
- trace rerankの同期latencyは2つの保存済み要求応答時間の和であり、live Fcitx5内の一体化実装を測った値ではない。
- runnerは現在、実体binaryとLinux patchのSHA-256をbuild IDへ含める。掲載したPhase 7 artifactは変更前のbuild IDなので、runtime provenance gateは再測定までUnmeasuredとする。
- model tokenizerはreading/candidateを切らずcontextだけを左trimする。trace adapterは特殊token 4個と空白除去後のreading/candidate文字数の合計が224を超える場合、元の古典候補順へ戻す。今回の最大は208 tokensで、測定結果にfallback該当caseはなかった。
- Warabi Engine C API経路にはcandidate-awareな長文fallbackがない。案Eを再検討する場合は実装してから長文を再測定する。
- C APIは候補がさらに存在するかを返さないため、返却数がlimitと等しい場合は`truncated=true`と保守的に記録する。この値をcoverage比較には使わない。

実験定義は[ベンチマーク仕様](../benchmark-spec.md)、採用境界は[ADR 0006](../decisions/0006-evaluate-warabi-v2-rerankers-separately.md)を参照する。
