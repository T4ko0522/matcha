# 辞書build pipeline仕様

状態: Phase 2のMozc/azooKey import、ID mapping、cost calibration、azooKey roundtripを実装・実測済み。serializationとcalibrationはPass、MID mappingでD0をHoldした。[Phase 2結果](results/phase2-dictionary-poc.md)を参照。

## 不変条件

- 標準辞書の同一reading/surfaceに属する全解析・word score・接続行列を保持する。
- 外部辞書の共通語はcalibration教師として使い、標準エントリを上書きしない。
- 同音同表記の異品詞・左右ID・MIDを、中間形式の重複排除で潰さない。
- ユーザー辞書・学習を配布辞書に混ぜず、更新で消さない。
- 新しい係数・閾値はtrain/devから推定する。testや手動の単語調整で合わせない。
- 情報不足は保留として記録する。全語を一般名詞にするfallbackはbaseline限定。

## 処理と成果物

```text
upstream取得・hash固定
    ↓
元情報を保持する中間形式
    ↓
正規化・読み制約検査・重複整理
    ↓
標準辞書とのJOIN・既存語保護
    ↓
POS / 左右ID / MID mapping
    ↓
cost calibration・低信頼語の保留
    ↓
変換用・prediction用の選別
    ↓
既存builder → 構造検査 → benchmark
    ↓
version付きartifact + manifest + 評価結果
```

各段階の入力hashと変換versionを保存する。取得の自動化と、品質を満たす更新の自動採用は別段階とする。

## 中間形式

| 区分 | 保存内容 |
|---|---|
| 出典 | source、URL、revision、ファイルhash、license・notice |
| 語彙 | 元と正規化後のreading/surface、原形、読み・表記の対応制約 |
| 形態情報 | POS、活用型・活用形、左右ID、分割情報、ID定義・接続行列のversion |
| 統計 | 元cost、cost尺度、frequencyとcorpus版、priority等の元属性 |
| 変換結果 | target LCID/RCID/MID/value、信頼度、mappingモデル版 |
| 判定 | 採用・保留理由、calibrationモデルと学習データhash |

初回source recordは`source_revision/file/line/hash`、rawと正規化後のreading/surface、Mozc left/right ID・cost、`id.def`の左右featureを必須にする。target LCID/RCID/MID/valueはmapping前はnullとし、採用・共通語教師・保留を明示する。

JMdictの読み制約を無視した全表記×全読みの直積を作らない。SKKの送り情報と活用語は専用処理を通す。surfaceへ無条件のNFKCや小文字化を適用せず、技術用語・異体字等の必要な表記差を保持する。

Tierは信頼度と出典を表す。Tier番号やsource名だけで固定順位ボーナスを与えない。

## POS・接続・意味情報のmapping

| 方法 | 利用方針 |
|---|---|
| 標準とのJOIN | 対応する解析を教師データにする。多義解析を勝手に1行にしない |
| Mozc左右ID | 共通語・ID定義・接続特性から左右別に対応を学習 |
| IPADIC/Sudachi POS | 詳細POS・活用型・活用形を利用。体系・版の一致を確認 |
| surface/reading解析 | 補助特徴と整合性検査。未知語分割を正しいPOSとは見なさない |
| 自動classifier | 共通語から教師を作り、語彙family holdoutで信頼度を校正 |
| fallback | 品質比較用baseline。低信頼語の本番投入を強制しない |

azooKey CIDはIPADIC＋独自拡張で、Mozc IDを数値コピーできない。元IDを保存しても、target体系へ接続特性を完全に移せる保証はない。mapping誤差と、変換後の分割品質を測る。

MIDはPOSと別に推定する。共通語とcorpus文脈を利用し、一般MIDへのfallbackも信頼度・最終品質で判断する。活用語は原形だけでなく元の活用・接続情報を使う。

F向けはMozc体系、D向けはazooKey体系をtargetにする。exporterの共通化は中間形式までとし、両エンジンのcostやIDが共通であると仮定しない。

## Cost calibration

初回PoCは、一意な共通reading/surfaceを教師にしたglobal weighted isotonic regressionを実装した。同じreadingまたはsurfaceを共有する教師を同一familyへ束ね、family単位の70/15/15 splitでtrainだけをfitする。devのMAE/RMSEがtrain平均baselineを両方改善し、範囲外率1%以下の場合だけcalibrationをPassとする。

source×POS、線形回帰、quantile mapping、frequency等の比較は、MID mappingを再開できる場合の後続候補とする。標準辞書を固定した全文変換で最終選択し、単語costの回帰誤差だけで辞書を採用しない。

azooKey valueは大きいほど良く、Mozc costは小さいほど良い。方向を合わせるだけでは校正にならない。頻度は読みの曖昧さ・接続・分割を単独では説明しない。

source penalty、classifier閾値、正則化等もdevで決め、モデル選択手順をversion化する。共通語不足の層は保留し、データから推定した親クラスへの統合を試す場合もholdoutで検証する。Warabiの固定penaltyを既定値として継承しない。

## エンジン別build

### F: Mozc

既存の追加辞書・aux経路と標準builderを利用する。POS中央値や参照語のcostを使う既存方式をbaselineとし、校正した語彙版を別variantにする。ID定義と辞書を同じrevisionで固定する。

### D: azooKey

標準バイナリを固定し、追加なしで「読出し→再build→読込み」を検証する。その後、既存全エントリ＋未収録語を通常LOUDSとして再生成する。`cb/`と`mm.binary`は保持する。

読出し・再build・再読込みは全583,078 entryと3,397実ファイルでbit同一を確認した。今後も追加なしroundtripをD0の前提gateとして実行する。

公開DictionaryBuilderはserializationを担当し、POS・MID・costを生成しない。現行標準辞書の完全な学習レシピは未確認なので、標準自体のゼロからの再学習を初期pipelineの完了条件にしない。

大量の追加語彙をユーザー辞書APIに押し込まない。独立した通常辞書shardの登録APIが必要になった場合は、converter側の変更として別に設計する。

predictionは独立して選別・評価する。azooKeyの短prefix用`p/`を据え置いた場合、追加語が予測へ同様に反映されるとは主張しない。予測データの再生成方法を確立できない間は既存predictionを維持し、拡張の影響を測定する。

## Validationとrelease

- 標準エントリの解析・scoreと接続行列の不変性を照合する。
- 未対応読み文字、欠落、ID範囲、NaN/無限値、整数overflowを検査する。
- 件数だけでなく、reading/surface/解析ごとのroundtripを比較する。
- 追加なしの再buildで候補結果が変わらないことを確認する。
- 固定入力から同じartifactを生成できることを確認する。
- 一般文、対象語群、分割、prediction、学習、latency、memoryのgateを通す。

artifactにはengine/dictionary形式の対応version、元ソース・モデル・calibrationのhash、license/notice、評価結果を含める。辞書とモデルは別artifactにして変更を独立に測る。実装済みのrelease manifestは評価artifactのhashを先に照合し、version管理されたJSON Pointer条件からgateを算出する。FailまたはUnmeasuredが一つでもあれば昇格不可とし、現在版とrollback先を保持する。

既知ソースの更新を定期取得し、gate通過後に段階適用する。新license・schema変更・再現不能時は配布を止める。切替は次の安全なsession開始時に行い、旧artifactを保持する。学習形式が変わる更新は移行・復旧を検証してから適用する。

## 未決定事項

- MIDを実用精度・coverageで推定できる教師と特徴。Mozc左右IDだけの多数決は不採用。
- LCID/RCID mappingの約20% coverage外を安全に扱う方法。
- prediction用データの生成方法と配布単位。
- source別の再配布条件。出典不明の語彙や許諾不明のtoolsコードは流用しない。
