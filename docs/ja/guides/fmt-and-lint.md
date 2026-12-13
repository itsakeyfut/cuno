# 整形と静的解析

このページを読むと、`cuno fmt` でコードを整形し、`cuno lint` で静的解析し、どちらも `Cuno.toml` の `[fmt]` と `[lint]` で調整できるようになります。

## 何を使うか

| コマンド | 中身 | 設定 |
|---|---|---|
| `cuno fmt` | clang-format | `Cuno.toml` の `[fmt]` |
| `cuno lint` | clang-tidy | `Cuno.toml` の `[lint]` |

- clang-format と clang-tidy は、版 17 以上が要ります。LLVM と一緒に入ります。見つからないときは、入れ方を示してエラー（終了コード 3）になります。`cuno doctor` で確かめられます（[dev-tools.md](../specs/dev-tools.md#ツールのバージョン)）。
- `.clang-format` と `.clang-tidy` は自分で書きません。cuno が `Cuno.toml` から作り、プロジェクトの直下に置きます。エディタの clangd もこれを読むので、エディタの整形・解析と `cuno fmt`・`cuno lint` の結果が一致します（[dev-tools.md](../specs/dev-tools.md#設定)）。
- cuno が作った `.clang-format` と `.clang-tidy` を書き換えても、次に作るときに上書きされます。自分で書いた `.clang-format` や `.clang-tidy` がすでにあるときは、上書きせずに残し、警告を出します。

## 整形する

```sh
cuno fmt
```

```text
   Formatted 1 file
```

- 整形するのは、パッケージのソースとヘッダです。`build` と `lint` が使うファイルと同じものを整形します（[dev-tools.md](../specs/dev-tools.md#対象ファイル)）。
- `cuno fmt` はコンパイラを使いません。コンパイラのない CI でも動きます。

CI では `--check` を使います。何も書き換えず、整形されていないファイルがあれば終了コード 1 になります（[commands.md](../specs/commands.md#cuno-fmt)）。

```sh
cuno fmt --check
```

```text
error: `src/mul.cpp` is not formatted
help: run cuno fmt to format them
```

## 整形のスタイル

手書きの `.clang-format` / `.clang-tidy` があるディレクトリで `cuno init` を実行すると、その設定を `Cuno.toml` の `[fmt]` / `[lint]` に取り込みます（[commands.md](../specs/commands.md#cuno-init-パス)）。

書かなければ、cuno の既定のスタイルで整形します。インデントは 4（スペース）、1 行は 100 文字まで、波括弧は同じ行、ポインタは C++ では `int* p`、C では `int *p` で、`#include` は並べ替えます（[dev-tools.md](../specs/dev-tools.md#cuno-既定スタイルstyle--cuno)）。

```toml
[fmt]
style = "microsoft"    # cuno（既定）/ llvm / google / microsoft / mozilla / webkit / chromium / gnu
indent-width = 4       # 書いたときだけ style の値を上書きする
column-limit = 120
use-tabs = false
exclude = ["third_party/**", "src/generated/*.cpp"]
```

- `indent-width`、`column-limit`、`use-tabs` は、書いたときだけ `style` の値を変えます。`style = "llvm"` だけなら、インデント 2、80 文字です（[dev-tools.md](../specs/dev-tools.md#fmt)）。
- `exclude` は、プロジェクトのルートからのパスに当てる glob です。`*` はディレクトリをまたがず、`**` は何段のディレクトリにも当たります（[dev-tools.md](../specs/dev-tools.md#対象ファイル)）。
- `#include` の順に意味があるヘッダ（`windows.h` など）は、空行で区切ります。区切りをまたいでは並べ替えません。

cuno の項目にない clang-format のオプションは、`[fmt.clang-format]` にそのまま書けます。書けるオプションは [clang-format のスタイルのオプション](https://clang.llvm.org/docs/ClangFormatStyleOptions.html) にあります。

```toml
[fmt.clang-format]
AllowShortFunctionsOnASingleLine = "Empty"
```

## 静的解析する

```sh
cuno lint
```

```text
C:\work\app\src\nul.cpp:1:22: warning: use nullptr [modernize-use-nullptr]
    1 | int f(int* p){ if(p==0) return 1; return 0; }
      |                      ^
      |                      nullptr
      Linted 4 files: 1 warning, 0 errors
```

- 指摘は clang-tidy の表示のまま出します。エディタや CI がそのまま読めます（[commands.md](../specs/commands.md#cuno-lint)）。
- ビルドと同じコンパイラと、`Cuno.toml` と同じフラグで解析します。テストのコード（`CUNO_TEST` の中）も解析します（[dev-tools.md](../specs/dev-tools.md#対象ファイル)）。
- `cuno lint --fix` は、自動で直せる指摘をソースに直します。ヘッダは書き換えません。ヘッダへの指摘は、`--fix` なしの `cuno lint` で確かめます（[commands.md](../specs/commands.md#cuno-lint)）。
- `cuno lint` は `--release` を受け付けません。解析は常に dev プロファイルの設定で行います。

## 解析のチェックを選ぶ

`[lint] preset` で、チェックの基本の組を選びます（[dev-tools.md](../specs/dev-tools.md#lint)）。

| `preset` | チェック |
|---|---|
| `none` | なし。`warn` と `deny` に書いたものだけ |
| `recommended`（既定） | バグの疑い（`bugprone-*`）、静的解析（`clang-analyzer-*`）、性能（`performance-*`）、意見の分かれないモダン化（`modernize-use-nullptr` など）。誤検知の少ないもの |
| `strict` | `recommended` に加えて、可読性（`readability-*`）、C++ Core Guidelines（`cppcoreguidelines-*`）、モダン化の残り |

preset のチェックは、指摘があっても警告で、終了コードは 0 です。チェックごとに `allow`、`warn`、`deny` で変えられます（[dev-tools.md](../specs/dev-tools.md#allow--warn--deny)）。

```toml
[lint]
preset = "recommended"
allow = ["modernize-use-auto"]          # 動かさない
warn = ["readability-*"]                # 警告にする
deny = ["bugprone-use-after-move"]      # エラーにする。指摘があれば終了コード 1
exclude = ["third_party/**"]
```

- 名前は clang-tidy のチェックの名前で、`modernize-*` のように `*` も使えます。チェックの一覧は [clang-tidy のチェック](https://clang.llvm.org/extra/clang-tidy/checks/list.html) にあります。
- 同じチェックがいくつかに当てはまるときは、具体的な名前がワイルドカードより、`deny` が `warn` より、`warn` が `allow` より優先します。
- 使っている clang-tidy が知らない名前を書くと、綴りの誤りに気づけるように警告が出ます（[commands.md](../specs/commands.md#cuno-lint)）。

チェックのオプションは、`[lint.check-options.<チェック名>]` に clang-tidy の名前のまま書きます（[dev-tools.md](../specs/dev-tools.md#check-options)）。

```toml
[lint.check-options.readability-identifier-naming]
ClassCase = "CamelCase"
FunctionCase = "lower_case"
```

## CI で使う

```sh
cuno fmt --check   # 整形されていなければ終了コード 1
cuno lint          # deny のチェックに指摘があれば終了コード 1
```

`cuno lint` を CI で止めたいチェックは、`deny` に書きます。preset のチェックのままでは警告で、CI は止まりません（[dev-tools.md](../specs/dev-tools.md#終了コード)）。

## 予定

- チームで決める lint のルール（スタイルガイドの preset、C/C++ の版ごとの推奨、関数や構文の禁止）: 予定（M10、#496）。
