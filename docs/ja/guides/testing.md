# テスト

C/C++ でテストを書き始めるまでに、何をしていましたか。フレームワークを取ってきて、ビルドに組み込んで、テストを登録して……。cuno なら、テストを書いて `cuno test` を実行するだけです。

このページでは、cuno のテスト用ヘッダでテストを書き、`cuno test` で実行するまでを紹介します。

## まず動かしてみる

`cuno new` で作ったプロジェクトには、テスト付きのサンプルが最初から入っています（[テストの仕様](../specs/testing.md#推奨する書き分けと-cuno-new-のサンプル)）。

```sh
cuno new hello
cd hello
cuno test
```

`src/calc.cpp` の関数の隣に書かれたテストが、そのまま動きます。インストールするものも、設定に書き足すものもありません。

## cuno のテストが減らすもの

CMake で GoogleTest を使うなら、`CMakeLists.txt` にこんな記述を足していたはずです。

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

そのうえで、`cmake --build` でビルドしてから `ctest` で実行します。cuno では、この記述がまるごと要りません。`Cuno.toml` に何も足さずに、これだけです。

```sh
cuno test
```

C++ のテストで重いのは、書き方よりもこの導入の手間です（[テストの仕様](../specs/testing.md#背景調査)）。cuno では、次のことが最初から手に入ります。

- **取ってくるものがない**: テスト用ヘッダは cuno に同梱されています。`cuno new` の直後から使えます（[テストの仕様](../specs/testing.md#a-の要件)）。
- **実装と同じファイルに書ける**: テストは `#ifdef CUNO_TEST` の中に書き、通常のビルドからは取り除かれます。外から見えない `static` 関数もテストできます（[テストの仕様](../specs/testing.md#推奨する書き分けと-cuno-new-のサンプル)）。
- **1 つのテストが壊れても、ほかは続く**: テストはテストごとに別のプロセスで動きます。クラッシュしたテストだけが失敗になり、例外を切ったビルドでも `cuno_require` はそのテストだけを止めます（[テストの仕様](../specs/testing.md#実行方式-1-テスト-1-プロセス)）。
- **並列に実行しても、出力が混ざらない**: 標準出力と標準エラー出力はテストごとに捕まえ、失敗したテストの分だけ表示します（[テストの仕様](../specs/testing.md#実行)）。
- **プログラムの出力で結果を取り違えない**: 結果はファイルで cuno に渡します。プログラムが何を表示しても、cuno はそれを結果として読みません（[テストの仕様](../specs/testing.md#cuno-とテスト実行ファイルの約束事)）。
- **実行されないテストを成功にしない**: `tests/` のファイルがテストを 1 つも登録しなければ、エラーになります。ほかのフレームワークで書いたテストが、黙って 0 件の成功になることはありません（[テストの仕様](../specs/testing.md#出力)）。

## 書き方は 1 つ

テストは、C でも C++ のどの規格でも、同梱のヘッダ `cuno/test.h` の小文字のマクロで書きます。C と C++ が混ざったパッケージでも、書き方は変わりません（[テストの仕様](../specs/testing.md#書き方-マクロ-api)）。

## 実装と同じファイルに書く

テストは、確かめたい関数のすぐ隣に書けます。テスト用のファイルを別に用意する必要はありません。ただし `main` のあるファイル（エントリファイル）はテストのビルドに入らないので、テストはそれ以外のファイルに書きます（[テストの仕様](../specs/testing.md#推奨する書き分けと-cuno-new-のサンプル)）。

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

- `cuno_test("名前")` と書くだけで、テストはプログラムの開始時に登録されます。cuno はソースを読んでテストを探しません（[テストの仕様](../specs/testing.md#共通ルール)）。
- `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge` は、失敗したときに両辺の値を表示します。`cuno_check(add(1, 2) == 3)` と書くこともできますが、値は表示されません（[テストの仕様](../specs/testing.md#書き方-マクロ-api)）。
- ほかに、浮動小数点数の `cuno_check_approx`、補足の `cuno_info`、スキップの `cuno_skip` があります（同じ節の表）。例外を確かめるものはありません。例外を確かめたいなら、GoogleTest・Catch2・doctest を使えます（下の「設定」）。

## C で書く

C でもテストは書けます。C のパッケージは、`Cuno.toml` に `c-std` だけを書きます（[設定ファイルの仕様](../specs/manifest.md#package)）。書き方は C++ と同じ `cuno/test.h` のマクロです。`CUNO_TEST` が定義されていないビルドでは、`cuno_test` は自動で消えるので、`#ifdef` で囲む必要もありません（[テストの仕様](../specs/testing.md#書き方-マクロ-api)）。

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

`tests/` のファイルは、`#ifdef CUNO_TEST` で囲まなくてかまいません。ファイルを置けば、それで登録されます。

```cpp
// tests/calc_test.cpp
#include <cuno/test.h>

int add(int a, int b);

cuno_test("add is commutative") {
    cuno_check_eq(add(2, 3), add(3, 2));
}
```

- `tests/` のサブディレクトリは、テストどうしで共有する補助コードの置き場所です。それ自体はテスト実行ファイルになりません（[テストの仕様](../specs/testing.md#実行)）。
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
- テストはテストごとに別のプロセスで動くので、止まるのはそのテストだけです。ほかのテストは続きます（[テストの仕様](../specs/testing.md#クラッシュを期待するテスト)）。

```text
test null input is refused ... ok (exit code 3)
```

止まり方は OS で違い、Linux では `ok (killed by signal 6, SIGABRT)` のように示します。

## サニタイザで動かす

範囲外のアクセスや未定義動作を、テストの実行中に見つけられます。サニタイザ用のプロファイルを `Cuno.toml` に書いておき、`--profile` で選ぶだけです。

```toml
[profile.asan]
inherits = "dev"
sanitize = ["address"]
```

```sh
cuno test --profile asan
```

- サニタイザを付けたビルドは、そのプロファイルの出力先に置かれます。ふだんのビルドと混ざらず、切り替えても全部をビルドし直しません。
- `"address"`（AddressSanitizer）はどのコンパイラでも使えます。ただし Windows の MinGW GCC は除きます。`"undefined"`（UndefinedBehaviorSanitizer）は、MSVC と MinGW GCC 以外で使えます。使えない組み合わせはエラーで教えます（[ビルドの仕様](../specs/build.md#サニタイザ)）。
- Windows では、サニタイザの DLL を cuno が `PATH` に置くので、設定は要りません。

## 実行する

一部のテストだけを動かしたいときは、名前の一部を渡すだけです。

```sh
cuno test              # すべてのテスト
cuno test add          # 名前に add を含むテストだけ
cuno test --nocapture  # 成功したテストの出力も表示する
cuno test --release    # リリースのプロファイルでビルドして実行する
cuno test --junit target/junit.xml  # CI 向けに、結果を JUnit 形式の XML にも書く
```

`cuno test` はテストのビルドを作ってから、テスト実行ファイルごとに結果を表示します。`--release`、`--profile`、`--compiler`、`--target-dir`、`-j` は `cuno build` と同じように使えます（[コマンドの仕様](../specs/commands.md#cuno-test-絞り込み)）。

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

失敗したテストは、場所と両辺の値がひと目でわかります。

- テストは並列に動き、終わった順に表示されます。並列数は `-j` で決めます（既定は CPU のコア数）（[テストの仕様](../specs/testing.md#実行)）。
- テストを実行するときの作業ディレクトリは、プロジェクトのルートです（`cuno run` と同じ）。
- テストに時間制限はありません。止まったテストは自分で中断します。
- 失敗したテストが 1 つでもあれば、終了コードは `1` です。絞り込みで 0 件になったときは `0` です（[コマンドの仕様](../specs/commands.md#cuno-test-絞り込み)）。
- 結果を書かずに終わったテスト（クラッシュや `exit` の呼び出し）は失敗です。クラッシュには名前が付きます（[テストの仕様](../specs/testing.md#出力)）。

  ```text
  the test ended without reporting a result (exit code 0xC0000005, access violation)
  ```

## 設定

設定は要りますか。いいえ、何も書かなくてかまいません。`Cuno.toml` の `[test] framework` で使うテストフレームワークを選べますが、書かなければ、このページで書いたテストの `"cuno"` になります（[設定ファイルの仕様](../specs/manifest.md#test)）。

```toml
[test]
framework = "cuno"
```

GoogleTest・Catch2・doctest で書いたテストがあるなら、`framework` にその名前（`"googletest"`・`"catch2"`・`"doctest"`）を書きます。cuno がフレームワークを取ってきてビルドし、`tests/` のテストを 1 つずつ実行します。このページの cuno のテストも、同じファイルに一緒に書けます（[テストの仕様](../specs/testing.md#b-の要件)）。

## 持たないもの

- サブケース（doctest の `SUBCASE`）とフィクスチャ専用の仕組みはありません。共通の処理は普通の関数で書きます（[テストの仕様](../specs/testing.md#共通ルール)）。
- モックはありません。必要なら外部のライブラリを使います（[テストの仕様](../specs/testing.md#範囲外)）。

## 予定

- カバレッジ（`cuno test --coverage`）とベンチマーク（`cuno bench`）: 予定（M10、[ロードマップ](../roadmap.md#m10-テストの拡充)）。
- OS や組み込みの、標準ライブラリのない環境でのテスト: 予定（時期未定、[ロードマップ](../roadmap.md#将来の検討事項)）。
