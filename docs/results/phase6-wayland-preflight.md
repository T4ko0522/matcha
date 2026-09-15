# Wayland / Fcitx5実機preflight

実行日: 2026-09-15。ユーザー設定を変更せず、現在のdesktop sessionとFcitx5の接続状態だけを確認した。

| 項目 | 確認結果 |
|---|---|
| session | Wayland、niri、`wayland-1` |
| OS | NixOS 26.05、Linux 7.2.4 |
| CPU | Intel Core i7-14700F、28 logical CPU |
| Fcitx5 | 5.1.19、DBus応答あり |
| Mozc | 2.30.5544.102 server起動中 |
| profile | Default IMは`mozc`、確認時のactive IMは`keyboard-jp` |
| Wayland input context | Zed、WezTerm、Brave、Chrome、Spotify、Codex、Vesktop等を検出 |
| X11/XWayland context | Steam / steamwebhelperのXIM contextを検出 |
| toolkit probe | Qt5/Qt6、GTK3/GTK4でFcitx moduleを検出 |

これは実アプリ試験を開始できる状態の確認である。日本語の入力・変換・候補位置・確定・周辺context、focus移動、二重確定、欠落、server再起動を自動操作していないため、`wayland-integration` gateはUnmeasuredのままとする。
