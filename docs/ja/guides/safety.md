# 安全のための検査

このページを読むと、cuno で使える安全のための検査が、それぞれ何を捕まえて何を捕まえないかがわかり、CI で失敗させるためのコマンドを並べられるようになります。

## cuno がすること

cuno は、コンパイラ、サニタイザ、静的解析のツールがすでに持っている検査を、`Cuno.toml` から簡単に使えるようにします。検査が失敗すれば、コマンドは 0 でない終了コードで終わるので、CI が失敗します（[コマンドの仕様](../specs/commands.md#終了コード)）。cuno は、それらのツールが確かめること以上の安全を約束しません（[cuno とは「何をしないか」](../concept.md#何をしないか)）。

## 検査ごとに捕まえるもの

| 検査 | 設定とコマンド | 捕まえるもの | 捕まえないもの |
|---|---|---|---|
| コンパイラの警告 | `[build]` の `warnings`・`warnings-as-errors`、`cuno build` | コンパイラがソースから見つけられる誤り（型の変換、使わない変数、値を返さない経路など）。`warnings-as-errors = true` で、警告をビルドの失敗にする | 実行してはじめてわかる誤り。どの警告を出すかはコンパイラごとに違い、GCC の一部の警告は最適化したビルドでしか出ない |
| AddressSanitizer | プロファイルの `sanitize = ["address"]`、`cuno test --profile <名前>` | 実行した経路での、配列やバッファの範囲外のアクセスと、解放した後のメモリの使用 | 実行しなかった経路。データ競合。MinGW の GCC では使えない |
| UndefinedBehaviorSanitizer | `sanitize = ["undefined"]` | 実行した経路での未定義動作の一部（符号付き整数のあふれ、範囲外のシフトなど） | 実行しなかった経路。MSVC と MinGW の GCC では使えない |
| ThreadSanitizer | `sanitize = ["thread"]` | 実行した経路でのデータ競合 | 実行しなかった経路。Linux の clang と GCC、macOS の Apple Clang でだけ使え、`"address"` とは一緒に使えない |
| 静的解析（clang-tidy） | `[lint]` の `preset`・`deny`、`cuno lint` | ソースの書き方からわかるバグの可能性（ムーブした後の使用など）、性能、古い書き方 | 実行してはじめてわかる誤り。`preset` のチェックは警告で、終了コードを変えるのは `deny` に書いたチェックだけ |
| 整形 | `[fmt]`、`cuno fmt --check` | 決めたスタイルからの外れ | 安全に関わる誤りは捕まえない。チームの書き方をそろえるためのもの |
| テストとカバレッジ | `cuno test`、プロファイルの `coverage = true` | テストに書いた確かめに反する動き。カバレッジは、テストが実行しなかった行を示す | テストに書いていないこと。実行した行が正しく動くかどうかは、カバレッジではわからない |

- サニタイザは、検査を入れてビルドしたプログラムを実行して誤りを見つけるので、テストが通らない経路の誤りは見つけません。サニタイザが報告して止めたテストは、ほかのクラッシュと同じく失敗になります（[テストの仕様](../specs/testing.md#サニタイザ)）。使えるコンパイラと組み合わせは [ビルドの仕様](../specs/build.md#サニタイザ) にあります。
- `warnings-as-errors` の警告の一覧は、コンパイラごとの警告のフラグで決まります（[ビルドの仕様](../specs/build.md#設定とフラグの対応)）。
- `preset` のチェックの中身と、`deny` と `allow` の優先順位は [開発ツールの仕様](../specs/dev-tools.md#lint) にあります。
- カバレッジの数え方は [テストの仕様](../specs/testing.md#カバレッジ) にあります。

## CI で動かす

サニタイザ用のプロファイルを `Cuno.toml` に用意します（[設定ファイルの仕様](../specs/manifest.md#profilename)）。

```toml
[build]
warnings-as-errors = true

[profile.asan]
inherits = "dev"
sanitize = ["address", "undefined"]
```

CI では、次のコマンドを並べます。どれも、検査が失敗すれば終了コード `1` で終わり、設定や環境の問題なら `3` で終わります（[コマンドの仕様](../specs/commands.md#終了コード)）。

```sh
cuno fmt --check               # 整形されていないファイルを示す
cuno lint                      # deny のチェックの指摘があれば失敗する
cuno build                     # 警告をエラーにしたビルド
cuno test                      # テスト
cuno test --profile asan       # サニタイザを付けたテスト
```

- `cuno fmt --check` は、整形しないで、整形されていないファイルがあれば失敗します（[コマンドの仕様](../specs/commands.md#cuno-fmt)）。
- `cuno lint` は、clang-tidy の指摘を表示し、`deny` のチェックの指摘があれば失敗します（[コマンドの仕様](../specs/commands.md#cuno-lint)）。
- `cuno test` は、失敗したテストを名前で示します（[コマンドの仕様](../specs/commands.md#cuno-test-絞り込み)）。

全部をまとめて動かすコマンドはありません。それぞれのコマンドが失敗を終了コードで返すので、CI に並べれば足ります。

## 予定

- 実行時の強化（標準ライブラリの範囲の検査、`_FORTIFY_SOURCE`、スタックの保護）を `[build] hardening` で設定する: 予定（M12、#979）。
- 名前の付いたコーディングルール（`[lint] rules`）: 予定（M12、#980）。
