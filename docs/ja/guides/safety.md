# 安全のための検査

このページを読むと、cuno で使える安全のための検査が、それぞれ何を捕まえて何を捕まえないかがわかり、CI で失敗させるためのコマンドを並べられるようになります。

## cuno がすること

cuno は、コンパイラ、サニタイザ、静的解析のツールがすでに持っている検査を、`Cuno.toml` から簡単に使えるようにします。検査が失敗すれば、コマンドは 0 でない終了コードで終わるので、CI が失敗します（[コマンドの仕様](../specs/commands.md#終了コード)）。cuno は、それらのツールが確かめること以上の安全を約束しません（[cuno とは「何をしないか」](../concept.md#何をしないか)）。

## 検査ごとに捕まえるもの

| 検査 | 設定とコマンド | 捕まえるもの | 捕まえないもの |
|---|---|---|---|
| コンパイラの警告 | `[build]` の `warnings`・`warnings-as-errors`、`cuno build` | コンパイラがソースから見つけて警告する誤り。`warnings-as-errors = true` で、警告をビルドの失敗にする | 実行してはじめてわかる誤り。どの警告を出すかはコンパイラと `warnings` の値で決まり、GCC の一部の警告は最適化したビルドでしか出ない |
| 実行時の強化 | `[build]` の `hardening = "standard"`（`cuno new` が書く）、`cuno build` | 標準ライブラリの範囲外のアクセス（`std::vector` の `[]` など）、`_FORTIFY_SOURCE` が調べる関数でのバッファのあふれ、スタックの破壊。リリースのビルドでも働き、見つけたらプログラムを止める | 標準ライブラリを通らないアクセス（生のポインタや配列）。`_FORTIFY_SOURCE` は最適化したビルドでだけ働き、MSVC の C ランタイムにはない。ルートの値が依存にも効き、レシピは強化しない |
| AddressSanitizer | プロファイルの `sanitize = ["address"]`、`cuno test --profile <名前>` | 実行した経路での、範囲外のアクセスや解放した後の使用など。見つけたらプログラムを止め、テストは失敗する | 実行しなかった経路。データ競合。MinGW の GCC では使えない |
| UndefinedBehaviorSanitizer | `sanitize = ["undefined"]` | 実行した経路での、符号付き整数のあふれなどの未定義動作。最初の報告でプログラムを止め、テストは失敗する | 実行しなかった経路。MSVC と MinGW の GCC では使えない |
| ThreadSanitizer | `sanitize = ["thread"]` | 実行した経路でのデータ競合を報告する。報告があれば、テストは終わったときに失敗する | 実行しなかった経路。Linux の clang と GCC、macOS の Apple Clang でだけ使え、`"address"` とは一緒に使えない |
| 静的解析（clang-tidy） | `[lint]` の `preset`・`deny`、`cuno lint` | ソースの書き方からわかるバグの可能性（ムーブした後の使用など）、性能、古い書き方 | 実行してはじめてわかる誤り。`preset` のチェックは警告で、終了コードを変えるのは `deny` に書いたチェックだけ |
| コーディングルール | `[lint]` の `rules`、`cuno lint` | チームが名前で選んだ書き方の決まりに反するコード（C の形のキャスト、生のバッファへの添字、`strcpy` など）。反していれば `cuno lint` は失敗する | 設計（型が資源を RAII で持つかどうかなど）。多くのルールは C++ だけで、C のパッケージには書けない |
| 整形 | `[fmt]`、`cuno fmt --check` | 決めたスタイルからの外れ | 安全に関わる誤りは捕まえない。チームの書き方をそろえるためのもの |
| テストとカバレッジ | `cuno test`、プロファイルの `coverage = true` | テストに書いた確かめに反する動き。カバレッジは、テストが実行しなかった行を示す | テストに書いていないこと。実行した行が正しく動くかどうかは、カバレッジではわからない |

- 実行時の強化が渡すフラグと、使えないとき（古い MSVC のツールセット）は [ビルドの仕様](../specs/build.md#ハードニング) にあります。
- 各サニタイザが何を見つけるかは [設定ファイルの仕様](../specs/manifest.md#profilename) の `sanitize` の表に、使えるコンパイラと組み合わせは [ビルドの仕様](../specs/build.md#サニタイザ) にあります。
- サニタイザは、検査を入れてビルドしたプログラムを実行して誤りを見つけるので、テストが通らない経路の誤りは見つけません。サニタイザが報告して止めたテストは、ほかのクラッシュと同じく失敗になります（[テストの仕様](../specs/testing.md#サニタイザ)）。
- どの警告を出すかは、`warnings` の値ごとのコンパイラのフラグで決まります（[ビルドの仕様](../specs/build.md#設定とフラグの対応)）。
- `preset` のチェックの中身と、`deny` と `allow` の優先順位、`rules` の名前と、それぞれが使うチェックは [開発ツールの仕様](../specs/dev-tools.md#lint) にあります。
- カバレッジの数え方は [テストの仕様](../specs/testing.md#カバレッジ) にあります。

## CI で動かす

サニタイザ用のプロファイルを `Cuno.toml` に用意します（[設定ファイルの仕様](../specs/manifest.md#profilename)）。

```toml
[build]
warnings-as-errors = true
hardening = "standard"

[lint]
deny = ["bugprone-*"]          # 指摘があれば cuno lint を失敗させる

[profile.asan]
inherits = "dev"
sanitize = ["address"]
```

`"undefined"` は MSVC と MinGW の GCC では使えないので、Windows の既定のコンパイラ（MSVC）では、この例のように `"address"` だけにします（[ビルドの仕様](../specs/build.md#サニタイザ)）。clang や GCC で使うときは `["address", "undefined"]` と並べられます。

CI では、次のコマンドを並べます。どれも、検査が失敗すれば終了コード `1` で終わり、設定や環境の問題なら `3` で終わります（[コマンドの仕様](../specs/commands.md#終了コード)）。

```sh
cuno fmt --check               # 整形されていないファイルを示す
cuno lint                      # deny のチェックの指摘があれば失敗する
cuno build                     # 警告をエラーにしたビルド
cuno test                      # テスト
cuno test --profile asan       # サニタイザを付けたテスト
```

たとえば、確保した配列の外に書き込むテストは、サニタイザを付けたテストで失敗し、終了コード `1` で終わります（clang で実行した出力の一部）。

```text
running 1 test
test past the end ... FAILED

failures:
==17200==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x114ecc6a06c0 ...
WRITE of size 4 at 0x114ecc6a06c0 thread T0

test result: FAILED. 0 passed; 1 failed; 0 skipped; finished in 0.04s
```

- `cuno fmt --check` は、整形しないで、整形されていないファイルがあれば失敗します（[コマンドの仕様](../specs/commands.md#cuno-fmt)）。
- `cuno lint` は、clang-tidy の指摘を表示し、`deny` のチェックの指摘があれば失敗します。`preset` のチェックは警告なので、この例のように `deny` に書いたチェックと、`rules` に書いたルールだけが CI を失敗させます（[コマンドの仕様](../specs/commands.md#cuno-lint)、[開発ツールの仕様](../specs/dev-tools.md#lint)）。
- `cuno test` は、失敗したテストを名前で示します（[コマンドの仕様](../specs/commands.md#cuno-test-絞り込み)）。

全部をまとめて動かすコマンドはありません。それぞれのコマンドが失敗を終了コードで返すので、CI に並べれば足ります。
