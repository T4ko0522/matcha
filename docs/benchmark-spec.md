# ベンチマーク仕様

状態: 受入基準。Phase 1の初回実測は[結果](results/phase1-ajimee.md)を参照。未実装の指標はgateを保留する。

## 比較条件

| ID | 構成 |
|---|---|
| M0 | 固定revisionの標準Mozc |
| H0 | 配布設定のvanilla hazkey。モデル有無・実効設定を記録 |
| A0 | 同じhazkey・辞書、Zenzai明示無効 |
| B0 | 同じhazkey・辞書、Zenzai有効、contextなし |
| B1 | B0＋左context |
| BX0 | A0＋zenz-v3.1-xsmall、contextなし |
| BX1 | BX0＋左context |
| SX1 | A0とBX1を推論前の単一条件で選択 |
| C0 | A0＋Warabi完成辞書由来の未収録語 |
| D0 | A0＋元ソースから構築した未収録語 |
| F1 | M0＋自動構築した追加語 |
| W0 | Warabi Engine＋Warabi core辞書、rerankerなし |
| WL0 | W0＋Warabi v2-lite、contextなし |
| WL1 | WL0＋左context |
| WM0 | W0＋Warabi v2-max、contextなし |
| WM1 | WM0＋左context |
| HL0 | 保存済みA0全文Top-5＋Warabi v2-lite純logit、contextなし |
| HL1 | HL0＋左context |
| HM0 | 保存済みA0全文Top-5＋Warabi v2-max純logit、contextなし |
| HM1 | HM0＋左context |

Phase 1ではM0/A0/B0/B1を実測した。配布設定を再現するH0は未実測で、モデルと実効設定を固定できた時点で追加する。Phase 2のC0/D0/F1はmapping gate未達のため未生成である。Phase 4ではBX0/BX1とSX1を評価した。Phase 7ではW0/WL0/WL1/WM0/WM1を同じWarabi辞書・engineで比較し、HL0/HL1/HM0/HM1で同じ保存済みA0候補を再順位付けした。AI比較では辞書と候補生成器を固定し、辞書比較ではAIを固定する。H0とB0が同一設定なら同じ構成として明示する。

効果の主比較はB0−A0（AI）、B1−B0（文脈）、BX0−A0（小型AI）、BX1−BX0（小型AIの文脈）、SX1−A0（選択実行）、WL0−W0（lite）、WL1−WL0（liteの文脈）、WM0−W0（max）、WM1−WM0（maxの文脈）、HL0−A0、HL1−HL0、HM0−A0、HM1−HM0、C0−A0、D0−A0、F1−M0（辞書拡張）とする。H0も実行前にモデルと実効設定を固定する。C0/D0の実用比較に加え、追加reading/surface集合を揃えた比較でmetadata・校正方式の効果を分離する。

初回計測のコード固定点は、M0がGoogle Mozc 2.30.5544.102（tag commit `225996e67fa694a005a108a425a4186f618784a8`）、H0/A0/B0/B1がhazkey `23c78b1a35f828288061145c6dfc73dc53916667`、converter fork `8b4befc273baafea5964ecf87d3bc36f2bbef68b`、標準辞書 `e9796e052793c0d4ac304a27f9db4b7beb7cd43c`。変更する場合は比較組全体を新しい実験として固定し直す。

B0/B1の初回モデル候補はzenz-v3.1-small Q5_K_M、backendはCPUとする。モデルファイルhashと全実効設定は取得後Phase 0でlockする。未取得・backend未準備時は未実行とし、AIなしへの自動切替結果をB0/B1として採点しない。

後続のAI実験ではclassical、Zenzai常時、ambiguity gate、固定top-N rerankをcontextあり・なしで比較する。各方式の候補生成範囲も記録し、rerankingと再探索の効果を区別する。SX1は固定family hashでdev/testを分け、devで通常変換p95がM0 + 20ms以内かつ50ms以下、p99が100ms以下となる規則だけからTop-1、低いAI呼出率、canonical順で一つ選ぶ。実行可能規則がなければ`selected_rule=null`とし、testを使って規則を選び直さない。空文字の左contextはcontextなしとする。

HL/HMはcontextなしで生成した保存済みA0候補を入力にするtrace実験である。HL1/HM1で左contextを受け取るのはrerankerだけで、候補生成器はcontextを使わない。保存時のA0要求応答時間と、trace adapter・scorer間IPCを含むreranker要求応答時間をcase単位で加算した値を同期経路の探索的latencyとする。engine内部時間の合成も診断値として併記する。live Fcitx5 IPC、候補UI更新、要求取消しは含まないため、live latencyや実用安定性の合格証拠にはしない。純model logitを使用し、Warabi固有のdictionary cost weightをhazkeyやMozcのscoreへ流用しない。

## データと分割

AJIMEE-Bench `401666cd56d1a570c2021798b64b6da4396bfd45` を固定した公開baseline suiteとして利用する。現行データは200件、左contextあり・なし各100件。複数許容解83件、読み長5〜117文字。公式utilsはTop-1とCERが中心で、全指標の実装ではない。[一次資料](https://github.com/azooKey/AJIMEE-Bench/tree/401666cd56d1a570c2021798b64b6da4396bfd45)

Phase 1で全200件を評価したため、Phase 4で同じ200件をdev 91件・test 109件へ分けたSX1の結果は探索用であり、独立release testではない。SX1を含む方式選択後の採用判定には、方式決定後に固定する別の時系列holdoutを使う。

| データ種別 | 用途 |
|---|---|
| gold | 既存の検証済み読み・許容解。精度判定の主対象 |
| silver | 自動解析等で作成。規模・カテゴリ拡張用、goldと別集計 |
| coverage | 辞書から抽出した読み・表記。収録確認用、精度勝利の証拠にしない |
| session trace | 入力・編集・確定・取消し・再起動による学習と操作評価 |

学習・dev・testは文書、entity、重複文、活用系列、時系列で分離する。calibration、classifier、AI gateにtestの正解を使わない。繰返しの開発評価はdevで行い、release判定用testへの過適合を避ける。公開testの上流学習への混入が不明なら、その限界を結果に残す。

自前の学習・校正・予測データとtestの文書・用例重複を検査し、testの誤答を狙って作った追加語を採用証拠にしない。通常の辞書収録語とtest語の一致自体は漏洩ではなく、収録済み/未収録を別集計する。上流モデルの学習元が不明な公開testだけでは採用を決めず、独立した時系列holdout等の証拠を必要とする。未見性を検証できない指標はその主張のgateを保留する。

## カテゴリ

| カテゴリ | 自動構築・評価方法 |
|---|---|
| 単語・カタカナ語 | 読み付き資源。coverageと独立評価を分離 |
| 一般短文・長文 | 公開文章と読み注釈。文書単位でholdout |
| 同音異義語・文脈依存 | 同じ読みの異表記と実用例。対象文を固定してcontext比較 |
| 人名・地名・固有名詞 | 種別・読み付き資源。entity単位でholdout |
| 技術・IT用語 | 利用条件が明確な技術文書・用語資源 |
| 新語 | 時系列分割。辞書未収録と、辞書収録済み・用例未見を区別 |
| 口語 | 利用条件が明確な会話corpus |
| prediction | 正解文章の入力をprefixで止め、続きへの到達を測定 |

追加データ源候補は[日本郵便の読み付き地名](https://www.post.japanpost.jp/service/search/zipcode/download/kogaki-zip.html)と[OpenCHJ-Aozora](https://github.com/togiso/OpenCHJ-Aozora)。後者は文学中心で、短単位境界はIME文節境界と異なる。技術語・新語・口語の具体的なcorpus選定はPhase 0で行う。

これらはデータ源の候補リンクで、採用済みsnapshotではない。採用時にrevision・hash・利用条件を固定する。

読みの自動生成では、発音形と入力用の読み、活用形と原形を区別する。「ワ・オ・エ」を機械的に「は・を・へ」へ変える処理を正解生成にしない。解析器間の一致もgold保証にはしない。人手作業は少量の最終sanity checkに限定する。

## 指標

| 指標 | 定義 |
|---|---|
| Top-1 | デフォルト確定全文が許容解と一致する率 |
| Top-3/5 | 同じ候補単位で許容解が上位Kにある率 |
| MRR@K | 最初の正解の1始まり順位の逆数。K以内にない場合0 |
| Recall@K | 指定K候補に正解が存在する率。Kと打切り理由を記録 |
| ラティス到達可能性 | 計測可能な場合のみ別報告。Recall@Kと混同しない |
| segmentation | 共通定義による境界F1と文節修正操作数 |
| CER | 許容解ごとのCERの最小値。完全一致を補助 |
| latency | p50/p95/p99。engine、要求応答、キー入力→UI反映を分離 |
| memory | 関連プロセス全体のRSS/PSS・peak・長時間増加 |
| startup | 起動→受付可能、初回変換完了を分離 |
| prediction | prefix長別Recall@K/MRR、正解到達までの操作数 |
| learning | 確定後の順位・操作数改善、保持、忘却、無関係語への影響 |

全文候補と文節候補を同じTop-K/MRRへ混ぜない。Mozcの既存`GetRank`は文節順位の合算であり、全文N-best順位ではない。[実装](https://github.com/fcitx/mozc/blob/7a7a0e0095efbbe4ab17a1daa4e56253e0063519/src/converter/quality_regression_util.cc#L85)

共通全文N-bestを取得できない条件はN/Aとし、同じキー操作予算で正解全文に到達できる率を併記する。文節候補の直積を外部で並べたものをエンジン本来の全文Top-Kと呼ばない。境界定義が一致しない条件のF1もN/Aとする。

表記のTop-K/MRRは同一候補単位のtextで重複を除き、最初の出現順を維持して1始まりで再採番する。score同値でもengineの出力順を使い、境界差は別のsegmentation指標で扱う。自然にK未満で候補が尽きた場合、未生成の正解は0点。timeout等で探索を完了できなかった場合は打切りとして別記する。

Phase 0で必須指標と利用可能な代替指標を事前固定する。必須項目のN/Aを残りの平均から落として合格にしない。境界F1は既存gold境界があるケースだけで測り、silver境界と別集計する。

## 実験条件

- CPU、スレッド数、電源状態、OS、compiler、release build、実行順を記録する。
- engine・辞書・モデル・設定・データのrevisionとhashを固定する。
- warm/cold、全文一括入力、逐次入力、編集・取消しを分離する。coldの定義も明記する。
- 基礎精度は空の隔離profileで学習を止める。学習試験は独立profileで時系列traceを再生する。
- contextは実際に利用できる左側だけを与える。対象の正解本文を渡さない。
- 構成・独立runの実行順をランダム化し複数runで測る。学習trace内の順序は固定し、各runを空profileから始め全構成で同じ順に再生する。timeout・crashは正解未到達として数え、集計から捨てない。
- predictionは後続文章が唯一の自然な解とは限らないため、正解到達率と一般的な自然さの限界を明記する。

Waylandは対象compositorとGTK、Qt、Chromium/Electron、terminal、XWaylandの組合せで測る。focus変更、候補位置、周辺テキスト、変換途中の編集、server再起動、二重確定・欠落を対象にする。[Fcitx5公式](https://fcitx-im.org/wiki/Using_Fcitx_5_on_Wayland/en)

## 採用gate案

| 項目 | 初期基準 |
|---|---|
| 全体Top-1 | M0との差の点推定が0以上、対応付き95%信頼区間下限が−0.5ポイント以上 |
| 拡張後の一般文 | 拡張前から点推定低下なし、同じ非劣性基準を満たす |
| 対象カテゴリ | 狙ったカテゴリで改善差の信頼区間下限が0超 |
| Top-3/5・MRR・prediction・分割 | 比較可能な指標の点推定が低下しない。非劣性幅はPhase 0で事前固定 |
| 通常変換p95 | 同一機のM0＋20ms以内、かつ50ms以下 |
| 通常変換p99 | 100ms以下 |
| 辞書拡張のメモリ | 基準比＋25%以内を初期目標。長時間の増加も別検査 |
| 起動 | モデルなし構成は受付可能まで1秒以内を初期目標。AI構成はモデルロードを含む利用可能時刻・初回AI変換も別測定し、専用gateをPhase 0で固定 |
| 学習 | 順位・操作数改善、再起動後保持、無関係語非劣化 |
| 安定性 | 自動traceで確定欠落・二重確定・crashが0件 |
| 更新 | 再現build・互換性検査・rollback成功 |

通常変換の文字数範囲、対象hardware、run数・必要サンプル数、AIのメモリ・起動時間上限、指標ごとの非劣性幅はPhase 0で実験前に固定する。未定義のまま合格判定しない。長文は長さ別集計とし、短文の件数でtail latencyを隠さない。

信頼区間は文書・sessionの依存を考慮した対応付きbootstrap等で算出する。AJIMEE200件だけで小さな非劣性を保証しない。証拠不足は採用保留とし、結果を見て係数やgateを緩めない。有限のtest合格は、全入力で退行がない保証ではない。

主比較・主指標・対象カテゴリを実験前に固定する。複数の構成・カテゴリから改善を選んで主張する場合は、多重比較補正または事前定義した階層的判定を使う。探索的に見つけた改善は次の独立評価で確認し、そのrunの採用根拠へ昇格させない。
