# Phase 3 Mozc学習PoC結果

実行日: 2026-09-15。Mozc 2.30.5544.102を空の隔離profileで実行し、ユーザーが選んだ候補の順位改善とhelper再起動後の保持を測定した。ユーザーのlive profileは使用していない。

## 方法

- 固定した8 readingについて、初期変換の2位にある単文節候補を機械的に学習targetとした。
- targetの表記は人手で選ばず、各確定前に現在順位を取り直して同じ表記を5回確定した。
- 新しいsessionと、同じprofileを使った`mozc_emacs_helper`再起動後にtarget順位を測定した。
- 学習対象と異なる6 readingは、学習前後のTop-1を比較した。
- 候補取得は`all-candidate-words`を使う。この結果を全文N-best評価には使わない。

入力SHA-256は`91baf6b8fc2c4822b7fc1ce51eb547624e772cb9d8d3817e3cc3205829154540`、結果artifact SHA-256は`0107d4d00315193df07ec0cf89aee35a507f6cc459ae0d93c1345a8598a6e288`。

## 結果

| 指標 | 結果 | gate |
|---|---:|---:|
| 新sessionで2位→1位 | 8 / 8 | 80%以上 |
| helper再起動後も2位→1位 | 8 / 8 | 80%以上 |
| helper再起動後のcontrol Top-1不変 | 6 / 6 | 99%以上 |
| crash / timeout | 0 / 0 | 0件 |

全gateがPassした。学習targetは`公証`、`機関`、`製菓`、`大正`、`解答`、`厚生`、`仕様`、`返還`で、いずれも初期2位から1位へ移動し、helper再起動後も保持された。

## 判定

Mozcの既存学習は、日常利用候補に必要な「ユーザー選択による順位改善」と「processを跨ぐ保持」の最小PoCを満たす。独自の学習器は実装しない。

次の学習評価では、候補取消し、誤学習の訂正、長文・文節境界、時間減衰、Mozc server再起動、より多いcontrolへの影響を固定traceで測る。学習なしbaselineは空profileに`incognito_mode=true`と`history_learning_level=NO_HISTORY`を設定し、既存履歴を読む`READ_ONLY`と区別する。

## 制約

- 8 learning / 6 controlの機能PoCであり、長期の自然さや誤学習率を推定できる規模ではない。
- helper再起動後の保持は確認したが、この自動runではMozc serverを終了していない。
- 2位候補は自然さの正解labelではない。ユーザーが選んだ候補を学習する動作だけを評価する。
- `mozc_emacs_helper`の候補はフォーカス中の文節候補であり、全文Top-Kではない。
