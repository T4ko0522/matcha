# Phase 1 AJIMEE baseline結果

実行日: 2026-09-15。対象はAJIMEE-Bench JWTD v2/v1の固定200件。全構成を空の隔離profileで起動し、候補を確定しないadapterで1件warmupしてから測定した。runnerはrelease buildを使った。明示的な`NO_HISTORY`設定はこのrunでは使用していない。

## 固定条件

| 項目 | 値 |
|---|---|
| dataset | `13bc325a4bf73423157bf1f4714797ea094c9be7a3c20490ddaf65ef3947dec6` |
| Mozc | Google Mozc 2.30.5544.102、nixpkgs `c7def046b9a883d46974757852106483d741586f` |
| hazkey | `23c78b1a35f828288061145c6dfc73dc53916667` |
| converter | `8b4befc273baafea5964ecf87d3bc36f2bbef68b` |
| azooKey辞書 | `e9796e052793c0d4ac304a27f9db4b7beb7cd43c` |
| Zenzai | zenz-v3.1-small Q5_K_M、`4de930c06bef8c263aa1aa40684af206db4ce1b96375b3b8ed0ea508e0b14f6c`、CPU |

M0は`mozc_emacs_helper`から全文Top-1だけを取得する。M0のRecallとMRRは@1であり、A0/B0/B1の@5とは比較しない。hazkeyはUnix socket protobuf APIから全文Top-5を取得した。

## 結果

| 構成 | Top-1 | Recall | MRR | mean CER | 外側p50 / p95 / p99 | 変換trigger p50 / p95 / p99 |
|---|---:|---:|---:|---:|---:|---:|
| M0 Mozc | 50.0% | 50.0%@1 | 0.5000@1 | 0.0735 | 4.5 / 11.8 / 14.4 ms | 1.5 / 5.0 / 8.9 ms |
| A0 hazkey classical | 43.0% | 70.0%@5 | 0.5423@5 | 0.0830 | 12.3 / 34.7 / 43.9 ms | 10.8 / 30.8 / 39.4 ms |
| B0 A0 + Zenzai | 83.5% | 87.0%@5 | 0.8525@5 | 0.0227 | 59.5 / 253.0 / 383.6 ms | 57.9 / 250.0 / 378.0 ms |
| B1 B0 + 左context | 84.0% | 88.0%@5 | 0.8571@5 | 0.0173 | 65.8 / 246.1 / 466.6 ms | 64.5 / 241.4 / 458.9 ms |

外側時間はJSON adapter要求の送信から応答までで、hazkeyでは1文字ずつのcomposition準備も含む。変換trigger時間はMozcの変換キー要求、hazkeyの`GetCandidates`要求から応答までをadapter内で測った。この二つをエンジン内部時間や画面反映時間とは扱わない。

対応付きcase bootstrapのTop-1差は次の通り。

| 比較 | 差 | 95% CI |
|---|---:|---:|
| A0 − M0 | −7.0pt | [−14.0, 0.0]pt |
| B0 − M0 | +33.5pt | [+26.0, +40.5]pt |
| B0 − A0 | +40.5pt | [+33.0, +48.0]pt |
| B1 − B0 | +0.5pt | [−3.0, +4.0]pt |
| B1 − M0 | +34.0pt | [+27.0, +41.0]pt |

左contextあり100件に限定するとB0は79%、B1は80%で、contextによるTop-1差は+1ptだった。contextなし100件は両方88%で一致した。

## 判定

- **A0は精度gate不合格。** M0よりTop-1が7pt低く、同時点でhazkey classicalを日常利用の第一候補にしない。
- **B0/B1はAJIMEE上の精度を大幅に改善した。** この結果は1 dataset・1 runであり、カテゴリ別の一般化や日常利用品質は未確定。
- **B0/B1の同期常時実行はlatency gate不合格。** p95 50ms、p99 100msの双方を大きく超える。
- **B1のcontext効果は採用根拠として不足。** 全体差の95% CIが0を跨ぐ。
- 次のruntime実験は、より小さいモデル、推論量削減、条件付きまたは非同期実行を対象にする。同期経路ではp95を守れない限り標準で有効にしない。

## 制約

- AJIMEEのカテゴリは全件`ajimee`で、固有名詞・技術語・新語等の個別gateを評価できない。
- `document_id`がないため、bootstrapは文書内依存を考慮していない。
- memory、startup、Fcitx5から画面反映までの時間、Wayland実機安定性、prediction、学習は未測定。
- 独立runの順序ランダム化と複数runは未実施。正式なtail latency判定は保留する。
- 空profileで既存履歴の混入と評価中の確定学習を避けたが、Mozcの学習設定自体を`NO_HISTORY`にはしていない。
- 実行hostは現行と同じi7-14700F / NixOS環境だが、run manifestにCPU governor・電源状態・thread数・実行順を保存していない。掲載latencyはこのrunの観測値で、独立再現済みの基準値ではない。
