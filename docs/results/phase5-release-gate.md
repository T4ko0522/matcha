# Phase 5 更新・release gate結果

実行日: 2026-09-15。固定hashの評価artifactからJSON Pointerの比較条件を実行し、候補版を日常利用版へ昇格できるかを機械判定した。Phase 7のWarabi v2評価を追加した入力planは`config/releases/research-candidate-2026-09-15.json`、結果manifestのSHA-256は`ce7cdda751041755cbfd70a464903425cf5a0972f956f8fc9d6f8bb45af781fb`。同じ入力で再生成できることを確認した。

## 実装した境界

1. 辞書・モデル・benchmarkは既存の更新scriptで固定revisionとSHA-256を検証して取得する。
2. 各評価器がJSON artifactを生成する。
3. `build-release-manifest`が全artifactのSHA-256を照合する。
4. planに固定した等値・数値比較をartifactへ適用し、各gateをPassまたはFailにする。未実施項目はUnmeasuredにする。
5. FailまたはUnmeasuredが一つでもあれば`promotable=false`とする。
6. manifestは現在版とrollback先を保持する。切替処理は`promotable=true`のmanifestだけを受け付ける前提とする。

gateの状態を手でPassへ書き換える方式にはしていない。閾値はversion管理するplanに固定し、実測artifactから判定する。artifactの欠落、hash不一致、JSON schema変更、未知の参照はエラーとして停止する。

## 現在の判定

| gate | 状態 | 根拠 |
|---|---|---|
| Mozc baseline | Pass | failure 0、p95/p99基準内 |
| azooKey標準辞書roundtrip | Pass | 583,078 entry、実データ変更0 |
| cost calibration | Pass | 校正artifactの判定 |
| mapping accuracy | Fail | MID test 88.46%、joint test 78.57% |
| mapping coverage target | Unmeasured | 実用coverageの事前基準が未固定 |
| dictionary extension end-to-end | Unmeasured | D0を生成せず、一般文・対象カテゴリ・分割・latencyを未評価 |
| learning | Pass | 学習traceの全check |
| synchronous AI | Fail | 選択実行の総合gate |
| Warabi lite同期rerank | Fail | hazkey Top-5再順位付けでTop-1 36.5%、合成要求応答p95 56.2ms |
| Warabi max同期rerank | Fail | Top-1 51.0%は基準到達、合成要求応答p95 224.0msで不合格 |
| Warabi runtime provenance | Unmeasured | runnerはbinaryとLinux patchのhashをbuild IDへ追加済み。既存Phase 7 artifactは変更前のため再測定待ち |
| Warabi再配布条件 | Unmeasured | 作者利用許可はユーザー申告済み。再配布範囲・表示条件を示す文書は未記録 |
| Warabi Engine | Fail | max＋contextでfailure 84件、Top-1 26.5% |
| latency repeatability | Unmeasured | 複数run・実行順・電源条件を固定した再測定未実施 |
| prediction | Unmeasured | 品質指標未実装 |
| memory / startup | Unmeasured | 実測未実施 |
| Wayland integration | Unmeasured | 実アプリ試験未実施 |

候補版は`promotable=false`。blocking gateは`mapping-accuracy`、`mapping-coverage-target`、`dictionary-extension-end-to-end`、`synchronous-ai`、`warabi-lite-synchronous-rerank`、`warabi-max-synchronous-rerank`、`warabi-engine`、`warabi-runtime-provenance`、`warabi-redistribution-authorization`、`latency-repeatability`、`prediction`、`memory-and-startup`、`wayland-integration`で、日常profileや配布辞書を変更していない。rollback先は現在利用中の`system-fcitx5-mozc`である。

## 更新手順

```text
lock更新候補
    ↓
固定hashで取得
    ↓
辞書・モデルを独立build
    ↓
baseline / 対象variantを再評価
    ↓
release planのartifact hashを更新
    ↓
build-release-manifest
    ↓
promotable=true の場合だけ段階適用
```

上流更新の発見とlock変更は候補作成であり、自動昇格ではない。license・notice変更、再現不能、schema不一致、品質退行ではmanifest生成またはgateが停止する。
