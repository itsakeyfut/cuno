# テスト

このページを読むと、cuno のテスト用ヘッダでテストを書き、`cuno test` で実行できるようになります。

ここに書くことはどれも仕様（[testing.md](../specs/testing.md)、[commands.md](../specs/commands.md#cuno-test-絞り込み)、[manifest.md](../specs/manifest.md#test)）にあることです。このページは新しいことを決めません。食い違えば仕様が正しいものです。

## cuno のテストが減らすもの

GoogleTest や Catch2 を使うには、フレームワークを取ってきて、ビルドに組み込み、テストを登録する手間がかかります。C++ のテストで重いのは書き方より、この導入の手間です（[testing.md](../specs/testing.md#背景調査)）。cuno では、次のことを何もせずに使えます。

- **取ってくるものがない**: テスト用ヘッダは cuno に同梱されています。`cuno new` の直後から使えます（[testing.md](../specs/testing.md#a-の要件)）。
- **実装と同じファイルに書ける**: テストは `#ifdef CUNO_TEST` の中に書き、通常のビルドからは取り除かれます。外から見えない `static` 関数もテストできます（[testing.md](../specs/testing.md#推奨する書き分けと-cuno-new-のサンプル)）。
- **1 つのテストが壊れても、ほかは続く**: テストはテストごとに別のプロセスで動きます。クラッシュしたテストだけが失敗になり、例外を切ったビルドでも `require` はそのテストだけを止めます（[testing.md](../specs/testing.md#実行方式-1-テスト-1-プロセス)）。
- **並列に実行しても、出力が混ざらない**: 標準出力と標準エラー出力はテストごとに捕まえ、失敗したテストの分だけ表示します（[testing.md](../specs/testing.md#実行)）。
- **プログラムの出力で結果を取り違えない**: 結果はファイルで cuno に渡し、プログラムが何を表示しても、cuno はそれを結果として読みません（[testing.md](../specs/testing.md#cuno-とテスト実行ファイルの約束事)）。
- **実行されないテストを成功にしない**: `tests/` のファイルがテストを 1 つも登録しなければ、エラーになります。ほかのフレームワークで書いたテストが、黙って 0 件の成功になることはありません（[testing.md](../specs/testing.md#出力)）。

## 書き方は 2 つ

| ヘッダ | 使う場面 | 形 |
|---|---|---|
| `cuno/test.hpp` | C++20 以降 | マクロなし。名前空間 `cuno::test` |
| `cuno/test.h` | C（C11 以降）と C++17 | 小文字のマクロ。接頭辞 `cuno_` |

どちらで書いても、実行と表示は同じです（[testing.md](../specs/testing.md#書き方-2-つの入口)）。C++ のパッケージの `.c` ファイルには `cuno/test.h` を使うなど、ファイルごとにその言語の書き方を使います（[testing.md](../specs/testing.md#共通ルール)）。

## 実装と同じファイルに書く（C++20）

関数の隣にテストを書きます。`main` のあるファイル（エントリファイル）はテストのビルドに入らないので、テストはそれ以外のファイルに書きます（[testing.md](../specs/testing.md#推奨する書き分けと-cuno-new-のサンプル)）。

```cpp
// src/calc.cpp
int add(int a, int b) { return a + b; }

#ifdef CUNO_TEST
#include <cuno/test.hpp>
static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add works", [] {
        expect(eq(add(1, 2), 3));     // 失敗しても続ける
        require(eq(add(0, 0), 0));    // 失敗したらこのテストを止める
    });
};
#endif
```

- `suite` を静的変数として置くと、中のテストがプログラムの開始時に登録されます。cuno はソースを読んでテストを探しません（[testing.md](../specs/testing.md#共通ルール)）。
- `eq` / `ne` / `lt` / `le` / `gt` / `ge` は、失敗したときに両辺の値を表示します。`expect(add(1, 2) == 3)` と書くこともできますが、値は表示されません（[testing.md](../specs/testing.md#モダン-apic20-以降)）。
- ほかに、浮動小数点数の `approx`、例外の `throws` / `nothrow`、補足の `info`、スキップの `skip` があります（同じ節の表）。

## C で書く

C のパッケージは、`Cuno.toml` に `c-std` だけを書きます（[manifest.md](../specs/manifest.md#package)）。C では `cuno/test.h` のマクロを使います。`CUNO_TEST` が定義されていないビルドでは、`cuno_test` は自動で消えます（[testing.md](../specs/testing.md#マクロ-apic--c17)）。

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

`clamp` は `static` なので、ほかのファイルからは呼べません。同じファイルに書いたテストからは呼べます。

## `tests/` に書く

公開している使い方を外から確かめるテストは、`tests/` に置きます。`tests/` の直下のファイルごとに 1 つのテスト実行ファイルになり、パッケージ本体とリンクされます（[testing.md](../specs/testing.md#実行)）。

パッケージ本体に、次の関数があるとします。

```cpp
// src/calc.cpp
int add(int a, int b) { return a + b; }
```

`tests/` のファイルは、`#ifdef CUNO_TEST` で囲まなくてかまいません。

```cpp
// tests/calc_test.cpp
#include <cuno/test.hpp>

int add(int a, int b);

static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add is commutative", [] {
        expect(eq(add(2, 3), add(3, 2)));
    });
};
```

- `tests/` のサブディレクトリは、テストどうしで共有する補助コードの置き場所です。それ自体はテスト実行ファイルになりません（[testing.md](../specs/testing.md#実行)）。
- 実装の細かいところは実装と同じファイルで、外から見た使い方は `tests/` で確かめる、という書き分けを勧めています（[testing.md](../specs/testing.md#推奨する書き分けと-cuno-new-のサンプル)）。

## 実行する

```sh
cuno test              # すべてのテスト
cuno test add          # 名前に add を含むテストだけ
cuno test --nocapture  # 成功したテストの出力も表示する
cuno test --release    # リリースのプロファイルでビルドして実行する
```

`cuno test` はテストのビルドを作ってから、テスト実行ファイルごとに結果を表示します。`--release`、`--profile`、`--compiler`、`--target-dir`、`-j` は `cuno build` と同じように使えます（[commands.md](../specs/commands.md#cuno-test-絞り込み)）。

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

- テストは並列に動き、終わった順に表示されます。並列数は `-j` で決めます（既定は CPU のコア数）（[testing.md](../specs/testing.md#実行)）。
- テストを実行するときの作業ディレクトリは、プロジェクトのルートです（`cuno run` と同じ）。
- テストに時間制限はありません。止まったテストは自分で中断します。
- 失敗したテストが 1 つでもあれば、終了コードは `1` です。絞り込みで 0 件になったときは `0` です（[commands.md](../specs/commands.md#cuno-test-絞り込み)）。
- 結果を書かずに終わったテスト（クラッシュや `exit` の呼び出し）は失敗です。クラッシュには名前が付きます（[testing.md](../specs/testing.md#出力)）。

  ```text
  the test ended without reporting a result (exit code 0xC0000005, access violation)
  ```

## 設定

`Cuno.toml` の `[test] framework` で、使うテストフレームワークを選びます。既定の `"cuno"` が、このページで書いたテストです。書かなければ `"cuno"` になります（[manifest.md](../specs/manifest.md#test)）。

```toml
[test]
framework = "cuno"
```

## 持たないもの

- サブケース（doctest の `SUBCASE`）とフィクスチャ専用の仕組みはありません。共通の処理は普通の関数で書きます（[testing.md](../specs/testing.md#共通ルール)）。
- モックはありません。必要なら外部のライブラリを使います（[testing.md](../specs/testing.md#範囲外)）。

## 予定

- GoogleTest と Catch2 のテストを `cuno test` で実行する: 予定（M10、#535）。それまでは、`tests/` に置いたそれらのテストはエラーになります。
- サニタイザ（`cuno test --sanitize address` など）: 予定（M10、#517）。
- クラッシュすることを確かめるテスト: 予定（M10、#536）。
- C と C++ でテストの書き方を 1 つ（`cuno/test.h` のマクロ）にそろえる: 予定（M10、#537）。
- カバレッジ（`cuno test --coverage`）とベンチマーク（`cuno bench`）: 予定（M10、[roadmap.md](../roadmap.md#m10-テストと配布の拡充)）。
- OS や組み込みの、標準ライブラリのない環境でのテスト: 予定（時期未定、[roadmap.md](../roadmap.md#将来の検討事項)）。
