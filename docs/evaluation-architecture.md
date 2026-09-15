# 評価基盤の設計

状態: dataset、adapter protocol、runner、evaluator、artifact、対応付きTop-1比較、Mozc学習trace、Zenzai選択評価、release gateを実装済み。resource、prediction品質、実アプリ測定は未実装。

## 責務

```text
データ + 許容解 ───────────────→ evaluator
    │                              ↑
    └─ 入力・許可されたcontext      │
               ↓                   │
            runner → adapter → エンジン
               └──── 生の結果 ─────┘
                          ↓
                  集計・信頼区間・gate
                          ↓
               manifest + JSONL + report
```

| 部品 | 所有する責務 |
|---|---|
| dataset loader | 正規化済みケース、分割・出典・ラベル品質の検証 |
| runner | profile隔離、順序、warmup、timeout、時刻・resource測定 |
| adapter | エンジン固有APIの呼出し、候補単位・capabilityの明示 |
| evaluator | 許容解との照合、単位ごとの指標、欠測・失敗の集計 |
| gate evaluator | 比較対象と事前固定基準から採用可否を判定 |
| artifact writer | 再実行に必要なmanifestと生結果を保存 |

adapterへ正解・カテゴリ別の期待順位を渡さない。学習traceでは正解を採点後の確定操作にのみ使い、次の要求へ状態を引き継ぐ。

## データ契約

実装言語とwire形式はPhase 0で選ぶ。以下は必要な意味情報で、特定言語のAPIを確定するものではない。

| レコード | 必須情報 |
|---|---|
| case | case ID、reading、左context、許容解、カテゴリ、gold/silver/coverage、出典、split、文書・entity ID |
| trace / boundary annotation | session ID、固定順のイベント、確定対象、既存gold境界と位置の単位。注釈がない項目は欠測 |
| request | case ID、要求番号、mode、readingまたは入力イベント、許可context、候補上限、deadline |
| response | 要求番号、成功/timeout/error、候補列、候補単位、打切り情報、実効設定 |
| candidate | text、エンジン順位。取得できる場合は境界・score・生成元 |
| measurement | 要求番号、計測層、開始・完了時刻、所要時間、関連プロセスのresource測定、欠測理由 |
| run manifest | engine/build/辞書/model/data/configのhash、hardware、OS、実行順seed、計測条件 |

候補scoreはエンジン間で同じ尺度と見なさない。scoreの向きと、raw・最終scoreの区別をadapterが宣言する。境界は元単位を記録し、共通の読み上の位置へ変換可能な場合だけ比較する。

取得不能なscore・境界・N-bestはnullとし、推定値で補わない。重複表記の除去は指標仕様に従い、除去前の生結果も保存する。文節修正操作数は固定操作規則による探索で測り、正解はevaluatorの到達判定にのみ使う。規則と探索予算はPhase 0で固定する。

## Adapter

| 対象 | 再利用する入口 | 注意 |
|---|---|---|
| Mozc | ConverterInterface・既存評価engine | 文節候補と全文順位を区別。rewriterを通した結果を評価 |
| hazkey | 実serverの要求・応答 | frontendの候補順序も反映。protocolにないscore等は計測拡張が必要 |
| converter直接 | 公開API・既存CLI | engine-only比較用。hazkey全体の品質・遅延とは区別 |
| Warabi | 既存FFI | 比較に必要な場合だけ追加。Fcitx5 shellの開発を評価の前提にしない |

capabilityには全文N-best、文節候補、境界、左context、学習、prediction、score取得可否を持たせる。無効化要求が無視された場合はそのrunを無効とする。未対応機能はN/Aにし、比較可能な母集団を明示する。

## 計測の3層

1. **エンジン内**: 辞書検索・候補生成・ranking。内部計測できるときだけ記録。
2. **要求応答**: IPCやserializationを含む。単調時計で開始・完了を記録。
3. **実アプリ**: キー入力からpreedit・候補UI反映、確定まで。対象compositor・toolkitを固定。

1や2の完了を画面表示完了と見なさない。実アプリ測定は独立した統合試験とする。profile、辞書・モデルのロード状態、OSページcacheの条件を区別し、ユーザー環境のcacheや履歴を変更しない。

timeoutは失敗として数え、成功例だけのlatencyとtimeout率を併記する。打切りでp99を推定できない場合は未確定とする。unsupportedと実行errorも分離する。

## 状態と結果の隔離

- 基礎精度: 空profile、学習無効、caseごとのcontext reset。
- 学習: 各runの空profileで固定traceの「入力→採点→確定」を順に実行し、step別結果も保持する。取消し・再起動・保持を検証。runの実行順変更でtrace内順序を変えない。
- 逐次入力性能: 同一sessionのキャッシュを維持し、全文一括変換と別run。
- AI: model hash、backend、量子化、threads、context長、候補上限を記録。
- 非同期試験: request IDと入力世代を追跡し、古い候補を表示・確定しないことを検証。

実ユーザーの履歴を公開benchmarkへコピーしない。公開データの再生を基本にし、ローカル個人評価を追加する場合は非公開artifactとして分離する。

## 成果物と検証

各runはmanifest、case別生結果、集計、信頼区間、失敗一覧、gate判定を持つ。欠けた測定を0として扱わない。全体平均とカテゴリ別結果を併記する。

Phase 0の実装時は、複数許容解、重複候補、候補欠落、timeout、N/A、文節/全文の違い、Unicode境界、学習順序、古い非同期応答を対象にテストする。精度・速度を改善していないのに改善と表示する集計バグを防ぐ。

## Phase 0で確定する項目

- datasetの追加ソースと利用条件、重複検出方法。
- 共通の操作traceと境界定義、Mozc全文N-bestの取得可否。
- 計測hardware・入力長区分・run数と失敗時の集計規則。
- adapterの実装言語、再現buildの環境、実アプリ計測手段。

未決定の項目を既に実装された機能や合格済み条件として扱わない。
