# cuno 0.7.0

*2026-12-18* `リリース`

![cuno 0.7.0](../../../assets/news/thumbnail.svg)

GoogleTest で書いてきたテストを、書き直さずにそのまま cuno で動かしたくありませんか？ 0.7.0 でできるようになりました！

0.7.0 は、テストのためのリリースです。GoogleTest、Catch2、doctest のテストが `cuno test` で動くようになり、テストには時間制限が付きました。サニタイザとカバレッジはプロファイルに 1 行書くだけで使え、`cuno bench` でベンチマークも測れます。

## `[test]` の設定

テストの設定は、`Cuno.toml` の `[test]` にまとまりました。

```toml
[test]
framework = "googletest"   # cuno / googletest / catch2 / doctest
timeout = 60               # 1 つのテストの時間制限（秒）。0 なら制限なし
isolation = "process"      # process / batch
```

| 項目 | 既定 | 受け付ける値 |
|---|---|---|
| `framework` | `"cuno"` | `"cuno"`、`"googletest"`、`"catch2"`、`"doctest"` |
| `timeout` | `60` | 0 以上の整数（秒）。`0` は制限なし |
| `isolation` | `"process"` | `"process"`、`"batch"` |

## GoogleTest、Catch2、doctest

`framework` を書くだけで、cuno がそのフレームワークをレシピから取ってきてビルドします。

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

- フレームワークのバージョンはレシピが確かめたもので、依存として `Cuno.lock` に記録します。`[dependencies]` に同じ名前を自分で書いていれば、そちらを使います。
- フレームワークをビルドしてリンクするのは、テストのビルド（`cuno test`、`cuno check --tests`）だけです。プログラムのビルドには入りません。
- `tests/` の直下のファイルごとに 1 つのテストの実行ファイルができ、フレームワークの `main`（GoogleTest の `gtest_main`、Catch2 の `Catch2WithMain`、doctest は cuno が用意する `main`）がリンクされます。
- テストは cuno のテストと同じく、**1 つずつ別のプロセスで**動きます。1 つのテストがクラッシュしても、ほかのテストの結果は残ります。
- テストの名前は、GoogleTest では `スイート.テスト`（`Calc.Adds`）、Catch2 と doctest では `TEST_CASE` の名前です。表示は cuno のテストと同じ形です。
- `tests/` のファイルの中に、cuno のテストとフレームワークのテストを並べて書けます。ソースの中のテスト（`#ifdef CUNO_TEST`）は、cuno のテストで書きます。
- `tests/` に、テストを 1 つも持たないファイルがあれば失敗にします。1 つも動かないまま成功と報告しないためです。
- GoogleTest と Catch2 は、レシピインデックスにも加わりました（`cuno add googletest` でも使えます）。

## テストの動かし方

### 時間制限

1 つのテストが `[test] timeout`（既定は 60 秒）を超えたら、そのテストのプロセスと、それが起動したプロセスをまとめて止めて、失敗にします。残りのテストは続けます。

```sh
cuno test --timeout 2
```

<video src="../../../assets/news/cuno-0-7-0/timeout.webm" autoplay loop muted playsinline></video>

- `--timeout <秒>` で、その実行だけ変えられます。`0` なら制限なしです。
- 止め方は、Windows ではジョブオブジェクト、Linux と macOS ではプロセスグループで、テストが起動したプロセスまでまとめて止めます。
- 時間内に終わったテストでも、そのテストが起動して残ったプロセスは止めます。それが cuno を待たせ続けないためです。

CI でテストが固まって、何時間も待たされることはもうありません。

### `--fail-fast`

```sh
cuno test --fail-fast
```

最初にテストが失敗したら、新しいテストを始めるのをやめます。すでに動いているテストは最後まで待って、その結果も表示します。始めなかったテストは `98 not run` のように数え、残りのテストの実行ファイルは動かしません。

### `isolation = "batch"`：まとめて動かす

既定の `"process"` は、1 つのテストを 1 つのプロセスで動かします。テストの数が多くてプロセスの起動が気になるときは、`"batch"` で、いくつかのテストを 1 つのプロセスで順に動かせます。

- テストを組に分け（1 つの組は 64 件まで）、組を並列に動かします。
- 組のプロセスが失敗やクラッシュで終わったら、その組のテストをすべて、1 テスト 1 プロセスで動かし直して、どのテストかを特定します。
- 前のテストが変えた状態が、次のテストに残ることがあります。速さと引き換えに、それを承知で使うものです。
- `coverage = true` のプロファイルでは、`"batch"` でも 1 テスト 1 プロセスで動かします。

### `--junit`：CI のための報告

```sh
cuno test --junit target/junit.xml
```

表示に加えて、結果を JUnit の XML に書きます。どのフレームワークのテストも同じ形で書くので、CI のサービスが自分の画面でテストの結果を示せます。時間切れや、結果を書かずに終わったテストは `error` になります。

## サニタイザ

サニタイザは、プロファイルに 1 行書くだけです。

```toml
[profile.asan]
inherits = "dev"
sanitize = ["address", "undefined"]
```

```sh
cuno test --profile asan
```

| 値 | 意味 |
|---|---|
| `"address"` | AddressSanitizer。範囲外のアクセス、解放後の使用などを、実行中に見つけて止めます |
| `"undefined"` | UndefinedBehaviorSanitizer。符号付き整数のオーバーフローなどの未定義動作を、実行中に報告します |

コンパイラごとに渡すフラグは、次のとおりです。

| コンパイラ | `"address"` | `"undefined"` |
|---|---|---|
| MSVC | `/fsanitize=address /Oi /wd5072` | 使えません |
| clang-cl | `-fsanitize=address` | `-fsanitize=undefined` |
| clang（Windows） | `-fsanitize=address` | `-fsanitize=undefined` |
| GCC（Windows、MinGW） | 使えません | 使えません |
| GCC と Clang（Linux）、Apple Clang | `-fsanitize=address` | `-fsanitize=undefined` |

- 両方を並べれば、1 つの引数にまとめます（`-fsanitize=address,undefined`）。使えない組み合わせは、ビルドする前にエラーにします。
- サニタイザは、パスの依存も、ワークスペースのメンバーも、レシピのライブラリも、同じ設定でビルドします。
- そのプロファイルの `cuno build`、`cuno run`、`cuno test` に効きます。出力はそのプロファイルの出力先に置かれるので、サニタイザなしのものと混ざりません。
- Windows の clang と clang-cl の `"undefined"` は、C++ のコードがあるときは、`runtime = "static"` にするか、`"address"` も並べて使います。
- Linux の clang は、プログラムが決めたサニタイザの設定が効くように、共有のサニタイザの実行時ライブラリをリンクします。
- サニタイザが報告して止めたテストは、クラッシュと同じく失敗になり、報告は捕まえた標準エラーに出ます。

詳しい意味は、[MSVC の /fsanitize](https://learn.microsoft.com/ja-jp/cpp/build/reference/fsanitize)、[Clang の AddressSanitizer](https://clang.llvm.org/docs/AddressSanitizer.html)、[UndefinedBehaviorSanitizer](https://clang.llvm.org/docs/UndefinedBehaviorSanitizer.html)、[GCC の計測のオプション](https://gcc.gnu.org/onlinedocs/gcc/Instrumentation-Options.html) にあります。

## カバレッジ

カバレッジも、プロファイルに 1 行です。

```toml
[profile.cov]
inherits = "dev"
coverage = true
```

```sh
cuno test --profile cov
```

<video src="../../../assets/news/cuno-0-7-0/coverage.webm" autoplay loop muted playsinline></video>

- テストがパッケージの `src/` のどの行を何回実行したかを数え、`cuno test` の終わりに、全体と、ファイルごとの行の割合を表示します。
- LCOV の形式で `target/<プロファイル>/coverage/lcov.info` に書くので、CI のサービスやエディタの拡張で読めます（HTML がほしいときは、`genhtml` などで作れます）。
- 数えるのは `src/` のソースだけです。`tests/`、依存、テストのフレームワークは数えません。
- 割合は小数第 1 位で切り捨てます。すべての行を通っていないのに `100.0%` と示すことはありません。

コンパイラごとの計測の入れ方と、集める道具です。道具がないときは、ビルドする前にエラーにします。

| コンパイラ | 計測 | 集める道具 |
|---|---|---|
| clang、clang-cl、Apple Clang | `-fprofile-instr-generate -fcoverage-mapping` | `llvm-profdata`、`llvm-cov` |
| GCC | `--coverage` | `gcov` |
| MSVC | リンクに `/PROFILE /OPT:NOREF` | Visual Studio の `Microsoft.CodeCoverage.Console` |

clang 系と GCC では、正常に終わらなかったテスト（クラッシュ、`cuno_expect_crash`、時間切れ）が通った行は数えられません。数は、プロセスが正常に終わるときに書かれるからです。MSVC では数えられます。

## `cuno bench`

ベンチマークも、テストと同じように書けます。`benches/` の直下に置いて、`cuno/bench.h` を使います。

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

| マクロ | すること |
|---|---|
| `cuno_bench("名前")` | ベンチマークを 1 つ書きます |
| `cuno_bench_loop { ... }` | 中身を、cuno が決めた回数だけ繰り返して測ります。外の準備と後片付けは測りません。1 つのベンチマークに 1 つだけ書きます |
| `cuno_bench_keep(値)` | 値を使ったことにして、最適化で計算が消されないようにします |

- `cuno bench` はベンチマークを release でビルドして、1 つずつ時間を測ります。結果は 1 回あたりの時間の中央値と、ばらつき（四分位範囲）です。
- `cuno_bench_loop` のないベンチマークや、ループを途中で抜けるものは失敗にします。何も測っていない時間を示さないためです。
- 時間制限は、テストと同じ `[test] timeout` と `--timeout` です。

## cuno のテスト

### 書き方は `cuno_test` に

cuno のテストは、C でも C++ でも、`cuno/test.h` の小文字のマクロで書くようになりました。**C++20 のラムダで書く以前の書き方（`cuno/test.hpp`）は、使えなくなりました**（下の「アップグレードするときにすること」）。

```c
#include <cuno/test.h>

int add(int a, int b) { return a + b; }

cuno_test("add works") {
    cuno_check_eq(add(1, 2), 3);     /* 失敗しても続けます */
    cuno_require_eq(add(0, 0), 0);   /* 失敗したら、このテストを止めます */
}
```

| マクロ | すること |
|---|---|
| `cuno_test("名前")` | テストを 1 つ書きます。名前には空白や日本語も書けます |
| `cuno_expect_crash("文言")` | ここから先でプロセスが異常終了することを期待します（下） |
| `cuno_check(式)` / `cuno_require(式)` | 式が真かを確かめます |
| `cuno_check_false(式)` / `cuno_require_false(式)` | 式が偽かを確かめます |
| `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge(a, b)` | 比べます（`cuno_require_` で始まるものもあります） |
| `cuno_check_approx(a, b, 誤差)` | 浮動小数点数を比べます |
| `cuno_info(...)` | 失敗したときに一緒に表示する情報 |
| `cuno_skip(理由)` | そのテストを飛ばします |

cuno の確認のマクロをテストの外で使うと、無視したり黙って止まったりせず、エラーで止まるようになりました。

### 値の比べ方

| 両辺 | 比べ方 | 失敗したときの表示 |
|---|---|---|
| 数値（整数、浮動小数点数、`bool`、列挙型） | 値で比べます。符号の違う整数も値どおりに比べます（`-1` は `0u` より小さい） | 値 |
| 両方とも文字列 | 中身で比べます | 引用符で囲んだ中身 |
| ポインタ（片方だけが文字列のときを含む） | アドレスで比べます | アドレス。null は `NULL` |
| C++ のそれ以外の型 | その型の演算子（`==`、`<` など）で比べます | `operator<<` で書いたもの。書けないときは `{?}` |

- 文字列は、C では `char *` と `char` の配列、C++ ではそれに加えて `std::string` や `std::string_view` のような文字列の型です。
- C++ では、ワイド文字列や Unicode の文字列（`L"…"`、`u8"…"`、`std::wstring` など）も中身で比べます。
- `cuno_check_eq(p, NULL)` のように片方がポインタなら、アドレスで比べるので、null の確認はそのまま書けます。

### クラッシュを期待するテスト

```c
cuno_test("null is refused") {
    cuno_expect_crash("parse: null input");
    parse(NULL);   /* 「parse: null input」を出して abort する */
}
```

`cuno_expect_crash("文言")` のあとでプロセスが異常終了し、標準エラーにその文言が含まれていれば、そのテストは成功です。最後まで動いて終わったり、`cuno_expect_crash` より前で止まったりしたら失敗です。サニタイザの報告（`heap-buffer-overflow` など）を文言に書けば、サニタイザが止めることを確かめるテストにもなります。

## カスタムルールの追加

```toml
[[build.rule]]
inputs  = ["assets/textures/*.png"]
commands = [
    ["texconv", "{in}", "-o", "{gendir}"],
    ["texinfo", "{out}"],
]
outputs = ["{stem}.dds"]
allow-empty = true
beside-executables = true
```

| 項目 | 既定 | 意味 |
|---|---|---|
| `commands` | — | `command` の代わりに、いくつかのコマンドを書いた順に動かします。どれかが失敗したら、残りは動かしません |
| `allow-empty` | `false` | `true` なら、`inputs` がどのファイルにも合わなくてもエラーにしません（まだソースのない段階でルールを先に書くとき） |
| `beside-executables` | `false` | `true` なら、作ったファイルを実行ファイルの隣にコピーします。プログラムは、自分の実行ファイルの場所から読めば、`cuno run` でも直接起動しても、出力先をまるごとコピーした先でも見つけられます |

ルールのプログラムは、コンパイラの環境のディレクトリより先に、cuno を起動したときの `PATH` から探すようになりました。

## そのほかの変更

- **`[workspace.profile.<名前>]`**：ワークスペースのすべてのメンバーが使う独自のプロファイルを書けます。
- **書き間違いのエラー**：`[depedencies]` のような、知っているキーに近い書き間違いは、正しいキーの名前を添えたエラーにします。どのキーにも近くないものは、これまでどおり警告です。
- メンバーやパスの依存の `Cuno.toml` の警告も表示します。
- ルールが作ったばかりのソースを、2 秒以内に始まった次のビルドがコンパイルし直すことはなくなりました。
- 共有の C++ のライブラリをリンクする C のプログラムは、C++ のドライバでリンクします。
- テストのガイドを、GoogleTest や Catch2 にない cuno のテストの特長から始め、時間制限、カバレッジ、ベンチマーク、ほかのフレームワークを書き足しました。

## アップグレードするときにすること

**C++20 のラムダで書いたテスト（`cuno/test.hpp`）は、`cuno_test` のマクロに書き換えてください。** 0.7.0 には `cuno/test.hpp` がありません。

```cpp
// 0.6.0
#include <cuno/test.hpp>

static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add adds", [] {
        expect(eq(add(1, 2), 3));
        require(eq(add(-1, 1), 0));
    });
};

// 0.7.0
#include <cuno/test.h>

cuno_test("add adds") {
    cuno_check_eq(add(1, 2), 3);
    cuno_require_eq(add(-1, 1), 0);
}
```

| 以前の書き方 | 0.7.0 の書き方 |
|---|---|
| `test("名前", [] { ... })` | `cuno_test("名前") { ... }` |
| `expect(条件)` / `require(条件)` | `cuno_check(式)` / `cuno_require(式)` |
| `expect(eq(a, b))` / `require(eq(a, b))` | `cuno_check_eq(a, b)` / `cuno_require_eq(a, b)`（`ne`、`lt`、`le`、`gt`、`ge` も同じ） |
| `approx(a, b, 誤差)` | `cuno_check_approx(a, b, 誤差)` |
| `info(...)` / `skip(理由)` | `cuno_info(...)` / `cuno_skip(理由)` |

ソースの中のテストは、これまでどおり `#ifdef CUNO_TEST` で囲みます。`Cuno.toml` に知っているキーに近い書き間違いがあれば、0.7.0 ではエラーになるので、出てきた名前に直してください。

## これから

次のバージョンでは、ビルドの速さに取り組みます。

cuno は、自分のビルドエンジンを持っています。それなら、少なくとも Ninja と同じ速さで動かなければ、持つ意味がありません。次のマイルストーンでは、cuno のエンジンを、同じコマンドを走らせる Ninja と同じ速さにします。

- **クリーンビルド**：MSVC、clang、GCC で、生成した 1,000 / 5,000 ソースのプロジェクトと Godot について、Ninja の 5% 以内に。
- **何も変えていないビルド**：1,000 ソースで 0.5 秒未満に。
- **広く使われるヘッダを 1 つ変えたビルド**：Ninja の 10% 以内に。

そのうえで、Ninja より速くするための実験にも取り組みます。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.6.0...v0.7.0)から、すべてのコミットと、そこにつながる PR をたどれます。
