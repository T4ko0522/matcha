# 日本語IMEエンジン調査

## 目的と範囲

Linux / Waylandで日常利用する日本語IMEの初期構成を選ぶため、hazkey、AzooKeyKanaKanjiConverter、azooKey標準辞書、Warabi、Mozcの実装と公開資料を調査した。

この文書は2026年9月15日時点のコード調査結果を記録する。変換精度と要求応答遅延の初回測定は[Phase 1結果](../results/phase1-ajimee.md)、Warabi v2と短入力の起動・memory probeは[Phase 7結果](../results/phase7-warabi-reranker.md)へ分離した。Wayland上の画面反映は未測定である。初期baselineとしてMozcを使う提案は[ADR 0001](../decisions/0001-use-mozc-as-initial-baseline.md)、評価を先行させる理由は[ADR 0003](../decisions/0003-benchmark-before-engine-selection.md)を参照する。構成案は[architecture.md](../architecture.md)、辞書統合は[dictionary-pipeline-spec.md](../dictionary-pipeline-spec.md)、測定方法は[benchmark-spec.md](../benchmark-spec.md)で扱う。

## 調査対象のrevision

| 対象 | revision |
|---|---|
| hazkey `main` | `23c78b1a35f8` |
| hazkey 0.2.1 | `596108c12644` |
| hazkeyが固定するconverter fork | `8b4befc273ba` |
| 上記forkが使用する標準辞書 | `e9796e052793` |
| AzooKeyKanaKanjiConverter `main` | `ad714fea8cb2` |
| 本家`main`が使用する標準辞書 | `4d418525b090` |
| warabi-tools | `4189adff66a4` |
| warabi-engine（Phase 7） | `0219bedcfb07` |
| warabi-dictionary-core | `ea7b1e20291b` |
| warabi-reranker-v2-lite | `c04cdc801d6c` |
| warabi-reranker-v2-max | `82a874c536e7` |
| fcitx/mozc | `7a7a0e0095ef` |
| AJIMEE-Bench | `401666cd56d1` |

ブランチの更新で結果が変わり得るため、以後の再調査とbenchmarkではrevisionとartifact hashを記録する。

## hazkey

### 責務と構成

hazkeyはFcitx5 addonとSwift製`hazkey-server`に分かれる。

```text
アプリケーション
  -> Fcitx5
  -> hazkey addon: キー処理、preedit、候補UI、確定、周辺テキスト取得
  -> Unix socket / Protobuf
  -> hazkey-server: 入力状態、変換、学習、Zenzai
  -> AzooKeyKanaKanjiConverter
```

Fcitx5側の責務は[addon実装](https://github.com/7ka-Hiira/hazkey/blob/23c78b1a35f828288061145c6dfc73dc53916667/fcitx5-hazkey/src/hazkey_engine.cpp#L11)で確認できる。hazkey-serverは本家converterの任意の最新版ではなく、専用forkのrevisionを固定している（[Package.resolved](https://github.com/7ka-Hiira/hazkey/blob/23c78b1a35f828288061145c6dfc73dc53916667/hazkey-server/Package.resolved#L4)）。本家converterの機能を採用するときは、forkとの差分と追従方針が必要になる。

### 利用可能な機能

- `HAZKEY_DICTIONARY`で通常辞書一式のディレクトリを差し替えられる（[設定実装](https://github.com/7ka-Hiira/hazkey/blob/23c78b1a35f828288061145c6dfc73dc53916667/hazkey-server/Sources/hazkey-server/config.swift#L57)）。
- 候補確定時にconverterの学習を更新し、学習データを永続化する。読み書き、読み取り専用、無効を選択できる（[state.swift](https://github.com/7ka-Hiira/hazkey/blob/23c78b1a35f828288061145c6dfc73dc53916667/hazkey-server/Sources/hazkey-server/state.swift#L158)）。
- suggest時に日本語predictionを利用する。通常変換とは別の候補生成経路だが、表示候補ではpredictionが先に追加される（[候補生成](https://github.com/7ka-Hiira/hazkey/blob/23c78b1a35f828288061145c6dfc73dc53916667/hazkey-server/Sources/hazkey-server/state.swift#L309)）。
- Zenzaiを設定できる。既定設定は有効だが、実際の動作にはモデルと対応backendが必要になる。
- Fcitx5からsurrounding textを取得できる場合、左文脈をconverterへ渡す。取得できないアプリケーションでは空の文脈になる。

### 制約と変更境界

- 調査した0.2.1ではユーザー辞書UIが未実装と表示される（[mainwindow.ui](https://github.com/7ka-Hiira/hazkey/blob/596108c126449abcce2716a3e20d80106fb83890/hazkey-settings/mainwindow.ui#L1424)）。日常利用に必要な登録、削除、保存、reloadを提供するにはhazkey側の実装が必要になる。
- 現行の候補要求と応答待ちは同期である（[connector実装](https://github.com/7ka-Hiira/hazkey/blob/23c78b1a35f828288061145c6dfc73dc53916667/fcitx5-hazkey/src/hazkey_server_connector.cpp#L227)）。Zenzaiの影響はエンジン内部だけでなく、キー入力から候補UI更新まで測定する必要がある。同期処理だけを根拠に利用不能とは判断しない。
- 辞書を一式差し替えることは設定で可能だが、複数の大規模な通常辞書を独立して追加する完成済みのhazkey APIは確認していない。
- ambiguityに応じたZenzai呼び出し、非同期prediction、古い要求の破棄、deadline、候補のscore・出典・境界を取得する計測機能には変更が必要になる。
- 辞書ソースの取得、build、品質判定、releaseを一貫して行う自動更新pipelineは確認していない。

Zenzai small GGUFの公開モデル情報は約95M parameters、Q5_K_M artifactは約73.9 MBである（[モデルカード](https://huggingface.co/Miwa-Keita/zenz-v3.1-small-gguf)）。これはruntimeのメモリ使用量や推論遅延を示す値ではない。

## AzooKeyKanaKanjiConverter

### 辞書表現とscore

`DicdataElement`は`word`、`ruby`、`lcid`、`rcid`、`mid`、`baseValue`、`adjust`、metadataを保持する（[実装](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Sources/KanaKanjiConverterModule/DictionaryManagement/Entry/DicdataElement.swift#L11)）。`value()`は`min(0, baseValue + adjust)`であり、大きい値ほど有利である。小さいcostほど有利なMozcの値は、そのまま移植できない。

CIDは前後の単語との接続、MIDは意味的な接続に使う別体系である。接続評価には前語のRCIDと後語のLCIDを使い、MIDにも別の接続行列がある（[DicdataStore](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Sources/KanaKanjiConverterModule/DictionaryManagement/DicdataStore.swift#L919)）。CID体系はMozcのleft/right IDではなく、IPADIC由来の体系に独自IDを加えたものと説明されている（[設計資料](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Docs/failures.md#L35)）。

辞書はLOUDSを用いたTrieとshard化したentry data、文字ID表、CID/MID接続値、prediction dataから構成される。`DictionaryBuilder.exportDictionary`は公開APIだが、入力済みのreading、surface、CID、MID、valueをバイナリ化する役割であり、POS分類、MID推定、cost学習は行わない（[DictionaryBuilder](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Sources/KanaKanjiConverterModule/DictionaryManagement/DataStructure/DictionaryBuilder.swift#L12)）。対応表にない読み文字をskipする経路があるため、build成功だけでなく入力と出力の件数・読み・表記の照合が必要である（[書き出し処理](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Sources/KanaKanjiConverterModule/DictionaryManagement/DataStructure/DictionaryBuilder.swift#L195)）。

### 追加辞書、学習、prediction

確認できた正式な差し替え・追加経路は次のとおりである。

| API | 用途と制約 |
|---|---|
| `dictionaryURL` | 通常辞書一式を指定する |
| `importDynamicUserDictionary` | 少量の動的ユーザー辞書。API文書に検索効率上の注意がある |
| `updateUserDictionaryURL` | コンパイル済みユーザー辞書を指定する |
| `DictionaryBuilder.exportDictionary` | LOUDS形式の辞書を生成する |

ユーザー辞書の正式APIはあるが、任意の大規模な通常追加辞書を複数登録し、標準辞書と同じ意味で探索する完成済みAPIは確認できなかった。動的ユーザー辞書にはユーザー辞書属性が付き、Zenzaiでも特別扱いされるため、一般語彙の大量投入先として扱うべきではない（[ユーザー辞書API](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Sources/KanaKanjiConverterModule/ConverterAPI/KanaKanjiConverter.swift#L415)）。

学習は単語、文節、候補全体を対象とし、一時記憶と永続LOUDS、使用回数、時間減衰、保存件数上限を持つ（[学習仕様](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Docs/learning_data.md)）。入力中predictionと確定後predictionがあり、短いprefixでは事前計算データを使用する（[変換仕様](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Docs/conversion_algorithms.md#L215)）。通常辞書の語彙追加がpredictionへ同じ形で反映されるとは限らず、別に評価する必要がある。

### 候補生成とZenzai

古典的変換は、辞書検索とラティス生成、word valueとCID接続による経路評価、意味接続と文節処理を経て、全文、文節、予測、特殊候補を統合する。差分編集とcacheを利用するため、各文字入力を含む実操作と、完成した読みを一括変換する処理は性能特性が異なる。

Zenzai有効時は古典候補をdraftとしてニューラル評価し、prefix制約付きで再探索する。完成済みtop-Nだけを単純に並べ替える方式ではない（[変換分岐](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Sources/KanaKanjiConverterModule/ConverterAPI/KanaKanjiConverter.swift#L1202)、[Zenzai探索](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Sources/KanaKanjiConverterModule/ConversionAlgorithms/Zenzai/zenzai.swift#L282)）。常時実行、ambiguityに応じた実行、固定top-N rerankは別条件として評価する必要がある。

## azooKey標準辞書

`azooKey_dictionary_storage`には完成済みの通常辞書、接続行列、prediction dataが配布され、converterからsubmodule revisionで固定される（[repository](https://github.com/azooKey/azooKey_dictionary_storage/tree/4d418525b090cf49c219819d05a7e3cc2a4346eb)）。公開build CLIは、metadataが決まったTSVや接続値を既定形式へ変換する処理である（[BuildCommand](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/Sources/CliTool/Subcommands/DictCommands/BuildCommand.swift#L12)）。

作者の過去の説明ではIPADICとNEologdの利用が示されている（[辞書生成の説明](https://zenn.dev/azookey/articles/8110a904e30229)）。一方、調査した公開repositoryでは、現行辞書について次を確認できなかった。再buildを実行して失敗したという意味ではない。

- 全sourceとrevisionを列挙したmanifest。
- MIDの生成手順。
- word valueとCID/MID connection valueに使ったcorpus、学習条件、生成手順。
- 標準辞書を元データから同一artifactへ再構築するend-to-end command。

したがって初期の辞書拡張では、標準辞書artifactをhash固定し、既存entryと接続行列を保持したうえで、追加語彙の取得、mapping、calibration、build、評価を自動化する。標準辞書全体をゼロから再学習できるとは現時点で扱わない。

## Warabi

### SQLite schemaと情報欠落

公開builderと配布SQLiteで確認した主なschemaは次のとおりである。

```text
entries(reading, candidate, cost, kaomoji)
entry_sources(reading, candidate, source)
predictions(reading, candidate, cost, kaomoji)
prediction_sources(reading, candidate, source)
```

通常entryは`(reading, candidate)`を主キーとする。POS、左右ID、CID、MID、接続行列、source固有の元costは保持しない（[schema生成](https://github.com/fa0311/warabi-tools/blob/4189adff66a44612a691dcd88b34f28b25279543/src/ime_context_tools/dictionary/build_dictionary_packs.py#L329)）。同じreadingとsurfaceを持つ異なる品詞解析も、このschemaでは別entryとして保持できない。

Mozc importerは`reading, _left, _right, cost, candidate`と読んでleft/right IDを後段へ渡していない（[importer](https://github.com/fa0311/warabi-tools/blob/4189adff66a44612a691dcd88b34f28b25279543/src/ime_context_tools/dictionary/build_ime_dictionary.py#L99)）。IPADIC、Sudachi、JMdict、JMnedict、SKKにも元データ上はPOS、活用、分割、読み制約、名前種別、注釈などがあるが、統合SQLiteはその多くを保持しない（[各importer](https://github.com/fa0311/warabi-tools/blob/4189adff66a44612a691dcd88b34f28b25279543/src/ime_context_tools/dictionary/build_ime_dictionary.py#L159)）。また、JMdict、JMnedict、一般SKKなどはすべてcoreに含まれるわけではなく、coreとextendedのsource構成を区別する必要がある。

この情報欠落に基づく統合方針の提案は[ADR 0002](../decisions/0002-do-not-use-warabi-sqlite-as-source-of-truth.md)を参照する。

### Cost calibration、prediction、engine

warabi-toolsには、共通語を使うquantile mappingとisotonic regressionが実装されている。一方、その後にIPADIC `+5000`、Sudachi `+6000`、SKK core `+5000`の固定penaltyを加える処理もある（[mapping](https://github.com/fa0311/warabi-tools/blob/4189adff66a44612a691dcd88b34f28b25279543/src/ime_context_tools/dictionary/build_dictionary_packs.py#L293)、[penalty](https://github.com/fa0311/warabi-tools/blob/4189adff66a44612a691dcd88b34f28b25279543/src/ime_context_tools/dictionary/build_dictionary_packs.py#L797)）。buildが自動でも、すべてのparameterがデータから推定されるわけではない。共通語による校正と出典管理は参考にできるが、固定値や統合済みcostは再評価が必要である。

Warabi Engineの古典scoreはPOS connection matrixを使わず、word costと、分割数、読みのcopy、完全一致、長い語などへの固定加減点で構成される（[scoring](https://github.com/fa0311/warabi-engine/blob/0219bedcfb0792ec1e5ef4a52e544f7340926a5f/crates/ime-scoring/src/lib.rs)）。predictionは別tableを読みの完全一致で検索し、事前生成した予測keyを引く方式である（[SQLite検索](https://github.com/fa0311/warabi-engine/blob/0219bedcfb0792ec1e5ef4a52e544f7340926a5f/crates/ime-lexicon/src/sqlite.rs)）。

AI rerankerはONNX Runtimeを使用し、候補の一部をcross-encoderで評価して辞書scoreと統合する（[reranker](https://github.com/fa0311/warabi-engine/blob/0219bedcfb0792ec1e5ef4a52e544f7340926a5f/crates/ime-reranker/src/lib.rs)）。scoreは`model logit - dictionary_cost_weight × calibrated_cost / 1000`であり、このweightはWarabiのcost尺度に固有である（[fusion](https://github.com/fa0311/warabi-engine/blob/0219bedcfb0792ec1e5ef4a52e544f7340926a5f/crates/ime-core/src/fusion.rs)）。desktop向けFFIの変換呼び出しは同期である（[FFI](https://github.com/fa0311/warabi-engine/blob/0219bedcfb0792ec1e5ef4a52e544f7340926a5f/crates/ime-ffi/src/lib.rs)）。

### v2 rerankerの公開artifactとruntime contract

2026年9月15日に`warabi-reranker-v2-lite`と`warabi-reranker-v2-max`を認証なしで取得できることを確認した。liteは7,485,441 parameters、ONNX 30,024,103 bytes、maxは55,899,649 parameters、ONNX 223,715,693 bytesである。両modelは最大32候補を評価する。model、vocab、設定、parity caseは[lock file](../../config/models/)でrevisionとSHA-256を固定した。

tokenizerは文字単位で、入力を`[CLS] context [SEP] reading [SEP] candidate [SEP]`とする。上限224 tokensを超える場合、古いcontextだけを左側から削る。readingとcandidateだけで上限を超える入力を安全に処理できないため、同期経路では古典変換へ戻す必要がある（[tokenizer](https://github.com/fa0311/warabi-engine/blob/0219bedcfb0792ec1e5ef4a52e544f7340926a5f/crates/ime-tokenizer/src/lib.rs)）。調査したLinux buildで選択できるbackendはCPUで、CUDA execution providerは実装されていない。

Warabi Engine全体と、保存済みhazkey候補に純model logitだけを適用する経路を分けて実測した。maxは後者でTop-1を43.0%から51.0%へ改善したが、候補生成込み要求応答p95は224.0msだった。liteはTop-1を36.5%へ低下させた。詳細な制約と採用判断は[Phase 7結果](../results/phase7-warabi-reranker.md)に記録した。

調査した公開コードでは、完成済みFcitx5 addon、ユーザー確定feedbackによる永続学習、日常運用向けユーザー辞書管理を確認できなかった。存在しないと断定せず、Engine採用を検討するときの追加調査項目とする。

## Mozc

Mozcには変換、予測、履歴、候補確定、取消しの既存interfaceとFcitx5実装がある（[ConverterInterface](https://github.com/fcitx/mozc/blob/7a7a0e0095efbbe4ab17a1daa4e56253e0063519/src/converter/converter_interface.h#L50)、[Fcitx5実装](https://github.com/fcitx/mozc/tree/7a7a0e0095efbbe4ab17a1daa4e56253e0063519/src/unix/fcitx5)）。追加辞書にはPOS名からIDへ変換する既存経路があり、同じPOSの既存cost中央値を使う方式や、既存語から左右IDとcostを引き継ぐaux dictionary生成処理もある（[追加辞書仕様](https://github.com/fcitx/mozc/blob/7a7a0e0095efbbe4ab17a1daa4e56253e0063519/src/data/dictionary_manual/README.md)、[aux生成](https://github.com/fcitx/mozc/blob/7a7a0e0095efbbe4ab17a1daa4e56253e0063519/src/dictionary/gen_aux_dictionary.py)）。

これらにより、Linux統合、ユーザー辞書、学習、predictionを新規実装せずにbaselineを作り、辞書拡張pipelineの効果を先に検証できる。ただし、これはMozcの精度・遅延が他候補より優れているという測定結果ではない。

OSS Mozcの辞書はGoogle日本語入力の辞書と同一ではない。また、公式repositoryはGoogle日本語入力の安定版リリースを目的にしたものではなく、品質保証やsupportを提供しないと説明している（[Mozc README](https://github.com/google/mozc)）。使用revisionの固定と独自の回帰試験が必要である。

## ライセンスと配布上の注意

| 対象 | 調査で確認した表示・注意点 |
|---|---|
| hazkey | MIT（[LICENSE](https://github.com/7ka-Hiira/hazkey/blob/23c78b1a35f828288061145c6dfc73dc53916667/LICENSE)） |
| AzooKeyKanaKanjiConverter | MIT（[LICENSE](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/ad714fea8cb2fe113aea86ba5c42563cdaf77cfb/LICENSE)） |
| azooKey標準辞書storage | Apache-2.0表示。収録元データの条件はsourceごとに確認する（[LICENSE](https://github.com/azooKey/azooKey_dictionary_storage/blob/4d418525b090cf49c219819d05a7e3cc2a4346eb/LICENSE)） |
| Zenzai small GGUF | model cardでCC-BY-SA-4.0表示（[model card](https://huggingface.co/Miwa-Keita/zenz-v3.1-small-gguf)） |
| Mozc | Google作成codeはBSD-3-Clause。辞書の由来と条件は別に追跡する（[repository](https://github.com/google/mozc)） |
| Warabi Engine | Apache-2.0宣言（[repository](https://github.com/fa0311/warabi-engine)） |
| Warabi v2 reranker | public repositoryからweightを取得可能。repository上のlicense表示は確認できない。作者fa0311から利用許可を得ているというユーザー申告を記録し、公開再配布の範囲・条件とは分離する（[lite](https://huggingface.co/fa0311/warabi-reranker-v2-lite)、[max](https://huggingface.co/fa0311/warabi-reranker-v2-max)） |
| warabi-tools | 調査したcheckoutで明確なLICENSE fileを確認できなかった。codeを流用・再配布する前に確認する |
| Warabi dictionary core | 配布artifactはCC-BY-4.0 compilationとして表示され、IPADIC、Mozc、SKK、Sudachiのnoticeを同梱する。作者許諾の記録に加え、個々のsource条件を追跡する（[dataset](https://huggingface.co/datasets/fa0311/warabi-dictionary-core)） |
| JMdict / JMnedict | EDRDGの利用条件と帰属表示を確認する（[licence](https://www.edrdg.org/edrdg/licence.html)） |
| SudachiDict | Apache-2.0と由来dataのnoticeを確認する（[LEGAL](https://github.com/WorksApplications/SudachiDict/blob/develop/LEGAL)） |
| SKK辞書 | fileごとに条件を確認し、coreの選別済みsubsetと一般SKK辞書を区別する |

統合辞書全体を一律にMITまたはApache-2.0と表示しない。source、取得revision、hash、変換内容、license・noticeを中間dataと配布artifactに保持する。

## 現時点の未確認事項

- 辞書拡張版の精度、segmentation、prediction、memory、startup、Wayland画面反映比較。
- hazkeyが固定するconverter forkと本家`main`の機能差、および追従コスト。
- azooKey標準辞書の現行source manifest、MID生成、word / connection valueの完全な再現手順。
- 標準azooKey辞書を一度読み出して無変更で再buildした場合のentry、score、候補結果の同一性。
- Mozc left/right ID、IPADIC / Sudachi POSからazooKey CID / MIDへ変換した場合のmapping精度と接続品質。
- Warabi v2-maxを非同期predictionに使う場合の採用率、keystroke saving、取消し、長時間memory、Wayland UI挙動。
- Warabi v2の公開再配布を行う場合の作者許諾の対象、範囲、表示条件を示す保存可能な文書。
- 各辞書sourceの特定snapshotを組み合わせて配布するときのnotice、継承条件、再配布条件。
- Wayland上のGTK、Qt、Chromium / Electron、terminal、XWaylandにおけるsurrounding text、候補位置、focus、server再起動時の動作。

これらは推測で埋めず、[evaluation-architecture.md](../evaluation-architecture.md)と[benchmark-spec.md](../benchmark-spec.md)に沿って順次検証する。
