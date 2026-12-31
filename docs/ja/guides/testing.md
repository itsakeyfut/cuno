# テスト

このページでは、まず cuno のテストを作った理由と、その特徴を説明します。そのあとで、テストを書き、`cuno test` で実行するまでを案内します。

## なぜ cuno のテストを作ったか

C++ のテストでは、書き方よりも、その周りに手間がかかります（[テストの仕様](../specs/testing.md#背景調査)）。cuno は、次の困りごとを減らすためにテストの仕組みを持っています。

**導入が、テストを書くより重い。** CMake で GoogleTest を使うときは、`CMakeLists.txt` に次のような記述を足し、`cmake --build` でビルドしてから `ctest` で実行します。

```cmake
include(FetchContent)
FetchContent_Declare(googletest
  URL https://github.com/google/googletest/archive/refs/tags/v1.14.0.zip)
FetchContent_MakeAvailable(googletest)

enable_testing()
add_executable(calc_test tests/calc_test.cpp)
target_link_libraries(calc_test PRIVATE calc GTest::gtest_main)
include(GoogleTest)
gtest_discover_tests(calc_test)
```

ビルドシステムの知識が要ることは、GoogleTest の利用者の大きな不満の 1 つです（google/googletest#1666）。C++ の開発者の 3 分の 1 以上がユニットテストを書いていない、という調査もあります（JetBrains「The State of C++ 2025」）。

**1 つのクラッシュで、全体が止まる。** GoogleTest と Catch2 のテスト実行ファイルは、すべてのテストを 1 つのプロセスで動かします。不正なメモリアクセスが 1 つあると、残りのテストは実行されず、どのテストが原因かも分かりにくくなります。Catch2 で最も要望の多い issue が、このプロセスの分離でした（catchorg/Catch2#853）。テストを分けて動かすには、上の `gtest_discover_tests` のように、テストを 1 つずつ ctest に登録する設定が要ります。

**止まったテストを、誰も止めない。** C/C++ のテストは、デッドロックや無限ループで止まることがよくあります。GoogleTest と Catch2 自身には、止まったテストを終わらせる仕組みがありません（ctest に登録すれば、ctest の時間制限が使えます）。手元では何も動かないまま待ち、CI ではジョブの制限まで待ってから、どのテストか分からないまま失敗します。

**C のコードは、C++ から確かめることになる。** GoogleTest と Catch2 は C++ のフレームワークです。C のコードは C++ のテストから `extern "C"` で呼ぶことになり、ファイルの外から見えない `static` 関数は確かめられません。

## cuno のテストの特徴

- **取ってくるものがない**: テスト用ヘッダは cuno に同梱されています。`Cuno.toml` に何も書かずに、`cuno new` の直後から `cuno test` で動きます（[テストの仕様](../specs/testing.md#a-の要件)）。
- **実装の隣に書ける。C でも書ける**: テストは実装と同じファイルに書け、通常のビルドからは取り除かれます。C の `static` 関数もその場で確かめられます。書き方は C と C++ で 1 つです（[テストの仕様](../specs/testing.md#書き方-マクロ-api)）。
- **1 つのテストが壊れても、ほかは続く**: テストは、テストごとに別のプロセスで動きます。クラッシュしたテストだけが失敗になり、そのテストにはクラッシュの名前が付きます。例外を切ったビルドでも、`cuno_require` はそのテストだけを止めます（[テストの仕様](../specs/testing.md#実行方式-1-テスト-1-プロセス)）。
- **止まったテストは、時間制限で終わらせる**: 1 つのテストが 60 秒（設定で変えられます）を超えたら、そのテストと、それが起動したプロセスを終わらせ、失敗にして残りを続けます（[テストの仕様](../specs/testing.md#実行)）。
- **止まることも確かめられる**: 不正な入力で `abort` や `assert` が止めることを、標準エラーの文言まで含めて確かめられます。GoogleTest の death test に当たるもので、C のテストでも使えます（[テストの仕様](../specs/testing.md#クラッシュを期待するテスト)）。
- **実行されなかったテストを、成功と報告しない**: 結果は、プログラムの出力ではなくファイルで cuno に渡します。テストを 1 つも登録しない `tests/` のファイルはエラーです。最適化したビルド（`lto = true`）でも、テストの登録は消えません（[テストの仕様](../specs/testing.md#cuno-とテスト実行ファイルの約束事)）。
- **並列に動かしても、出力が混ざらない**: 標準出力と標準エラー出力はテストごとに捕まえ、失敗したテストの分だけ表示します（[テストの仕様](../specs/testing.md#実行)）。
- **サニタイザとカバレッジを、コンパイラによらず同じ設定で**: プロファイルに 1 行書けば、MSVC・clang-cl・clang・GCC のそれぞれに合う引数と道具を cuno が選びます。コンパイラが持たないもの（MSVC の UndefinedBehaviorSanitizer など）は、エラーで知らせます。サニタイザは依存にも付きます（[テストの仕様](../specs/testing.md#サニタイザ)）。CI 向けの JUnit の報告も、どのフレームワークのテストも同じ形で書きます（[テストの仕様](../specs/testing.md#junit-の報告)）。
- **GoogleTest・Catch2・doctest にも同じ実行を**: これらで書いたテストも、cuno が取ってきてビルドし、1 テスト 1 プロセス、時間制限、同じ表示で動かします（[テストの仕様](../specs/testing.md#b-の要件)）。
- **ベンチマークも同じ書き方で**: `benches/` に同梱のヘッダで書き、`cuno bench` で測ります（[テストの仕様](../specs/testing.md#ベンチマーク)）。

GoogleTest と Catch2 との違いを、表にまとめます。GoogleTest と Catch2 の欄は、ctest を使わずにテスト実行ファイルを動かしたときのものです。

| | GoogleTest | Catch2 | cuno のテスト |
|---|---|---|---|
| 書ける言語 | C++ | C++ | C と C++ |
| 導入 | 取ってきて、ビルドに組み込む | 取ってきて、ビルドに組み込む | 要らない（同梱） |
| 既定の動かし方 | すべてのテストを 1 つのプロセスで | すべてのテストを 1 つのプロセスで | 1 テスト 1 プロセス |
| 止まったテスト | 終わらせない | 終わらせない | 時間制限で終わらせる（既定 60 秒） |
| 止まることの確認 | death test（`EXPECT_DEATH`） | なし | `cuno_expect_crash` |
| 例外の確認 | `EXPECT_THROW` | `REQUIRE_THROWS` | なし（GoogleTest などと一緒に使えます） |

cuno のテストに、例外を確かめるマクロはありません。例外を確かめたいときや、すでに GoogleTest・Catch2・doctest で書いたテストがあるときは、それらを `cuno test` で動かせます（下の「GoogleTest・Catch2・doctest を使う」）。

## まず動かしてみる

`cuno new` で作ったプロジェクトには、テスト付きのサンプルが最初から入っています（[テストの仕様](../specs/testing.md#推奨する書き分けと-cuno-new-のサンプル)）。

```sh
cuno new hello
cd hello
cuno test
```

`src/calc.cpp` の関数の隣に書かれたテストが、そのまま動きます。インストールするものも、設定に書き足すものもありません。

## 実装と同じファイルに書く

テストは、C でも C++ のどの規格でも、同梱のヘッダ `cuno/test.h` の小文字のマクロで書きます。テストは、確かめたい関数のすぐ隣に書けます。ただし `main` のあるファイル（エントリファイル）はテストのビルドに入らないので、テストはそれ以外のファイルに書きます（[テストの仕様](../specs/testing.md#推奨する書き分けと-cuno-new-のサンプル)）。

```cpp
// src/calc.cpp
int add(int a, int b) { return a + b; }

#ifdef CUNO_TEST
#include <cuno/test.h>

cuno_test("add works") {
    cuno_check_eq(add(1, 2), 3);     // 失敗しても続ける
    cuno_require_eq(add(0, 0), 0);   // 失敗したらこのテストを止める
}
#endif
```

- `cuno_test("名前")` と書くと、テストはプログラムの開始時に登録されます。cuno はソースを読んでテストを探しません（[テストの仕様](../specs/testing.md#共通ルール)）。
- `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge` は、失敗したときに両辺の値を表示します。文字列は中身で比べます。`cuno_check(add(1, 2) == 3)` と書くこともできますが、値は表示されません（[テストの仕様](../specs/testing.md#値の比較と表示)）。
- ほかに、浮動小数点数の `cuno_check_approx`、補足の `cuno_info`、スキップの `cuno_skip` があります（[テストの仕様](../specs/testing.md#書き方-マクロ-api) の表）。

## C で書く

C のパッケージは、`Cuno.toml` に `c-std` だけを書きます（[設定ファイルの仕様](../specs/manifest.md#package)）。書き方は C++ と同じ `cuno/test.h` のマクロです。`CUNO_TEST` が定義されていないビルドでは、`cuno_test` は自動で消えるので、`#ifdef` で囲む必要もありません（[テストの仕様](../specs/testing.md#書き方-マクロ-api)）。

```c
// src/clamp.c
static int clamp(int v, int lo, int hi) { return v < lo ? lo : v > hi ? hi : v; }

int clamp_percent(int v) { return clamp(v, 0, 100); }

#include <cuno/test.h>

cuno_test("clamp keeps values in range") {
    cuno_check_eq(clamp(5, 0, 10), 5);
    cuno_check_eq(clamp(-1, 0, 10), 0);
    cuno_require_eq(clamp(11, 0, 10), 10);
}
```

`clamp` は `static` なので、ほかのファイルからは呼べません。それでも、同じファイルに書いたテストからは呼べます。

## `tests/` に書く

公開している使い方を外から確かめたいときは、テストを `tests/` に置きます。`tests/` の直下のファイルごとに 1 つのテスト実行ファイルになり、パッケージ本体とリンクされます（[テストの仕様](../specs/testing.md#実行)）。

パッケージ本体に、次の関数があるとします。

```cpp
// src/calc.cpp
int add(int a, int b) { return a + b; }
```

```cpp
// tests/calc_test.cpp
#include <cuno/test.h>

int add(int a, int b);

cuno_test("add is commutative") {
    cuno_check_eq(add(2, 3), add(3, 2));
}
```

- `tests/` のファイルは、`#ifdef CUNO_TEST` で囲まなくてかまいません。ファイルを置けば、それで登録されます。
- `tests/` のサブディレクトリは、テストどうしで共有する補助コードの置き場所です。それ自体はテスト実行ファイルになりません。
- 実装の細かいところは実装と同じファイルで、外から見た使い方は `tests/` で確かめる、という書き分けを勧めています（[テストの仕様](../specs/testing.md#推奨する書き分けと-cuno-new-のサンプル)）。

## 止まることを確かめる

不正な入力で止まること（`abort` や `assert`）も、テストにできます。止まるはずの場所の前で `cuno_expect_crash` を呼び、そのとき標準エラーに出るはずの文言を渡します。

```c
// src/parse.c
#include <stdio.h>
#include <stdlib.h>

int parse_length(const char *text) {
    if (text == NULL) {
        fputs("parse: null input\n", stderr);
        abort();
    }
    int n = 0;
    while (text[n] != '\0') {
        n++;
    }
    return n;
}

#include <cuno/test.h>

cuno_test("null input is refused") {
    cuno_expect_crash("parse: null input");
    parse_length(NULL);
}
```

- プロセスが異常終了し（クラッシュ、`abort`、サニタイザの報告など）、標準エラーにその文言があれば成功です。文言を `""` にすると、止まっただけで成功します。
- 最後まで動いて終わったら失敗です。別の理由で止まった（文言がない）ときや、`cuno_expect_crash` より前で止まったときも失敗なので、想定どおりの場所で止まったことまで確かめられます。
- `assert` は `--release` では消えるので、`assert` で止まることを確かめるテストは開発のビルドで動かします。文言には、メッセージの ASCII の部分を選びます（MSVC の `assert` は ASCII 以外を `?` にします）。
- Windows でも、クラッシュのダイアログは出ません（[テストの仕様](../specs/testing.md#クラッシュを期待するテスト)）。

```text
test null input is refused ... ok (exit code 3)
```

止まり方は OS で違い、Linux では `ok (killed by signal 6, SIGABRT)` のように示します。

## 実行する

一部のテストだけを動かすには、名前の一部を渡します。

```sh
cuno test              # すべてのテスト
cuno test add          # 名前に add を含むテストだけ
cuno test --nocapture  # 成功したテストの出力も表示する
cuno test --release    # リリースのプロファイルでビルドして実行する
cuno test --fail-fast  # 最初の失敗の後は、新しいテストを始めない
```

`--release`、`--profile`、`--compiler`、`--target-dir`、`-j` は `cuno build` と同じように使えます（[コマンドの仕様](../specs/commands.md#cuno-test-絞り込み)）。

```text
running 3 tests
test add works ... ok
test parse rejects empty ... FAILED
test slow path ... skipped

failures:
---- parse rejects empty ----
src/parser.cpp:42: eq(result, 0) failed
  left:  -1
  right: 0

test result: FAILED. 1 passed; 1 failed; 1 skipped; finished in 0.02s
```

- テストは並列に動き、終わった順に表示されます。並列数は `-j` で決めます（既定は CPU のコア数）。
- テストを実行するときの作業ディレクトリは、プロジェクトのルートです（`cuno run` と同じ）。
- 失敗したテストが 1 つでもあれば、終了コードは `1` です。絞り込みで 0 件になったときは `0` です（[コマンドの仕様](../specs/commands.md#cuno-test-絞り込み)）。
- 結果を書かずに終わったテスト（クラッシュや `exit` の呼び出し）は失敗です。クラッシュには名前が付きます（[テストの仕様](../specs/testing.md#出力)）。

  ```text
  the test ended without reporting a result (exit code 0xC0000005, access violation)
  ```

### 時間制限

1 つのテストが 60 秒を超えると、cuno はそのテストと、それが起動したプロセスを終わらせ、失敗にして残りのテストを続けます（[テストの仕様](../specs/testing.md#実行)）。

```text
the test did not finish within 60 seconds and was stopped
help: raise `timeout` in [test] of Cuno.toml, or pass --timeout <seconds>
```

長いテストがあるときは、`Cuno.toml` で制限を変えます。`0` で制限なしです。1 回だけ変えるなら `cuno test --timeout 300` と書きます。

```toml
[test]
timeout = 300
```

### テストをまとめて動かす

1 テスト 1 プロセスは、テストの数が多いと、プロセスの起動の分だけ時間がかかります（Windows では 1 テストあたり約 14 ms）。テストどうしが状態を共有しないと分かっているなら、複数のテストを 1 つのプロセスで動かせます（[テストの仕様](../specs/testing.md#実行方式-まとめて実行する)）。

```toml
[test]
isolation = "batch"
```

- 組のプロセスが失敗したら、その組のテストを 1 テスト 1 プロセスで動かし直します。失敗したテストの特定と、その出力は、1 テスト 1 プロセスのときと同じです。
- 前のテストが変えたグローバル変数が次のテストに残るので、単独なら失敗するテストが通ることがあります。そのため既定は `"process"` です。
- カバレッジを取るプロファイルでは、`"batch"` でも 1 テスト 1 プロセスで動かします。まとめると、動かし直したテストの行が 2 回数えられるためです（[テストの仕様](../specs/testing.md#カバレッジ)）。

## サニタイザで動かす

範囲外のアクセスや未定義動作を、テストの実行中に見つけられます。サニタイザ用のプロファイルを `Cuno.toml` に書いておき、`--profile` で選びます（[テストの仕様](../specs/testing.md#サニタイザ)）。

```toml
[profile.asan]
inherits = "dev"
sanitize = ["address"]
```

```sh
cuno test --profile asan
```

- サニタイザを付けたビルドは、そのプロファイルの出力先に置かれます。ふだんのビルドと混ざらず、切り替えても全部をビルドし直しません。
- 依存にも同じサニタイザが付きます。パス依存とワークスペースのメンバーに加え、CMake でビルドするレシピのライブラリも、同じサニタイザでビルドします（[ビルドの仕様](../specs/build.md#サニタイザ)、[依存ライブラリの仕様](../specs/dependencies.md#ビルド)）。
- `"address"`（AddressSanitizer）はどのコンパイラでも使えます。ただし Windows の MinGW GCC は除きます。`"undefined"`（UndefinedBehaviorSanitizer）は、MSVC と MinGW GCC 以外で使えます。ただし Windows の clang と clang-cl では、C++ のコードがあるとき、`"undefined"` だけを既定の `runtime = "dynamic"` では使えません。`"address"` と一緒に書くか、`runtime = "static"` にします。`"thread"`（ThreadSanitizer）は、Linux の clang と GCC、macOS の Apple Clang で使えます。`"address"` とは一緒に書けません。使えない組み合わせはエラーになります（[ビルドの仕様](../specs/build.md#サニタイザ)）。
- Windows では、サニタイザの DLL を cuno が `PATH` に置くので、設定は要りません。DLL が見つからないときは、`warning:` で知らせます。
- `cuno_expect_crash` の文言にサニタイザの報告（`heap-buffer-overflow` など）を書けば、サニタイザが止めることを確かめるテストにもできます。ThreadSanitizer は競合を見つけても止まらず、終わるときにテストを失敗にします。

## カバレッジを取る

テストが、パッケージのコードのどの行を何回実行したかを数えられます。カバレッジ用のプロファイルを書き、`--profile` で選びます（[テストの仕様](../specs/testing.md#カバレッジ)）。

```toml
[profile.cov]
inherits = "dev"
coverage = true
```

```sh
cuno test --profile cov
```

テストの結果の後に、行の割合を表示し、LCOV のファイルを書きます。

```text
coverage: 82.4% of lines (412/500)
  src/calc.c: 90.0% (45/50)
  src/parse.c: 81.5% (367/450)
wrote target/cov/coverage/lcov.info
```

- 数えるのは、テストしたパッケージの `src/` のソースだけです。`tests/` のファイルや依存は数えません。
- 計測の入れ方と集める道具は、コンパイラごとに cuno が選びます。clang 系では `llvm-cov`、GCC では `gcov`、MSVC では Visual Studio に付く `Microsoft.CodeCoverage.Console` を使います。道具がないときは、ビルドの前にエラーで知らせます。
- `lcov.info` は、CI のサービスやエディタの拡張が読む形式です。HTML が欲しいときは、`genhtml` などで作ります。
- clang 系と GCC では、クラッシュしたテストや時間制限で止めたテストが通った行は数えられません。

## CI で使う

`--junit` で、結果を JUnit 形式の XML にも書けます。CI がテストの結果を自分の画面で示せます。cuno は、どのフレームワークのテストの結果も、同じ形で書きます（[テストの仕様](../specs/testing.md#junit-の報告)）。

```sh
cuno test --junit target/junit.xml
```

- 前の実行のファイルは、ビルドの前に消します。ビルドに失敗したときに、前の成功の報告が残ることはありません。
- 終了コードは、`--junit` の有無で変わりません。

## ベンチマークを測る

関数の速さは、`benches/` に書いたベンチマークで測ります。書き方はテストと同じく、同梱のヘッダの小文字のマクロです（[テストの仕様](../specs/testing.md#ベンチマーク)）。

```c
// benches/sum.c
#include <cuno/bench.h>
#include <stdlib.h>

static long sum(const int *values, int n) {
    long total = 0;
    for (int i = 0; i < n; i++) {
        total += values[i];
    }
    return total;
}

cuno_bench("sum 1000") {
    int *values = calloc(1000, sizeof *values);   /* 測らない */
    cuno_bench_loop {
        cuno_bench_keep(sum(values, 1000));       /* 測る */
    }
    free(values);
}
```

```sh
cuno bench
```

```text
running 1 benchmark
bench sum 1000 ... 312 ns/iter (+/- 4)

bench result: ok. 1 measured; 0 failed; finished in 0.91s
```

- `cuno_bench_loop` の中だけを測ります。その外の準備と後片付けは測りません。
- `cuno_bench_keep` に渡した値は、最適化で計算ごと消されません。
- 既定のプロファイルは `release` です。最適化していないコードを測るときだけ、`--profile dev` と書きます（[コマンドの仕様](../specs/commands.md#cuno-bench-絞り込み)）。
- ベンチマークは 1 つずつ、別のプロセスで動きます。並列には動かさないので、互いの時間を乱しません。

## GoogleTest・Catch2・doctest を使う

すでにこれらで書いたテストがあるときや、例外を確かめたいときは、`Cuno.toml` の `[test] framework` にその名前（`"googletest"`・`"catch2"`・`"doctest"`）を書きます（[設定ファイルの仕様](../specs/manifest.md#test)）。

```toml
[test]
framework = "googletest"
```

`tests/` のファイルには、`TEST(Calc, Adds)` のように、そのフレームワークの書き方でテストを書きます。

cuno は、そのフレームワークに次のことを足します（[テストの仕様](../specs/testing.md#b-の要件)）。

- **取得とビルド**: フレームワークを cuno が取ってきてビルドし、`tests/` の各ファイルにリンクします。`CMakeLists.txt` も、テストの登録も要りません。
- **1 テスト 1 プロセス**: テストを 1 つずつ別のプロセスで動かします。クラッシュしたテストだけが失敗になり、時間制限もかかります。
- **同じ表示**: 結果は、cuno のテストと同じ形で表示し、`--junit` にも同じ形で書きます。
- **実行されないテストを成功にしない**: GoogleTest の無効にしたテスト（`DISABLED_`）は、スキップとして示します。テストを 1 つも持たない `tests/` のファイルはエラーです。

同じファイルに、cuno のテストを一緒に書くこともできます。実装と同じファイルに書くテストは、どの `framework` でも cuno のテストで書きます。

## 持たないもの

- サブケース（doctest の `SUBCASE`）とフィクスチャ専用の仕組みはありません。共通の処理は普通の関数で書きます（[テストの仕様](../specs/testing.md#共通ルール)）。
- 例外を確かめるマクロはありません。GoogleTest・Catch2・doctest を一緒に使います。
- モックはありません。必要なら外部のライブラリを使います（[テストの仕様](../specs/testing.md#範囲外)）。

## 予定

- OS や組み込みの、標準ライブラリのない環境でのテスト: 予定（M16、[ロードマップ](../roadmap.md#m16-os組み込み開発)）。
