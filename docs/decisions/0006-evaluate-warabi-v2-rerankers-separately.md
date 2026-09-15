# ADR 0006: Warabi v2 rerankerを辞書・エンジン移行と分離して評価する

## Status

- Accepted

## Decision Drivers

- Open Weightの候補再順位付け専用モデルを、Zenzaiの測定結果から推測せず実測すること。
- 日常変換のp95を50ms以下、p99を100ms以下に保つこと。
- reranker、候補生成、辞書の効果を混同しないこと。
- モデルと辞書の出所、hash、notice、作者許諾を再現可能な記録へ残すこと。

## Context

- `warabi-reranker-v2-lite`と`warabi-reranker-v2-max`は2026年9月15日時点でHugging Faceから認証なしで取得できる。これは公開再配布の許可範囲を意味しない。
- liteは7,485,441 parameters、ONNX 30,024,103 bytes、maxは55,899,649 parameters、ONNX 223,715,693 bytesである。
- 両モデルは最大32候補をcross-encoderで評価し、Warabi Engineはmodel logitと補正後dictionary costを融合する。
- モデルの公開repositoryにはlicense表示を確認できない。利用については作者fa0311から許可を得ているとユーザーが明示した。公開再配布条件の記録は未完了である。
- ADR 0002はWarabi完成SQLiteをazooKey辞書の正にしない決定であり、reranker単体の評価を妨げない。

## Options Considered

- v2-liteを最初に測り、maxを同じ経路で精度上限として比較する。
- maxだけを測る。
- Warabi Engineと辞書へ全面移行する。
- Zenzaiの遅延結果を理由にWarabi v2を評価しない。

## Decision

- v2-liteを優先評価し、v2-maxを同じ固定データ・候補生成・CPU backendで比較する。
- 最初の実験はWarabi辞書とWarabi Engineを用い、W0（古典）、WL0/WL1（lite、contextなし/あり）、WM0/WM1（max、contextなし/あり）を測る。
- Mozcへ適用する実験は、全文N-bestとscoreを安定して取得するadapterを用意してから行う。
- モデルの`dictionary_cost_weight`はWarabi固有cost用とし、MozcやazooKeyへ流用しない。
- `4 + reading tokens + candidate tokens`がmodel上限を超える入力では同期AIを呼ばず、古典変換へ戻す。長文を黙って切り詰めない。
- 日常profileへの採用は独立holdout、複数run、memory、startup、Wayland実入力を含むgate通過後に別ADRで決める。

## Consequences

- Positive: Zenzaiと異なる小型rerankerの価値を直接検証できる。
- Positive: Warabi辞書をazooKeyへ移植せず、Warabi本来のscore融合を評価できる。
- Negative: 調査したWarabi Engine revisionではLinux向けFcitx5 frontend、学習、ユーザー辞書管理を確認できず、今回の構成では別途実装が必要になる。
- Negative: 公開再配布には作者許諾の対象・条件をrelease manifestへ添付する作業が残る。
- Follow-up: Warabi候補とMozc全文N-bestの保存形式を揃え、候補生成率とrerank増分を分離する。

## Outcome

- Warabi Engine全体はW0/WL/WMの精度、failure、latency gateを満たさなかった。
- 保存済みhazkey Top-5へのlite適用はTop-1を43.0%から36.5%へ低下させた。
- max＋contextはTop-1を51.0%へ改善したが、候補生成込み要求応答p95は224.0msで同期gateを満たさなかった。
- v2-maxだけを非同期prediction、offline teacher、候補分布を合わせた再学習の研究候補として残す。prediction品質の改善は未測定である。日常profileはFcitx5＋Mozcを維持する。

## Adoption and Exceptions

- model、dictionary、engineはrevisionとSHA-256をlock fileで固定する。
- parity検証に失敗したmodel、noticeが欠落したdictionary、長文fallbackを持たない実装は評価対象にしない。
- 採用にはMozc以上のTop-1、p95がM0 + 20ms以内かつ50ms以下、p99が100ms以下を同時に要求する。
- 例外は固定artifact、比較結果、許諾記録を添えた新しいADRで承認する。

## Sources

- [warabi-reranker-v2-lite](https://huggingface.co/fa0311/warabi-reranker-v2-lite)
- [warabi-reranker-v2-max](https://huggingface.co/fa0311/warabi-reranker-v2-max)
- [Warabi Engine](https://github.com/fa0311/warabi-engine)
- [warabi-dictionary-core](https://huggingface.co/datasets/fa0311/warabi-dictionary-core)
