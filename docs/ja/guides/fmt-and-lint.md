# 整形と静的解析

このページでは、`cuno fmt` での整形と `cuno lint` での静的解析、そしてその調整のしかたを案内します。設定は `Cuno.toml` の `[fmt]` と `[lint]` に書き、ツールごとの設定ファイルを自分で用意する必要はありません。

## これまでのやり方と比べると

clang-format と clang-tidy を直接使うときは、たとえば次のようにします。

```sh
# .clang-format と .clang-tidy を手で書いて、リポジトリに置く
find src include -name '*.cpp' -o -name '*.h' | xargs clang-format -i
clang-format --dry-run --Werror src/*.cpp           # CI で整形を確かめる
cmake -B build -DCMAKE_EXPORT_COMPILE_COMMANDS=ON    # clang-tidy に渡すコマンドを書き出す
run-clang-tidy -p build
```

cuno では、こうなります。

```sh
cuno fmt           # 整形する
cuno fmt --check   # CI で整形を確かめる
cuno lint          # 静的解析する
```

対象のファイルを集めるのも、clang-tidy に渡す `compile_commands.json` を用意するのも cuno がやります（[開発ツールの仕様](../specs/dev-tools.md#対象ファイル)）。

## 何を使うか

| コマンド | 中身 | 設定 |
|---|---|---|
| `cuno fmt` | clang-format | `Cuno.toml` の `[fmt]` |
| `cuno lint` | clang-tidy | `Cuno.toml` の `[lint]` |

- clang-format と clang-tidy は、バージョン 17 以上が要ります。LLVM と一緒に入ります。見つからないときは、入れ方を示してエラー（終了コード 3）になります。入っているかどうかは `cuno doctor` で確かめられます（[開発ツールの仕様](../specs/dev-tools.md#ツールのバージョン)）。
- `.clang-format` と `.clang-tidy` は自分で書きません。cuno が `Cuno.toml` から作り、プロジェクトの直下に置きます。エディタの clangd もこれを読むので、エディタの整形・解析と `cuno fmt`・`cuno lint` の結果が一致します（[開発ツールの仕様](../specs/dev-tools.md#設定)）。
- cuno が作った `.clang-format` と `.clang-tidy` を書き換えても、次に作るときに上書きされます。自分で書いた `.clang-format` や `.clang-tidy` がすでにあるときは、上書きせずに残し、警告を出します。

## 整形する

`cuno fmt` で整形します。

```sh
cuno fmt
```

```text
   Formatted 1 file
```

- 整形するのは、パッケージのソースとヘッダです。`build` と `lint` が使うファイルと同じものを整形するので、対象を自分で列挙する必要はありません（[開発ツールの仕様](../specs/dev-tools.md#対象ファイル)）。
- `cuno fmt` はコンパイラを使いません。コンパイラのない CI でも動きます。

CI で整形崩れを止めるには、`--check` を使います。何も書き換えず、整形されていないファイルがあれば終了コード 1 になります（[コマンドの仕様](../specs/commands.md#cuno-fmt)）。

```sh
cuno fmt --check
```

```text
error: `src/mul.cpp` is not formatted
help: run cuno fmt to format them
```

整形されていないファイルを 1 行ずつ示します。直すには `cuno fmt` を実行します。

## 整形のスタイル

手書きの `.clang-format` / `.clang-tidy` があるディレクトリで `cuno init` を実行すると、その設定を `Cuno.toml` の `[fmt]` / `[lint]` に取り込みます（[コマンドの仕様](../specs/commands.md#cuno-init-パス)）。

何も書かなければ、cuno の既定のスタイルで整形します。インデントは 4（スペース）、1 行は 100 文字まで、波括弧は同じ行、ポインタは C++ では `int* p`、C では `int *p` で、`#include` は並べ替えます（[開発ツールの仕様](../specs/dev-tools.md#cuno-既定スタイルstyle--cuno)）。

ほかのスタイルにするには、`style` にその名前を書きます。細かいところは、その下の項目で上書きできます。

```toml
[fmt]
style = "microsoft"    # cuno（既定）/ llvm / google / microsoft / mozilla / webkit / chromium / gnu
indent-width = 4       # 書いたときだけ style の値を上書きする
column-limit = 120
use-tabs = false
exclude = ["third_party/**", "src/generated/*.cpp"]
```

- `indent-width`、`column-limit`、`use-tabs` は、書いたときだけ `style` の値を変えます。`style = "llvm"` だけなら、インデント 2、80 文字です（[開発ツールの仕様](../specs/dev-tools.md#fmt)）。
- `exclude` は、プロジェクトのルートからのパスに当てる glob です。`*` はディレクトリをまたがず、`**` は何段のディレクトリにも当たります（[開発ツールの仕様](../specs/dev-tools.md#対象ファイル)）。
- `#include` の順に意味があるヘッダ（`windows.h` など）は、空行で区切ります。区切りをまたいでは並べ替えません。

cuno の項目にない clang-format のオプションも使えます。`[fmt.clang-format]` にそのまま書いてください。書けるオプションは [clang-format のスタイルのオプション](https://clang.llvm.org/docs/ClangFormatStyleOptions.html) にあります。

```toml
[fmt.clang-format]
AllowShortFunctionsOnASingleLine = "Empty"
```

## 静的解析する

`cuno lint` で静的解析します。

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

- 指摘は clang-tidy の表示のまま出します。エディタや CI がそのまま読めます（[コマンドの仕様](../specs/commands.md#cuno-lint)）。
- ビルドと同じコンパイラと、`Cuno.toml` と同じフラグで解析します。解析のためにフラグを書き直す必要はありません。テストのコード（`CUNO_TEST` の中）も解析します（[開発ツールの仕様](../specs/dev-tools.md#対象ファイル)）。
- `cuno lint --fix` は、自動で直せる指摘をソースに直します。ヘッダは書き換えません。ヘッダへの指摘は、`--fix` なしの `cuno lint` で確かめます（[コマンドの仕様](../specs/commands.md#cuno-lint)）。
- `cuno lint` は `--release` を受け付けません。解析は常に dev プロファイルの設定で行います。

## 解析のチェックを選ぶ

使うチェックは、`[lint] preset` で基本の組を選び、そこから調整します（[開発ツールの仕様](../specs/dev-tools.md#lint)）。

| `preset` | チェック |
|---|---|
| `none` | なし。`warn` と `deny` に書いたものだけ |
| `recommended`（既定） | バグの疑い（`bugprone-*`）、静的解析（`clang-analyzer-*`）、性能（`performance-*`）、意見の分かれないモダン化（`modernize-use-nullptr` など）。誤検知の少ないもの |
| `strict` | `recommended` に加えて、可読性（`readability-*`）、C++ Core Guidelines（`cppcoreguidelines-*`）、モダン化の残り |

preset のチェックは、指摘があっても警告で、終了コードは 0 です。特定のチェックを外すか、エラーにするには、`allow`、`warn`、`deny` に名前を書きます（[開発ツールの仕様](../specs/dev-tools.md#allow--warn--deny)）。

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
- 使っている clang-tidy が知らない名前を書くと、警告が出るので、綴りの誤りが分かります（[コマンドの仕様](../specs/commands.md#cuno-lint)）。

チェックのオプションは、`[lint.check-options.<チェック名>]` に clang-tidy の名前のまま書きます（[開発ツールの仕様](../specs/dev-tools.md#check-options)）。

```toml
[lint.check-options.readability-identifier-naming]
ClassCase = "CamelCase"
FunctionCase = "lower_case"
```

## コーディングルールを守らせる

チームの書き方の決まりを、チェックの名前を知らなくても、意図の名前で `[lint] rules` に書けます。ルールに反するコードがあれば、`cuno lint` は終了コード 1 で終わります（[開発ツールの仕様](../specs/dev-tools.md#rules)）。

```toml
[lint]
rules = ["no-c-casts", "no-unsafe-buffers", "no-unsafe-functions"]
```

- 書けるルールは、所有する生ポインタ、`malloc`、C の形のキャスト、C の配列、ポインタの演算、生のバッファへの添字、安全でない標準関数を使わないことや、`make_unique`・`nullptr`・`override`・`using` を使うことです。ゲームとエンジンのコード向けに、起動時にコードが走るグローバル変数（`no-global-constructors`）、`float` から `double` への暗黙の変換（`no-double-promotion`）、無駄なコピー（`no-needless-copies`）、値が切り捨てられうる暗黙の変換（`no-narrowing`）を禁止するルールもあります。名前と、それぞれが使う clang-tidy のチェックは [開発ツールの仕様](../specs/dev-tools.md#rules) にあります。
- ルールは `cuno lint` の中だけで確かめ、ビルドのフラグは変えません。`no-unsafe-buffers` のようにコンパイラの警告を使うルールも、その警告を clang-tidy に渡して確かめるので、MSVC や GCC でビルドするパッケージでも効きます。
- C++ だけのルールは、C のパッケージには書けません（エラーになります）。ワークスペースや `[base]` から受け継いだものは、C のパッケージでは外れます。
- 確かめられるのは書き方で、設計ではありません。`extern "C"` の中のキャストと配列も報告されません。

## CI で使う

CI では、次の 2 つを実行します。

```sh
cuno fmt --check   # 整形されていなければ終了コード 1
cuno lint          # deny のチェックに指摘があれば終了コード 1
```

あるチェックの指摘で CI を止めるには、そのチェックを `deny` に書くか、それを使うルールを `rules` に書きます。preset のチェックのままでは警告で、CI は止まりません（[開発ツールの仕様](../specs/dev-tools.md#終了コード)）。

## 予定

- チームで決める lint のルール（スタイルガイドの preset、C/C++ の規格のバージョンごとの推奨、チームが禁止する関数とヘッダ、ゲームとエンジンのコード向けのルール）: 予定（M13、#496）。
