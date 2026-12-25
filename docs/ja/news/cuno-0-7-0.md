# cuno 0.7.0

*2026-12-18 · リリース*

![cuno 0.7.0](../../../assets/news/thumbnail.svg)

GoogleTest で書いてきたテストを、書き直さずにそのまま cuno で動かしたくありませんか？ 0.7.0 でできるようになりました！

0.7.0 は、テストのためのリリースです。GoogleTest、Catch2、doctest のテストが `cuno test` で動くようになり、テストには時間制限が付きました。サニタイザとカバレッジはプロファイルに 1 行書くだけで使え、`cuno bench` でベンチマークも測れます。

## GoogleTest、Catch2、doctest

`Cuno.toml` にフレームワークを書くだけです。

```toml
[test]
framework = "googletest"
```

あとは、いつもどおりに GoogleTest のテストを書きます。

```cpp
#include <gtest/gtest.h>
#include "../src/calc.h"

TEST(Calc, Adds) { EXPECT_EQ(add(1, 2), 3); }
TEST(Calc, AddsNegatives) { EXPECT_EQ(add(-1, 1), 0); }
```

```sh
cuno test
```

<video src="../../../assets/news/cuno-0-7-0/googletest.webm" autoplay loop muted playsinline></video>

GoogleTest は、cuno がレシピから取ってきてビルドします。テストは 1 つずつ別のプロセスで動くので、1 つのテストがクラッシュしても、ほかのテストの結果は残ります。cuno のテストと GoogleTest のテストを、同じファイルの中に並べて書くこともできます。Catch2 と doctest も、`framework` を書き換えるだけで同じように使えます。

## 終わらないテストは止める

テストには、時間制限（既定は 60 秒）が付きました。時間を過ぎたテストは、そのテストが起動したプロセスごと止めて、失敗として報告します。

```sh
cuno test --timeout 2
```

<video src="../../../assets/news/cuno-0-7-0/timeout.webm" autoplay loop muted playsinline></video>

CI でテストが固まって、何時間も待たされることはもうありません。時間は `[test] timeout` か `--timeout` で変えられます。

ほかにも、テストの動かし方を選べるようになりました。

- `cuno test --fail-fast`：最初に失敗したところで、新しいテストを始めるのをやめます。
- `[test] isolation = "batch"`：いくつかのテストを 1 つのプロセスでまとめて動かします。失敗したまとまりは、1 テスト 1 プロセスで動かし直します。
- `cuno test --junit <パス>`：結果を JUnit の XML に書き出して、CI に渡せます。

## サニタイザとカバレッジ

サニタイザもカバレッジも、プロファイルに 1 行書くだけです。

```toml
[profile.asan]
inherits = "dev"
sanitize = ["address", "undefined"]

[profile.cov]
inherits = "dev"
coverage = true
```

サニタイザは、パスの依存も、ワークスペースのメンバーも、レシピのライブラリも、同じ設定でビルドします。カバレッジは、MSVC、clang、clang-cl、GCC のどれでも、ファイルごとに報告して `lcov.info` に書き出します。

```sh
cuno test --profile cov
```

<video src="../../../assets/news/cuno-0-7-0/coverage.webm" autoplay loop muted playsinline></video>

## `cuno bench`

ベンチマークも、テストと同じように書けます。`benches/` に置いて、`cuno/bench.h` を使います。

```cpp
#include <cuno/bench.h>
#include <string>

cuno_bench("build a string") {
    cuno_bench_loop {
        std::string s;
        for (int i = 0; i < 100; ++i) s += "cuno";
        cuno_bench_keep(s);
    }
}
```

```sh
cuno bench
```

<video src="../../../assets/news/cuno-0-7-0/bench.webm" autoplay loop muted playsinline></video>

`cuno bench` はベンチマークを release でビルドして、1 つずつ時間を測ります。`cuno_bench_loop` の中だけを測るので、準備や後片付けの時間は入りません。

## cuno のテストも強くなりました

- `cuno_expect_crash` で、「このコードは、この文言を出して止まるはず」というテストを書けます。
- `cuno_check_eq` などの比較は、文字列を中身で比べます。C++ のワイド文字列や Unicode の文字列も中身で比べ、それ以外の C++ の型は、その型の演算子で比べます。
- cuno のテストは、C でも C++ でも `cuno_test` のマクロで書くようになりました。**C++20 のラムダで書く以前の書き方は、使えなくなりました。**

## そのほかの変更

- カスタムルールは、いくつかのコマンドを順に動かしたり、入力がなくても通したり（`allow-empty`）、作ったものを実行ファイルの隣にコピーしたりできます。
- `[workspace.profile.<名前>]` で、すべてのメンバーが使う独自のプロファイルを書けます。
- `[depedencies]` のような、知っているキーに近い書き間違いは、正しいキーの名前を添えたエラーにします。
- レシピインデックスに、GoogleTest と Catch2 が加わりました。

## これから

次のバージョンでは、ビルドの速さに取り組みます。

cuno は、自分のビルドエンジンを持っています。それなら、少なくとも Ninja と同じ速さで動かなければ、持つ意味がありません。次のマイルストーンでは、cuno のエンジンを、同じコマンドを走らせる Ninja と同じ速さにします。

- **クリーンビルド**：MSVC、clang、GCC で、生成した 1,000 / 5,000 ソースのプロジェクトと Godot について、Ninja の 5% 以内に。
- **何も変えていないビルド**：1,000 ソースで 0.5 秒未満に。
- **広く使われるヘッダを 1 つ変えたビルド**：Ninja の 10% 以内に。

そのうえで、Ninja より速くするための実験にも取り組みます。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.6.0...v0.7.0)から、すべてのコミットと、そこにつながる PR をたどれます。
