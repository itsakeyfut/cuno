# コマンド体系

cuno のコマンドと、その共通オプション・コマンド別オプション、出力の形式、終了コードを決める。コマンド体系は cargo を基準に、C/C++ と cuno 固有の事情を加えたもの。

## 一覧

| 分類 | コマンド | 内容 |
|---|---|---|
| プロジェクト | `new` | 新規ディレクトリにプロジェクトを作成 |
| | `init` | 既存ディレクトリをプロジェクト化 |
| ビルド | `build` | ビルドのみ |
| | `run` | ビルドして実行 |
| | `check` | 構文・型チェックのみ（フラグは [ビルドの仕様](build.md#設定とフラグの対応)）。オブジェクトを作らず高速（MSVC と GCC だけは、ビルドと同じコンパイルをリンクなしで行う）。既定ではプログラムのソース（本体とエントリファイル）を確認し、`--tests` でテストのコード（`CUNO_TEST` を定義した本体と `tests/`）、`--all-targets` で両方を確認する |
| | `clean` | 出力先を削除 |
| テスト | `test` | テスト実行 |
| | `bench` | ベンチマーク実行 |
| 開発ツール | `fmt` | 整形。`--check` で整形済みか確認のみ（CI 用） |
| | `lint` | 静的解析。`--fix` で自動修正 |
| | `doc` | ドキュメント生成（未実装） |
| | `ide vs` / `ide vscode` | IDE 用ファイルの生成（[開発ツールの仕様](dev-tools.md)） |
| 依存 | `add` / `remove` | 依存の追加・削除 |
| | `update` | ロックファイルの更新 |
| | `tree` | 依存ツリーの表示 |
| | `fetch` | 依存の事前ダウンロード（オフライン作業用） |
| | `vendor` | 依存をリポジトリ内にコピー（ゲーム開発で好まれる方式だと考えている） |
| ツールチェーン | `toolchain list` / `toolchain default` | 検出したコンパイラの一覧・既定の選択 |
| | `toolchain install` | コンパイラの自動インストール（未実装） |
| 環境診断 | `doctor` | VS / Clang / clang-format 等が使えるかを診断し、対処法を案内 |
| 配布 | `install` | ビルドした実行ファイルをインストール（未実装） |
| | `package` / `publish` | パッケージ化・公開（未実装） |
| cuno 自体 | `self update` / `self uninstall` | cuno の自己更新・アンインストール（[配布の仕様](distribution.md#自己更新)） |
| 情報 | `metadata` | プロジェクト情報を JSON で出力（IDE・外部ツール連携用） |

## cuno 固有のコマンド

- **`doctor`**: 足りないものと対処法をすぐ示し、「気軽に始められない」ペインを解消する。
  - 理由: Windows での C/C++ 開発は最初の環境構築でつまずきやすい。
- **`toolchain`**: ツールチェーン管理を別のツールに分けず、cuno 本体に統合する。

## 共通オプション

### 全コマンドで使えるもの

| オプション | 説明 |
|---|---|
| `-v, --verbose` | 詳しく表示する。ビルド系コマンドでは実行したコンパイラのコマンドと、手順ごとに実行した理由（[ビルドの仕様](build.md#変更の判定)）も表示する |
| `-q, --quiet` | 表示を最小限にする |
| `--color <いつ>` | 色付け（auto / always / never） |

`-q` は状態の行だけを省く。状態の行とは、進み具合と要約の行（`Compiling`、`Running`、`Finished`、`Created`、`Removed`、`cuno doctor` の `Selected`・`Found`・`Info` など）。

`-q` でも、エラー・警告・`help:`、コマンドの結果（`cuno test` の各テストの行と `test result:` の行など）、コンパイラなどほかのプログラムの出力は残す。各コマンドの節にある `-q` の説明はこの規則を当てはめたもので、新しいコマンドもこれに従う。

`-v` と `-q` は同時に指定できない（使い方の誤り、終了コード 2）。設定ファイルの `[term] verbose = true` と `-q` では、`-q` に従う。

- 理由: `--color` と同じく、コマンド引数で明示した指定を設定ファイルより優先する。

設定ファイル（[設定ファイルの仕様](manifest.md)）は、引数を解釈した後、どのコマンドもそのコマンドの処理を始める前に読む。そのため `[term] color` と `[term] verbose` はすべてのコマンドに効く（`--help`、コマンドを指定しない `cuno`、使い方の誤りは、下のとおり設定ファイルを読む前に出す）。

読めない、または誤りのある設定ファイルはエラー（終了コード 3）で、コマンドの処理は始めない。ただし `cuno doctor` はそれを問題として示して診断を続ける（[`cuno doctor`](#cuno-doctor)）。

`cuno new` だけは、利用者の `<cuno home>/config.toml` だけを読み、カレントディレクトリの周りのプロジェクトの `Cuno.toml` と `.cuno/config.toml` は読まない。利用者の `config.toml` が読めない、または誤りがあるときは、ほかのコマンドと同じくエラー（終了コード 3）で、何も作らない。

- 理由: `cuno new` が作るのは新しいパッケージで、周りのプロジェクトの設定はそのパッケージのものではない。そのプロジェクトの設定が壊れていても、新しいパッケージを作るのを止める理由にならない。

### ビルド系コマンド（`build` / `run` / `check` / `test` / `bench`）で使えるもの

| オプション | 説明 |
|---|---|
| `--release` | release プロファイルでビルドする |
| `--profile <名前>` | 指定したプロファイルでビルドする。`dev`・`release` と、`Cuno.toml` の独自プロファイル（[ビルドの仕様](build.md#プロファイル)）。ないものはエラー（終了コード 3） |

`cuno lint` はこの 2 つを受け付けない（指定すると不明なオプションとして終了コード 2）。理由は [開発ツールの仕様](dev-tools.md#対象ファイル)。

### ビルド系コマンドと `lint`（`build` / `run` / `check` / `test` / `lint`）で使えるもの

| オプション | 説明 |
|---|---|
| `--compiler <名前>` | 使用するコンパイラ（msvc / clang / clang-cl / gcc / apple-clang）。値の説明は [設定ファイルの仕様](manifest.md) の `compiler` |
| `--target <ターゲット>` | クロスコンパイル（未実装）。予約のみで、指定するとエラー（終了コード 3）（[ツールチェーンの仕様](toolchain.md)） |
| `--target-dir <パス>` | 出力先（[ビルドの仕様](build.md)）。相対パスはカレントディレクトリ基準（環境変数 `CUNO_TARGET_DIR` も同じ） |
| `-j, --jobs <数>` | 並列数。既定は CPU コア数 |
| `--priority <優先度>` | ビルドの手順を動かす優先度（`low` / `normal`）。既定は `low`（[ビルドの仕様](build.md#並列数と優先度)） |
| `--locked` | `Cuno.lock` を書き換える必要があればエラー（終了コード 3）。CI 用（[依存ライブラリの仕様](dependencies.md#いつ取得し何を使うか)）。`fetch`・`tree` も受け付ける |
| `--offline` | ネットワークを使わない。依存がキャッシュになければエラー（終了コード 3）。`add`・`remove`・`fetch`・`tree` も受け付ける |
| `-p, --package <名前>` | ワークスペースで対象にするメンバー。繰り返せる。`fmt` も受け付ける。なければ、実行した場所で決まる（[設定ファイルの仕様](manifest.md#探し方とコマンドの対象)） |

`--color` の値:

| 値 | 意味 |
|---|---|
| `auto` | 端末に出力しているときだけ色を付ける。既定値 |
| `always` | 常に色を付ける |
| `never` | 色を付けない |

色付けは、次のうち上にあるものに従う。

1. `--color`
2. 設定ファイルの `[term] color`（[設定ファイルの仕様](manifest.md#term)）
3. 環境変数 `NO_COLOR`。値が空でも、設定されていれば `never` として扱う
4. 既定値 `auto`

理由: NO_COLOR の慣習では、利用者が引数や設定ファイルで明示した指定を NO_COLOR より優先する。環境全体で `NO_COLOR` を設定したまま、cuno だけ色を付けられる。

環境変数 `CLICOLOR` / `CLICOLOR_FORCE` は読まない。端末でない出力にも色を付けるには、`--color always` か `[term] color = "always"` を使う。

- 理由: 常に色を付ける方法はすでに 2 つあり、読む環境変数と順位の規則を増やさないため。

`--help`、コマンドを指定しない `cuno`、使い方の誤り（終了コード 2）の表示は、設定ファイルを読む前に出すため `[term] color` は効かず、`--color`、`NO_COLOR`、既定値 `auto` の順に従う。`--color` の値そのものが誤っている場合、その使い方の誤りの色は、`--color` がないものとして決める。

設定ファイルを読み終える前に出るエラー（設定ファイル自体の誤りなど）は、`--color` と `NO_COLOR` だけで決めた色で表示する。

### コマンドを指定しない場合（`--version` / `--help` / 引数なし）

| 実行 | 出力先 | 出力 | 終了コード |
|---|---|---|---|
| `cuno --version`（`-V`） | 標準出力 | 1 行目が `cuno <バージョン> (<コミット> <日付> <ターゲット>)` | `0` |
| `cuno --help`（`-h`） | 標準出力 | 使い方（英語） | `0` |
| `cuno`（コマンドなし） | 標準出力 | `--help` と同じ使い方 | `0` |

コマンドなしの `cuno` は使い方の誤りとして扱わない（cargo と同じ）。

`--version` の 1 行目は `cuno <バージョン>` で始まる。続く括弧には、次の値を空白で区切って示す。

```text
cuno 0.8.0 (1a2b3c4d5 2026-12-24 x86_64-pc-windows-msvc)
```

- `<コミット>`: ビルドしたコミットのハッシュの先頭 9 桁。
- `<日付>`: そのコミットの日付（`YYYY-MM-DD`）。
- `<ターゲット>`: ビルドしたターゲット（`x86_64-pc-windows-msvc`、`x86_64-unknown-linux-musl`、`aarch64-apple-darwin` など）。
- 分からない値は省き、推測した値で埋めない。crates.io の配布物からビルドしたとき（`cargo install cuno`）は git の履歴がないので、コミットは配布物に記録されたものを使い、日付は省く。値が 1 つもなければ括弧ごと省く。
- `cuno <バージョン>` の部分は形を変えない。ほかの情報は、その後ろの括弧と 2 行目以降に置く。
- 理由: 同じバージョンでも、リリースのバイナリ、後のコミットからの `cargo install`、手元のビルドを見分けられるようにするため。不具合の報告や CI のログで、どのコミットのどの OS 向けのバイナリかが分かる。
- 理由（前半を変えない）: スクリプトが先頭の `cuno <バージョン>` を読むため。

## コマンド別オプション

### `cuno new <パス>`

| オプション | 説明 |
|---|---|
| `--std <規格>` | 規格。言語もこれで決まる（`c11` / `c17` / `c23` なら C、`c++17` / `c++20` / `c++23` なら C++）。C と C++ を 1 つずつ、`,` で区切って（`--std c17,c++20`）指定できる。既定 `c++20` |
| `--compiler <名前>` | `Cuno.toml` の `[toolchain] compiler` に書くコンパイラ（値はビルド系コマンドの `--compiler` と同じ）。指定しなければ書かない |
| `--name <名前>` | パッケージ名。既定はディレクトリ名 |
| `--vcs <種類>` | バージョン管理（git / none）。既定 git |
| `--lib` | ライブラリのパッケージを作る（`kind = "static"`。種類は作った後に `Cuno.toml` で変える） |

**パッケージ名の規則**: 英数字・`-`・`_` のみ。先頭は英字。違反すればエラー（終了コード 2）。`--name` を省略してディレクトリ名が規則に合わない場合もエラーにし、`--name` での指定を案内する。

- Windows の予約名（`con`、`prn`、`aux`、`nul`、`com1`〜`com9`、`lpt1`〜`lpt9`。大文字・小文字を問わない）も、どの OS でもエラーにする。
  - 理由: パッケージ名はディレクトリ名と実行ファイル名になる。Windows ではこれらの名前のファイルやディレクトリを作れないか、作れても消しにくい。
- cuno がプロファイルのディレクトリに作るディレクトリの名前（`bench`、`coverage`、`gen`、`lib`、`obj`、`test`。大文字・小文字を問わない）も、どの OS でもエラー（終了コード 2）にし、何も作らない。`--lib` では、既定の実行ファイルを作らないので、エラーにしない。
  - 理由: パッケージ名は既定の実行ファイルの名前になり、ビルド系コマンドはその名前の実行ファイルをエラー（終了コード 3）にする（[プロジェクト構成の仕様](project-layout.md#エントリファイルとパッケージ本体)）。作った直後のパッケージがビルドできないことを、作る前に示す。終了コードもビルドと同じにする。

**作成先のディレクトリが既にある場合**はエラー（終了コード 2）。既存ディレクトリのプロジェクト化は [`cuno init`](#cuno-init-パス) で扱う。

Windows で、`<パス>` がドライブに依存する形（ドライブを書かずに `\` や `/` で始まる `/x`、ドライブの後に区切りがない `C:x`）ならエラー（終了コード 3）にし、何も作らない。

```text
error: the path is `<パス>`, which depends on the current drive
help: write an absolute path, or a path relative to the current directory
```

- 理由: どこに作るかが、そのときのドライブやドライブごとのカレントディレクトリで変わる。`--target-dir` などのパスと同じ扱い（[設定ファイルの仕様](manifest.md)）。

`--std` の規格を、その言語のキー（C なら `c-std`、C++ なら `cxx-std`）として `Cuno.toml` に書く（[設定ファイルの仕様](manifest.md)）。C と C++ を両方指定すると両方のキーを書き、パッケージは C++ になる。生成するサンプルは、C++ のコードが C のコードを呼ぶ形にする（下の「生成するもの」）。

- 理由: 両方を指定するのは、C++ のパッケージに C のソースを混ぜるため。C++ が C の関数を呼ぶには、宣言を `extern "C"` で囲む必要があり、サンプルがその書き方を示す。
- 書き方は `,` で区切る 1 通りだけ。`--std` を繰り返すとエラー（終了コード 2）。`,` の前後に空白を入れると（`--std "c17, c++20"`）、`,` で区切った各項目を空白を含めて 1 つの規格として読み、知らない規格のエラーにする。
  - 理由: 書き方を 1 通りにする。引用符で囲んだ文字列は 1 つの値に見え、2 つの規格を並べたものに見えない。
- 同じ規格を 2 回書いても（`--std c17,c17`）1 つとして扱う。
- 同じ言語の異なる規格（`--std c17,c23`）はエラー（終了コード 2）にし、何も作らない。どちらを使うか決められないため。
- 空白で区切った並び（`--std c17 c++20`）は受け付けない。`cuno new` は最後の引数がパスなので、`c++20` がパスと区別できないため。

`--compiler` は、名前が正しければそのまま書く。そのコンパイラがこのマシンにあるかは調べない（見つからなければ、最初のビルドが選択のエラーで示す。[ツールチェーンの仕様](toolchain.md)）。知らない名前は、ビルド系コマンドの `--compiler` と同じエラー（終了コード 3）で、何も作らない。

- 理由: 指定しないときに検出したコンパイラを書かないのは、`Cuno.toml` がチームで共有するファイルで、そのコンパイラのないメンバーのビルドが失敗するため。マシンごとの選択は `.cuno/config.toml` かユーザー単位の設定に書く。

`--lib` を付けると、ライブラリのパッケージを作る（[プロジェクト構成の仕様](project-layout.md#ライブラリ)）。作るものは下の「`--lib` で生成するもの」。

`--vcs` の値:

| 値 | 意味 |
|---|---|
| `git` | Git リポジトリとして初期化し、`.gitignore` を生成する。既定値 |
| `none` | バージョン管理の初期化をしない |

`git` では、次のようにする。

- git がインストールされていない場合は、警告を出して `none` と同じ動作にする。
- 既存の Git リポジトリの中に作る場合は `git init` しない（cargo と同じ）。`.gitignore` は生成する。
- git は依存の取得と同じ扱いで動かす（[依存ライブラリの仕様](dependencies.md) の「取得とキャッシュ」）。`PATH` からの探し方も、別のリポジトリを指す環境変数（`GIT_DIR` など）を渡さないことも同じ。
  - 理由: git のフックの中から `cuno new` を動かしたとき、作ったパッケージではなく別のリポジトリを初期化して、成功と表示しないようにする。

#### 生成するもの

| ファイル | 内容 |
|---|---|
| `Cuno.toml` | `[package]` の `name` / `version`（`0.1.0`）と、`--std` の言語のキー（`c-std` か `cxx-std`、両方を指定すれば両方。`--std` がなければ `cxx-std = "c++20"`）。`[build]` の `hardening = "standard"`（新しいプロジェクトは強化した状態から始める。[設定ファイルの仕様](manifest.md#build)）。`--compiler` を指定したときだけ `[toolchain]` の `compiler`。指定しなければコンパイラは書かない（自動選択に任せる） |
| `src/main.cpp`（C は `src/main.c`） | `src/calc.cpp`（C と、C と C++ の両方では `src/calc.c`）の関数を呼び、結果を出力する `main`。出力は規格に合わせる。C++17 / C++20 は `std::cout << ... << '\n'`、C++23 は `std::println`。ただし標準ライブラリが `std::println` を持たないとき（`__cpp_lib_print` がない。GCC 13 の libstdc++ など）は `std::cout << std::format(...)` を使うよう、サンプル自身が `#if` で分ける。C は `printf` |
| `src/calc.cpp` / `src/calc.h`（C は `.c` / `.h`。C と C++ の両方なら `.c` / `.h`） | 小さな関数と、そのソース内テスト（[テストの仕様](testing.md)）。C と C++ の両方では、`src/main.cpp` が呼ぶ C の関数で、`src/calc.h` の宣言を `#ifdef __cplusplus` の `extern "C"` で囲む。標準ヘッダ（`math.h` 等）と同じ名前を避ける（`src/` はインクルードパスに入るため、衝突すると標準ライブラリ側の `#include <math.h>` がこちらを読み込んでしまう） |
| `.gitignore` | `target/`、`.cuno/`、`compile_commands.json`、`.clang-format`、`.clang-tidy`、`/*.sln`（後の 4 つは cuno の生成物。[開発ツールの仕様](dev-tools.md)、[`cuno ide vs`](#cuno-ide-vs)） |

空の `tests/` / `examples/` / `benches/` は作らない。

#### `--lib` で生成するもの

| ファイル | 内容 |
|---|---|
| `Cuno.toml` | 上と同じ `[package]` と、`[lib]` の `kind = "static"` |
| `include/<名前>/<名前>.h`（C も `.h`） | 公開する関数の宣言。`<NAME>_API` を付ける |
| `src/<名前>.cpp`（C は `.c`） | その関数の実装と、ソース内テスト |
| `tests/<名前>.cpp`（C は `.c`） | 公開ヘッダだけを `#include <名前/名前.h>` で読んで呼ぶ結合テスト |
| `src/<名前>-c.c` / `src/<名前>-c.h`（C と C++ の両方のときだけ） | `src/<名前>.cpp` の関数が呼ぶ C の関数（`my-lib` なら `my_lib_add`）と、そのソース内テスト。ヘッダは公開しない（`src/` の中に置く）。宣言を `#ifdef __cplusplus` の `extern "C"` で囲む |
| `.gitignore` | 上と同じ |

`main` は作らない。作った直後に、どのコンパイラ（MSVC・clang-cl・clang・GCC）と規格でも、`cuno build`・`cuno fmt --check`・`cuno lint`・`cuno test` が警告なしで通る。

公開する関数は、`cuno new` の見本と同じ `int add(int a, int b)`。ファイル名とディレクトリ名は、パッケージ名をそのまま使う（`my-lib` なら `include/my-lib/my-lib.h`）。コードの中では、パッケージ名の `-` を `_` にした識別子（`my-lib` なら `my_lib`）を使う。

`--lib` では、生成するコードがそのままでは壊れる名前をエラー（終了コード 2）にし、何も作らない。

```text
error: `<名前>` cannot name a library: <理由>
help: name the package with --name
```

言語によらず、次の名前を拒む。

- C と C++ のキーワード（`int`、`class`、`and_eq` など）。`--std` によらず、cuno が扱うどの規格（C23・C++23 まで）のキーワードも拒む。大文字・小文字を区別する。
- `std`（C++ の標準ライブラリの名前空間）。大文字・小文字を区別する。
- 次のマクロの名前（cuno と、見本とテストの実行時ライブラリが読む標準ヘッダが定義するもの）: `NDEBUG`、`assert`、`errno`、`NULL`、`EOF`、`stdin`、`stdout`、`stderr`、`offsetof`、`setjmp`、`va_arg`、`va_copy`、`va_end`、`va_start`。これだけで、大文字・小文字を区別する。
- 識別子に `__` を含む、または `_` で終わる名前（`a__b`、`a-_b`、`a_`、`a-` など）。C と C++ が予約する識別子になる。
- `cuno`、または `cuno_` か `cuno-` で始まる名前（大文字・小文字を問わない）。cuno 自身の名前（`CUNO_TEST`、`<cuno/...>`）とぶつからないようにする。
- `main`（大文字・小文字を問わない）。`src/main.*` はエントリファイルになり、ライブラリの本体に入らない。

理由: 名前は C++ の名前空間、C の接頭辞、ファイル名になる。これらの名前では、`cuno new` は成功と報告するのに、生成したパッケージがビルドできない（`std` では未定義動作のままビルドできる）。

書き方は言語に合わせる。

- C++: ヘッダは `#pragma once`。`add` は識別子の名前空間に入れる（`my-lib` なら `my_lib::add`）。
  - 理由: 依存するパッケージどうしで、名前がぶつからないようにする。
- C: ヘッダはインクルードガード（`<NAME>_<NAME>_H`。`my-lib` なら `MY_LIB_MY_LIB_H`）。
  - 関数名に識別子を接頭辞として付ける（`my-lib` なら `my_lib_add`）。
    - 理由: C には名前空間がない。同じ名前の関数を持つライブラリを 2 つリンクすると、リンクの順でどちらかが黙って使われる。
  - 宣言を `#ifdef __cplusplus` の `extern "C"` で囲む。
    - 理由: C++ のパッケージがこのライブラリに依存したとき、名前の付け方（マングリング）が合わずにリンクで失敗しないようにする。
- C と C++ の両方: 公開ヘッダ、`src/<名前>.cpp`、結合テストは C++ と同じ。`src/<名前>.cpp` の `add` は、`src/<名前>-c.c` の C の関数を呼ぶ。C の関数名とヘッダのインクルードガード（`<NAME>_C_<NAME>_H`。`my-lib` なら `MY_LIB_C_MY_LIB_H`）は C の書き方にそろえる。
  - 理由: C の関数も、公開しないがライブラリに入ってリンクされる。名前がほかのライブラリとぶつからないよう、C と同じく接頭辞を付ける。
  - 理由: C のファイルを `src/` の下のディレクトリに置かない。`src/` はインクルードパスで公開ヘッダより先に探されるので、パッケージ名と同じ名前のディレクトリ（名前が `c` なら `src/c/c.h`）は、公開ヘッダ `<名前>/<名前>.h` を隠す。インクルードガードも、どの名前でも公開ヘッダのもの（`<NAME>_<NAME>_H`）と違う。

テストは `cuno new` と同じく、どの規格でも `cuno/test.h` のマクロで書く（[テストの仕様](testing.md)）。`main` は書かない（`cuno test` が用意する）。

#### 表示とエラー

作り終えたら次の行を表示する（`-q` では出さない）。

```text
     Created `<名前>` package
```

下の表のエラーは終了コード 2。ファイルやディレクトリを作れない場合は終了コード 3。

| 場合 | メッセージ |
|---|---|
| 名前が規則に合わない | `` error: `<名前>` is not a valid package name `` と `help: a package name starts with a letter and has only letters, digits, - and _`。名前がディレクトリ名から来た場合は `help: name the package with --name` も出す |
| 名前が Windows の予約名 | `` error: `<名前>` is a reserved name on Windows `` と `help: choose another name` |
| 名前が cuno のディレクトリの名前 | `` error: `<名前>` cannot name a package: its executable would take the name of cuno's `<ディレクトリ>` directory `` と `help: choose another name; bench, coverage, gen, lib, obj and test are cuno's`。名前がディレクトリ名から来た場合は `help: name the package with --name` も出す |
| 作成先がある | `` error: `<パス>` already exists `` |
| `--std` が知らない規格 | `` error: `<規格>` is not a standard cuno knows `` と `help: use one of c11, c17, c23, c++17, c++20, c++23` |
| `--std` が同じ言語の異なる規格を 2 つ指定した | `` error: --std gives two <言語> standards, `<規格>` and `<規格>` `` と `help: give at most one C standard and one C++ standard`（`<言語>` は `C` か `C++`） |

git が見つからない場合は、次の警告を出す。

```text
warning: git was not found; the package is not under version control
```

`git init` が失敗した場合も、次の警告にとどめる（ファイルは作り終えているため、作ったものは消さない）。

```text
warning: git init failed: <git の出力>
```

### `cuno init [パス]`

既存のディレクトリ（既定はカレントディレクトリ）をパッケージにする。オプションは `cuno new` と同じ（`--std`、`--compiler`、`--name`、`--vcs`、`--lib`）。パッケージ名の規則、`--std` と `--compiler` の扱い、ドライブに依存する `[パス]` をエラーにすることも `cuno new` と同じ。

ディレクトリの中身で、書くものを決める。

| ディレクトリの中 | 書くもの |
|---|---|
| `src/` にエントリファイル（`src/main.*` か `src/bin/` 直下のソース。[プロジェクト構成の仕様](project-layout.md#エントリファイルとパッケージ本体)）がある | `Cuno.toml` だけ |
| ソース（`.c` / `.cpp` / `.cc` / `.cxx`）が 1 つもない | `Cuno.toml` と、`cuno new` と同じ `src/main.*`・`src/calc.*` |
| ソースはあるが、上のどちらでもない（`src/` の外にだけある、`src/` にエントリファイルがない） | 何も書かずにエラー（終了コード 2） |

- 理由: `src/` の外のソースを `[[bin]]` に書かないのは、cuno はパッケージ本体を `src/` からしか集めないので、入口だけを書いても、ほかのソースはビルドされずにリンクで失敗するため。

言語は `--std` で決まり、C と C++ の両方を指定すれば C++（`cuno new` と同じ）。`--std` がなければ、`src/` のソースから決める。C++ のソースが 1 つでもあれば C++（`cxx-std = "c++20"`）、`.c` だけなら C（`c-std = "c17"`）、ソースがなければ C++（`cuno new` と同じ）。

`Cuno.toml` の中身は `cuno new` と同じ（`[package]` の `name` / `version` と、言語のキー、`[build]` の `hardening = "standard"`。`--compiler` を指定したときだけ `[toolchain]`）。

`--lib` では、`cuno new --lib` と同じく、ライブラリにできない名前をエラーにする。`Cuno.toml` に `cuno new --lib` と同じ `[lib]` を書き、上の表を次のように読み替える。

- ソースが 1 つもない: `cuno new --lib` と同じファイルを書く。
- `src/` にソースがある: `Cuno.toml` だけを書く。エントリファイルがなくてもエラーにしない（表の 3 行目の「エントリファイルがない」場合の、`src/ has no executable to build` のエラーは `--lib` では起きない）。エントリファイルがあれば、ライブラリと実行ファイルの両方を持つパッケージになる。
- その `src/` がライブラリにならない（エントリファイルしかなく、`static` の本体のソースがない、など）: ビルドが出すのと同じエラー（終了コード 3。[プロジェクト構成の仕様](project-layout.md#ライブラリ)）にし、何も書かない。ビルドがソースを集めるときのエラーは、どれも同じように扱う。
- ソースが `src/` の外にだけある: `--lib` なしと同じエラー。

> [!NOTE]
> 既存のソースが `<NAME>_API` を自分で定義している（`#define <NAME>_API __declspec(dllexport)` など、Windows のライブラリによくある書き方）と、cuno の定義（コマンドラインの `<NAME>_API`）と重なり、ビルドで再定義の警告（`warnings-as-errors` ではエラー）になることがある。`cuno init --lib` はこれを調べない。利用者はその定義を消して、cuno の定義に任せる（[プロジェクト構成の仕様](project-layout.md#ライブラリ)）。

**既存のファイルは上書きしない。** 書くファイルのどれかがすでにあれば、何も書かずにエラーにする。ただし `.gitignore` と、下の「手書きの `.clang-format` / `.clang-tidy` の取り込み」は例外。

**手書きの `.clang-format` / `.clang-tidy` の取り込み。** ディレクトリ直下に、cuno が生成した印（[開発ツールの仕様](dev-tools.md#設定)）のない `.clang-format` / `.clang-tidy` があれば、その設定を `Cuno.toml` の `[fmt]` / `[lint]` に取り込み、そのファイルを cuno の生成物で置き換える。取り込みは一度だけで、その後の正は `Cuno.toml`。

- 理由: 残すとエディタは手書きのファイルを読み続け、`cuno fmt` / `cuno lint` と結果が食い違う。両方を同期すると正が 2 つになる。元の内容は `Cuno.toml` に移り、Git で管理していれば履歴から戻せる。
- `.clang-format` の対応。
  - `BasedOnStyle` は `style` に（大文字と小文字を区別しない。`llvm`・`google`・`microsoft`・`mozilla`・`webkit`・`chromium`・`gnu`）。書いていなければ clang-format の既定と同じ `style = "llvm"`。
  - `IndentWidth`・`ColumnLimit` は `indent-width`・`column-limit` に。`UseTab: Never` は `use-tabs = false`、`UseTab: ForIndentation` は `use-tabs = true`。`TabWidth` を書いていなければ、そのスタイルのタブ幅（`microsoft` は 4、ほかは 8）を `[fmt.clang-format]` に書く。
  - それ以外のキー（`UseTab` のほかの値を含む）は、書かれたとおり `[fmt.clang-format]` に（入れ子の表やリストもそのまま）。
  - `Language` で分けた複数のドキュメントは、clang-format と同じに読む。`Language: Cpp` のものを、先頭の `Language` のないものに重ねて取り込む。ただし `Language: Cpp` のものが `BasedOnStyle` を書いていれば、先頭のものは使わない。`Language: Cpp` のものがなければ、先頭の `Language` のないものを取り込む。
- `.clang-tidy` の対応。
  - `preset = "none"` にし、`Checks` の `-` で始まるパターンは `allow` に、それ以外は `warn` に。
  - `WarningsAsErrors` のパターンが丸ごと含む `warn` のパターンは、すべて `deny` に移す。`warn` のパターンより狭いパターンは、そのまま `deny` に足す。
  - `CheckOptions` は `[lint.check-options.<チェック>]` に（`<チェック>.<オプション>` の名前を最後の `.` で分ける）。
- 次のものは取り込まず、1 つずつ名前を挙げて警告する。
  - `[fmt.clang-format]`・`allow` などが受け付けない名前や値。
  - `BasedOnStyle: InheritParentConfig` と、ほかの `Language` のドキュメント。
  - `HeaderFilterRegex`・`ExtraArgs`・`FormatStyle` など、`[lint]` にない `.clang-tidy` のキー。
  - `Checks` で、向きの違う 2 つのパターンが重なり、cuno が書かれた順と逆に並べるもの（cuno は広いパターンを先に置く。[開発ツールの仕様](dev-tools.md#allow--warn--deny)）。後のパターンが前のものを丸ごと含めば前のものを、そうでなければ後のものを取り込まない。前者は clang-tidy と同じ結果になる。
  - `WarningsAsErrors` で、`Checks` がどれも有効にしないパターン、`Checks` のパターンの一部だけにかかるパターン、`allow` に入るチェックにもかかる狭いパターン、`-` で始まるパターン（cuno はエラーから外す指定を持たない）。
- 先頭の BOM は読み飛ばす。UTF-8 でないファイル、読めない YAML と、エイリアス（`*名前`）を使うもの、1 MiB より大きいもの、表やリストの入れ子が 32 段より深いものはエラー（終了コード 3）で、何も書かない。
  - 理由: `cuno init` は手元に取得したリポジトリで実行されうる。エイリアスは数行で際限なく展開できる。
- 取り込んだファイルごとに、状態の行 `Imported .clang-format into [fmt]`（`.clang-tidy` なら `into [lint]`）を出す（`-q` では出さない）。
- `CMakeLists.txt` などほかのビルドツールの設定は読まない。

`--vcs git`（既定）では、`cuno new` の `.gitignore` の行（`target/` など）のうち、すでにある `.gitignore` に書かれていないものを末尾に足す（既存の行、改行の形、BOM はそのまま残す）。`.gitignore` がなければ作る。

- 理由: 既存のプロジェクトをパッケージにすると、cuno の生成物（`target/` など）が新たにできる。足さないと誤ってコミットしやすい。

Git の扱いは `cuno new` と同じ（既存のリポジトリの中なら `git init` しない。git がない、`git init` が失敗した場合は警告にとどめる）。

書き終えたら次の行を表示する（`-q` では出さない）。

```text
     Created `<名前>` package
```

| 場合 | メッセージ |
|---|---|
| ディレクトリがない | `` error: `<パス>` does not exist `` と `help: use cuno new to create a package in a new directory` |
| パスがディレクトリでない | `` error: `<パス>` is not a directory `` |
| `Cuno.toml` がすでにある | `` error: `<パス>` already has a Cuno.toml `` |
| ソースが `src/` の外にだけある | `` error: sources found outside src/: <見つけたソース> `` と `help: move them under src/, with the program's main in src/main.cpp (or src/main.c)` |
| `src/` にソースはあるが、実行ファイルになるもの（エントリファイル）がない | `` error: src/ has no executable to build `` と `help: put the program's main in src/main.cpp (or src/main.c), or each program in src/bin/` |
| 書くファイル、またはその上のディレクトリの場所に、別のものがすでにある（`src/main.cpp` を書くのに `src` がファイル、など） | `` error: <ファイル> already exists `` と `help: cuno init writes no file that is there; move it aside, or add Cuno.toml by hand` |
| `--vcs git` で、すでにある `.gitignore` に足せない（ファイルでない、リンク、UTF-8 として読めない） | `` error: cannot add to .gitignore: <理由> `` と `help: make it a text file in UTF-8, or use --vcs none` |

見つけたソースは、多ければ最初の 5 つと残りの数を示す（`and 2 more`）。

`src/` の中は、ビルドがソースを集めるのと同じ規則で探す（名前が `.` で始まるディレクトリも読む。[プロジェクト構成の仕様](project-layout.md#エントリファイルとパッケージ本体)）。

- 理由: init とビルドが別の規則で探すと、init が「ソースがない」として雛形を書いたのに、ビルドがほかのソースも集めてリンクする、といった食い違いが起きる。

ビルドと同じく、次のときはエラー（終了コード 3）にし、何も書かない。これらは、名前や言語の指定などほかの誤りより先に判断する。

| 場合 | メッセージ |
|---|---|
| `src/` そのものが自前の `Cuno.toml` を持つ | `error: src/ has its own Cuno.toml, which would make it another package` |
| `src/` の中に読めないディレクトリがある | ``error: cannot read <ディレクトリ>: <理由>`` |

`src/` の外は、パッケージ本体を集めない場所なので、最上位の `target/`、名前が `.` で始まるディレクトリ（`.git/` などツールの置き場）、自前の `Cuno.toml` を持つディレクトリ（別のパッケージ）、リンクの中は探さない。`src/` かどうかと `target/` かどうかは、ビルドと同じくファイルシステムの規則で決める（Windows では `Src/` も `src/`、`Target/` も `target/`）。

エラーはすべて、何かを書く前に判断する。エラーで止まったときに、書きかけのものは残らない。

### `cuno run`

| オプション | 説明 |
|---|---|
| `--bin <名前>` | 実行する実行ファイル（複数ある場合は必須。省略するとエラーで候補を表示） |
| `-- <引数...>` | `--` 以降をプログラムに渡す |

実行時の作業ディレクトリは**プロジェクトのルート**（`Cuno.toml` のある場所）。ゲームのアセットを相対パスで読む場合の基準になる。

`cuno build` と同じようにビルドしてから（表示と失敗時の扱いも同じ）、選んだ実行ファイルを実行する。

実行ファイルの選び方: 1 つだけならそれ。`--bin` があればその名前のもの。Windows では、実行ファイル名の重複を確かめるときと同じく、大文字と小文字を区別せずに比べる（`--bin APP` で `app` を実行する。[プロジェクト構成の仕様](project-layout.md#エントリファイルとパッケージ本体)）。どちらもビルドの前に確かめる。

- 理由: 重複の確かめ方と同じ比べ方なら、当てはまる実行ファイルは必ず 1 つで、出力先でも同じファイルになる。

複数あって `--bin` がない場合は、エラー（終了コード 2）で候補の名前を `help:` に示す。

```text
error: several executables can be run; choose one with --bin
help: available: app, tool
```

`--bin` の名前の実行ファイルがない場合も、同じ `help:` を添えたエラー（終了コード 2）。

```text
error: no executable named `x`
```

実行の前に `Running` の行に実行ファイルのパスを示す（カレントディレクトリからの相対パス。その下になければ絶対パス）。`-q` では出さない。

```text
    Finished `dev` profile [unoptimized + debuginfo] in 1.24s
     Running `target\debug\app.exe`
```

プログラムには cuno が受け取った環境変数をそのまま渡す（コンパイラ用に解決した Windows の環境ではない）。標準入力・標準出力・標準エラー出力はつないだまま。

終了コードはプログラムの終了コード（[終了コード](#終了コード)）。

プログラムが下の表の終了コード（クラッシュや、DLL の読み込みの失敗）で終わったときは、終了コードはそのまま返し、標準エラーに次の 1 行を出す。表にない終了コードでは何も出さない。

```text
error: `target\debug\app.exe` ended with exit code 0xC0000005, access violation
```

パスは `Running` の行と同じ。DLL の行はプログラムが起動する前の失敗なので、どの行にも「クラッシュした」とは書かない。

`cuno test` も、結果を書かずに終わったテストと、`--list` が失敗したテスト実行ファイルの終了コードに同じ名前を付ける（[テストの仕様](testing.md#出力)）。

| 終了コード | 名前 | よくある原因 |
|---|---|---|
| `0xC0000005` | `access violation` | null や解放済みのメモリへのアクセス |
| `0xC00000FD` | `stack overflow` | 深すぎる再帰、大きなローカル配列 |
| `0xC0000094` | `integer division by zero` | 整数の 0 での除算 |
| `0xC0000095` | `integer overflow` | `INT_MIN / -1` |
| `0xC000001D` | `illegal instruction` | CPU が持たない命令（ほかの CPU 向けのビルド） |
| `0xC0000096` | `privileged instruction` | ユーザーモードで使えない命令 |
| `0xC0000374` | `heap corruption` | 二重解放、確保した範囲の外への書き込み |
| `0xC0000409` | `fail fast` | Release ビルドの `abort()`、`__fastfail`、セキュリティチェックの失敗 |
| `0x80000003` | `breakpoint` | デバッガなしでの `__debugbreak()` |
| `0xC0000135` | `DLL not found` | 必要な DLL が見つからない |
| `0xC0000139` | `entry point not found` | DLL に必要な関数がない（DLL のバージョンの違い） |
| `0xC0000142` | `DLL initialization failed` | DLL の初期化の失敗 |

- 理由: これらの終了コードは、Windows の例外コード（NTSTATUS）を知らないと読めない。
- 理由: `0xC0000409` の Windows での名前は `STATUS_STACK_BUFFER_OVERRUN` だが、主な原因は `abort()` や捕まえられなかった例外なので、それを出す仕組みの名前（fail fast）で呼ぶ。
- 理由: 表にないコードに名前を付けないのは、普通の終了と区別できないため（MSVC の Debug ビルドの `abort()` は `3` で終わり、`exit(3)` と同じ）。
- 理由: `Ctrl+C` で止めた `0xC000013A` を表に入れないのは、利用者が止めたことが分かっているため。

Linux と macOS でプログラムがシグナルで終わったときは、終了コードを 128 + シグナルの番号（`SIGSEGV` なら 139）にし、標準エラーに次の 1 行を出す。名前は `SIGSEGV`・`SIGABRT`・`SIGFPE`・`SIGILL`・`SIGBUS`・`SIGTRAP`・`SIGKILL`・`SIGTERM`・`SIGINT` に付け、それ以外は番号だけを出す。番号はその OS のもの（`SIGBUS` は Linux で 7、macOS で 10）。

```text
error: `target/debug/app` was killed by signal 11 (SIGSEGV)
```

- 理由: シェルと同じ番号にすれば、スクリプトから普通の終了と区別できる。シグナルで終わったことを 1 で返すと、普通に 1 で終わったのと見分けられない。

### `cuno test [絞り込み]`

| オプション | 説明 |
|---|---|
| `[絞り込み]` | 名前に指定文字列を含むテストだけを実行する |
| `--nocapture` | テスト中の標準出力・標準エラー出力を常に表示する（既定は失敗したテストの分だけ） |
| `--junit <パス>` | 結果を JUnit 形式の XML にも書く（[テストの仕様](testing.md#junit-の報告)）。終了コードは変わらない |
| `--timeout <秒>` | 1 つのテストの時間制限。`Cuno.toml` の `[test] timeout` より優先する。`0` で制限なし（[テストの仕様](testing.md#実行)） |
| `--fail-fast` | 最初にテストが失敗したら、新しいテストを始めない（[テストの仕様](testing.md#実行)） |

ビルド系コマンドの共通オプション（`--release`、`--profile`、`--compiler`、`--target-dir`、`-j`）も使える。

テストビルド（[ビルドの仕様](build.md#出力先ディレクトリ)）を `cuno build` と同じようにビルドしてから（表示と失敗時の扱いも同じ）、テスト実行ファイルごとに、実行する前に `Running` の行で実行ファイルのパスを示し、結果を [テストの仕様](testing.md#出力) の形式で表示する。

`Running` の行の実行ファイルのパスは、`cuno run` と同じくカレントディレクトリからの相対パス（その下になければ絶対パス）。`-q` では `Running` の行を出さない（テストの行、失敗の詳細、`test result:` の行は出す）。

絞り込みは、すべてのテスト実行ファイルに同じように当てる。当てはまるテストがない実行ファイルも `running 0 tests` と表示する。

終了コード: すべて成功（絞り込みで 0 件の場合も）は `0`。失敗したテストが 1 つでもあれば `1`。一覧を取れないテスト実行ファイル（[テストの仕様](testing.md#出力)）があっても `1`。ビルドの失敗も `1`（[終了コード](#終了コード)）。

### `cuno bench [絞り込み]`

| オプション | 説明 |
|---|---|
| `[絞り込み]` | 名前に指定文字列を含むベンチマークだけを実行する |
| `--timeout <秒>` | 1 つのベンチマークの時間制限。`Cuno.toml` の `[test] timeout` より優先する。`0` で制限なし |

ビルド系コマンドの共通オプション（`--profile`、`--compiler`、`--target-dir`、`-j`、`-p`）も使える。プロファイルの既定は `release`（`--release` を付けなくてもよい）。

`benches/` のファイルごとのベンチマークの実行ファイル（[ビルドの仕様](build.md#出力先ディレクトリ)）を `cuno build` と同じようにビルドしてから、実行ファイルごとに `Running` の行で実行ファイルのパスを示し、結果を [テストの仕様](testing.md#ベンチマーク) の形式で表示する。`-q` では `Running` の行を出さない。

- 理由（既定が `release`）: 最適化していないコードの時間は、測る意味がほとんどない。`dev` で測るには、`--profile dev` と書いて選ぶ。

終了コード: すべて測れた（絞り込みで 0 件、`benches/` がない場合も）は `0`。異常終了した、または時間制限で止めたベンチマークが 1 つでもあれば `1`。一覧を取れない実行ファイルがあっても `1`。ビルドの失敗も `1`。

### `cuno clean`

| オプション | 説明 |
|---|---|
| `--release` / `--profile <名前>` | そのプロファイルの出力だけ削除する。指定なしなら出力先全体を削除する |
| `--target-dir <パス>` | 削除対象の出力先（[ビルドの仕様](build.md) の優先順位に従う） |

プロファイルの指定がなければ出力先全体を、あれば `<出力先>/<プロファイルのディレクトリ>`（`dev` は `debug`）だけを削除する。出力先の外のものは削除しない。

削除の前に、出力先を [ビルドの仕様](build.md#出力先ディレクトリ) の規則で確かめる。プロジェクトそのものやその上を指す出力先と、プロジェクトの設定（`Cuno.toml`、`.cuno/config.toml`）がプロジェクトの外を指す出力先はエラー（終了コード 3）で、何も削除しない。

プロジェクトの外で実行した場合は、`cuno build` と同じエラー（終了コード 3）。

出力先があって、その直下に cuno の印（`.cuno-target`、[ビルドの仕様](build.md#出力先ディレクトリ)）がなければ、何も削除せずにエラー（終了コード 3）。プロファイルを指定したときも、確かめるのは出力先の直下の印。

```text
error: `<出力先>` was not made by cuno; not removing it
help: remove it yourself, or set target-dir to a directory cuno builds into
```

削除するディレクトリがなければ何もせず成功する。

削除に失敗した場合（ほかのプログラムが使っているファイルがある、など）はエラー（終了コード 3）。それまでに削除したものは戻らない。

終わりに、削除したファイルの数を示す（1 件なら `file`。`-q` では出さない）。

```text
     Removed 42 files
```

### `cuno fmt`

| オプション | 説明 |
|---|---|
| `--check` | 整形せず、未整形のファイルがあれば失敗する（CI 用） |

最後に、書き換えたファイルの数を示す（1 件なら `file`。`-q` では出さない）。

```text
   Formatted 3 files
```

`--check` は何も書かない。未整形のファイルごとに `error:` の行を出し、最後に `help:` の行を添えて終了コード 1。すべて整形済みなら何も出さず終了コード 0。

```text
error: `src/main.cpp` is not formatted
help: run cuno fmt to format them
```

- 理由: clang-format 自身のチェックは崩れた箇所ごとに数行を出し、1 行の崩れでも十数行になる。直し方は `cuno fmt` の一つなので、ファイル名で足りる。

整形できなかったファイルは次の形で示し、元のまま残す。ほかのファイルは整形し、`Formatted` の行も出して、終了コード 1。

```text
error: could not format `src/main.cpp`: <理由>
```

整形中に変更されたファイルと、clang-format が何も出力しなかった空でないファイルも、書き換えずにこの形で示す。

- 理由: ファイルは書き直さず、横に書いてから置き換える。途中で止まっても半端なファイルが残らず、整形の間に保存された変更も失わない。

`[fmt.clang-format]` を clang-format が受け付けない（知らないキーなど）ときは、整形を始める前にエラー（終了コード 3）。

### `cuno lint`

| オプション | 説明 |
|---|---|
| `--fix` | 自動修正できる指摘を修正する |

指摘は clang-tidy の表示（`ファイル:行:列: warning: ... [チェック名]` とコードの抜粋）のまま出す。ソースごとの clang-tidy は `-j` に従って並列に動かし、表示はソースごとにまとめて、混ざらないようにする。

clang-tidy の集計の行（`N warnings generated.` など）は出さない。同じヘッダの同じ指摘が複数のソースから出たときは 1 回だけ出す。パッケージの外のファイルの指摘は出さないが、コンパイルエラー（`clang-diagnostic-*` のエラー）はどのファイルのものでも出して数える（そのソースを解析できていないため）。

- 理由: 指摘の形を変えないことで、エディタや CI がそのまま読める。作り直すと、clang-tidy のバージョンで表示が変わったときに指摘を取りこぼすおそれがある。

解析の前に、最新でないルールとレシピのビルドを、ビルドと同じく実行する（[ビルドの仕様](build.md#カスタムルール)）。その表示は `cuno build` と同じで、何かを実行するパッケージごとに、最初の手順を始める前に `Compiling` の行を 1 行出し、そのパッケージの手順の出力（最新で実行しなかった手順が前に出した出力も）をその下に出す（[`cuno build` / `cuno check`](#cuno-build--cuno-check)）。何も実行しなければ行は出さない。`Finished` の行は出さない。

- 理由: 依存のルールが出した警告が、どのパッケージのものか読める。

解析するソースは、compile_commands.json にコマンドのあるもの（パッケージ本体、エントリファイル、`tests/` と `benches/` のソース）。`examples/` のように、cuno がビルドしないソースは解析しない。ヘッダは、それを読むソースを通して解析する。

同じファイルは 1 回だけ解析し、数える（2 つの `[[bin]]` が同じファイルを指す場合も）。解析と表示はパスの順（`cuno fmt` と同じく、Windows では大文字と小文字を区別しない）。

`--fix` は、ソースファイル自身への指摘だけを直す。ヘッダは書き換えず、ヘッダへの指摘も表示しない（`--fix` なしの `cuno lint` で確かめる）。

- 理由: clang-tidy の `--fix` は、表示を許したヘッダをすべて書き換える。パッケージのヘッダだけに絞る正規表現は、Windows の綴りの揺れ（大文字・小文字、区切り）で確実に作れず、`include-dirs` の第三者のヘッダを書き換えてしまう。

`--fix` のときは、ソースを 1 つずつ解析する。直した指摘は表示するが、警告にもエラーにも数えない。

- 理由: 並べて解析すると、同じファイルを 2 つの解析が同時に書き換えうる。

`--fix` は次のソースを直さず、警告を出す。

| 直さないソース | 警告 |
|---|---|
| ファイルへのシンボリックリンクのソース | ``warning: `src/x.cpp` is a link; cuno lint --fix leaves it`` |
| 修正がパッケージの外のファイル（`include-dirs` のヘッダの宣言など）に及ぶソース | ``warning: `src/main.cpp` is not fixed: a fix would change `C:\vend\v.h`, which is not the package's`` |
| 修正がパッケージの中のシンボリックリンク（シンボリックリンクになっているヘッダなど）に及ぶソース（シンボリックリンクの先はプロジェクトの外でありうるため） | ``warning: `src/main.cpp` is not fixed: a fix would change `C:\proj\include\v.h`, which is a link cuno does not write through`` |

- 理由: パッケージの外のファイルに及ぶ修正を許すと、`include-dirs` の第三者のヘッダを書き換えてしまう。

`--fix` で書き換えられなかったソース（読み取り専用など）は `error: could not lint` として示す。

有効なチェックが 1 つもない（`preset = "none"` で `warn` / `deny` も空）ときは、clang-tidy を動かさず、次の警告を出して終了コード 0。それでも、エディター用のファイル（`.clang-format`、`.clang-tidy`、compile_commands.json）は、チェックがあるときと同じように、選んだすべてのパッケージについて書く（[ビルドの仕様](build.md#出力)）。カスタムルールも、チェックがあるときと同じように動かす。そのため、コンパイラーを用意できないとき、ビルドが拒む設定のとき、ルールが失敗したときは、チェックがあるときと同じエラーになる。clang-tidy は探さない。compile_commands.json を書けないときは、それを読む clang-tidy を動かさないので、ビルドと同じく警告にとどめる。

```text
warning: no checks are enabled ([lint] preset = "none" and no warn / deny); nothing was analysed
```

`allow` / `warn` / `deny` に書いた名前を、使う clang-tidy が知らない（ワイルドカードなら、どのチェックにも当てはまらない）ときは、次の警告を出して解析は続ける。`clang-diagnostic-*`（コンパイラ自身の警告）は clang-tidy がチェックとして一覧に出さないので、この確かめの対象外。

```text
warning: `bugprone-typoo` in `lint.deny` names no check this clang-tidy has
```

- 理由: clang-tidy は知らない名前を黙って無視するので、綴りを誤った `deny` が何もしないことに気づけない。

clang-tidy は 1 ソースにつき 10 分で止め、そのソースを次の形で示す（終了コード 1）。clang-tidy が 0 以外で終わり、それを説明するエラーの指摘がないときも同じ形で示す。

```text
error: could not lint `src/x.cpp`: <理由>
```

最後に、解析したファイルの数と指摘の数を示す（`-q` では出さない）。

```text
      Linted 12 files: 3 warnings, 1 error
```

### `cuno build` / `cuno check`

`cuno build` は共通オプションのみ。`cuno check` は、確認する対象を選ぶ次のオプションも受け付ける。

| オプション | 説明 |
|---|---|
| （なし） | プログラムのソース（本体とエントリファイル）を確認する |
| `--tests` | テストのビルド（`CUNO_TEST` を定義した本体と `tests/` のソース。[テストの仕様](testing.md#実行)）だけを確認する |
| `--all-targets` | プログラムとテストの両方を確認する |

- 理由: 既定でテストのコードを確認しないのは、テストの確認には本体をもう一度（`CUNO_TEST` を定義して）確認する必要があり、日常の確認を遅くするため。

`--tests` と `--all-targets` を両方指定した場合は `--all-targets` と同じ。

テストのビルドの確認は、`cuno test` と同じ出力先（テストのビルドの場所）を使う。MSVC では `cuno test` と同じコンパイルを行うので、続く `cuno test` はリンクと実行だけを行う。

プロジェクトの外で実行した場合はエラー（終了コード 3）。設定にも誤りがあるとき（出力先の指定の誤り、読めない、または誤りのある利用者の `config.toml` など）も、プロジェクトがないことだけを示す。`cuno run`、`cuno test`、`cuno clean` も同じ。

```text
error: could not find Cuno.toml in <directory> or any parent directory
```

- 理由: プロジェクトの外では、これらのコマンドは何もできない。直すべきこと（プロジェクトの中で実行する）を 1 つだけ示す。

ビルドの前に、コンパイラの選択と標準ライブラリとの組み合わせを確かめる（[ツールチェーンの仕様](toolchain.md#コンパイラの最低バージョン)）。満たさなければ何もビルドせずにエラー（終了コード 3）。

表示は [出力](#出力) の形式による。

```text
   Compiling mylib v0.2.0 (path ../mylib)
   Compiling app v0.1.0 (msvc 19.52.37029)
     Running `cl.exe /nologo /utf-8 ... /c src\main.cpp /Fo...`
    Finished `dev` profile [unoptimized + debuginfo] in 1.24s
```

パッケージごとに、そのパッケージの最初の手順を始める前に `Compiling` の行を 1 行出す。行の順は各パッケージの最初の手順が始まった順。`-j 1` では手順をビルドの順に始めるので依存の行が先に出るが、並列では、依存を待たないプロジェクトのコンパイルが先に始まり、その行が先に出ることがある（リンクは依存を待つ）。

- プロジェクトのパッケージは、パッケージ名とバージョン、コンパイラとバージョン。
- 依存は、名前とバージョンと出どころ（`cuno tree` と同じ書き方。`(path ../mylib)` など）。
- 最新で何も実行しないパッケージの行は出さない。すべて最新で何も実行しないときは、`Finished` の行だけになる。

理由: どの依存がコンパイルされたか、失敗したときにどのパッケージの手順だったかが、エラーを読む前に分かる。

`-v` では、各手順（コンパイル、リンク）を始める前に、`Running` の行に実行するコマンドを示す。

終わりに `Finished` の行。角括弧の中は、`opt-level` が `0` なら `unoptimized`、それ以外は `optimized` で、`debug-info` が有効なら `+ debuginfo` を続ける。ワークスペースで一緒にビルドしたメンバーのあいだでこれが違うときは、角括弧を出さない（``Finished `dev` profile in 1.34s``）。

`-q` では、エラーと警告とコンパイラの出力だけを表示する。

コンパイルかリンクが失敗した場合、コンパイラの出力の後に `error: could not compile` の行（リンクなら `could not link`。どちらもパッケージ名を続ける）を出し、終了コード 1。最初の失敗の後は新しい手順を始めず、実行中の手順は終わるのを待ってその出力も表示する。

エラーの行の後には、失敗した手順ごとに、そのコマンドを ` --> ` に続けて 1 行ずつ、失敗した順に出す。形は `-v` の `Running` の行と同じで、次の 2 点だけが違う。エラーの一部なので `-q` でも出す。`cuno lint` がカスタムルールの失敗で止まるときも同じ。

- レスポンスファイル（[ビルドの仕様](build.md#レスポンスファイル)）は中身を展開せず、`@` に続けてそのパスを出す。ファイルは書いた場所に残るので、開けば全体を読める。
  - 理由: 大きなリンクでは中身が数十万文字の 1 行になり、リンカ自身の説明を画面やログの外へ押し出すため。
- 複数のコマンドを持つカスタムルールは、失敗したコマンドだけを出す。その前に成功したものと、その後に動かなかったものは出さない。

- 理由: どのフラグ、定義、インクルードディレクトリで失敗したかが分からないと、自分のコードの誤りか `Cuno.toml` から作られたものの誤りかを判断できない。`-v` でやり直すとすべての手順のコマンドに埋もれ、その時だけの状態（書き込み中のファイル、並列に動いた手順）で起きた失敗は再現しないこともある。

```text
error: could not compile `app`
 --> `cl.exe /c /nologo /utf-8 ... /TP src\main.cpp /Fo...`
```

並列に実行した手順の出力は、手順ごとにまとめて、その手順が終わったときに表示する（行が混ざらないように）。

`--target` はクロスコンパイルのための予約で、指定するとエラー（終了コード 3）。

```text
error: --target is not supported yet
```

`cuno check` は、ビルドと同じソースを構文・型チェックだけのフラグ（[ビルドの仕様](build.md#設定とフラグの対応)）で確認し、オブジェクトを作らずリンクもしない（MSVC と GCC は例外。下記）。表示は `Compiling` の代わりに `Checking` の行で、`Finished` の行は同じ。失敗したときはビルドのコンパイルの失敗と同じく `could not compile` の行（パッケージ名を続ける）と失敗したコマンドの行を出し、終了コード 1。

- ビルドと同じ仕組みで、変更のないソースは確認し直さない（[ビルドの仕様](build.md#変更の判定)）。
- MSVC と GCC では、`check` はビルドと同じコンパイルをリンクなしで行い、ビルドと同じオブジェクトを作る。続くビルドはリンクだけを行う。
  - 理由: `/Zs` はコード生成の段階で出る診断を、`-fsyntax-only` は最適化の段階で出る診断を出さず、`check` が成功してもビルドが失敗し得るため（[ビルドの仕様](build.md#常に付けるフラグ)）。

### `cuno doctor`

環境を診断し、問題ごとに対処法を表示する。

| オプション | 説明 |
|---|---|
| `--compiler <名前>` | 診断するコンパイラ。ビルド系コマンドの `--compiler` と同じ。指定しなければ、ビルド系コマンドと同じ選択の優先順位で選ばれるコンパイラを診断する（[ツールチェーンの仕様](toolchain.md#選択)） |

プロジェクトの外（`Cuno.toml` が見つからない場所）でも実行できる。その場合はプロジェクトの層がない優先順位で選ぶ（[ツールチェーンの仕様](toolchain.md#選択)）。

ワークスペースの中（ルートでもメンバーでも）では、ビルド系コマンドと同じく、メンバーごとにそのメンバーが選ぶコンパイラを選ぶ（[設定ファイルの仕様](manifest.md#共有するもの)）。診断するのは、メンバーの中ではそのメンバーが、ルートでは最初のメンバーが選ぶコンパイラ。`Selected` の理由は、そのメンバーの層を示す。

- 違うコンパイラを選ぶメンバーがあれば、ビルドのエラーと同じ文を問題として出し、診断は続ける。
- コンパイラを選べないメンバーがあれば、ビルドと同じ理由を問題として出す。
- 理由: ワークスペースのビルドは全メンバーを 1 つのコンパイラでビルドする。ルートの設定だけで選ぶと、ビルドが使わないコンパイラを診断して「問題なし」と答えてしまう。

設定ファイル（`Cuno.toml`、`.cuno/config.toml`、ユーザー単位の config）に誤りがあっても、知らないコンパイラの名前が選ばれていても、`doctor` は止まらずに問題として報告し（終了コード `1`）、ほかの項目の診断を続ける。

- 理由: `doctor` は環境や設定がおかしいときに実行するものなので、設定の誤りで止まると役に立たない。

設定ファイルを読めないときは、`--compiler`、`CUNO_COMPILER` と自動選択だけでコンパイラを選ぶ。自動選択になった場合は、設定で選んだコンパイラと取り違えないよう、`Selected` の理由に `automatic selection; the configuration could not be read` と書く。

| 判定 | 条件 | 終了コード |
|---|---|---|
| 問題あり | 選択されるコンパイラでビルドできない（見つからない、バージョン制約を満たさない、Visual Studio の環境を解決できない等） | `1` |
| 問題あり | clang-format / clang-tidy が見つからない | `1` |
| 問題あり | 選ばれた Clang / clang-tidy が、使用する MSVC 標準ライブラリに受け付けられない、またはその判定ができない（C++ のプロジェクトとプロジェクトの外。[ツールチェーンの仕様](toolchain.md#コンパイラの最低バージョン)） | `1` |
| 問題あり | 設定ファイルの誤り、知らないコンパイラの選択 | `1` |
| 問題あり | ワークスペースのメンバーが違うコンパイラを選ぶ、またはコンパイラを選べないメンバーがある | `1` |
| 問題あり | `[toolchain.paths]` に書いたツールが使えない（選ばれていないコンパイラでも。[ツールチェーンの仕様](toolchain.md#llvmclang--clang-cl--clang-format--clang-tidy)） | `1` |
| 情報 | 使用しないコンパイラが見つからない（例: MSVC を使う環境で Clang がない） | 影響しない |

問題がなければ終了コード `0`。

#### `cuno doctor` の出力

他のコマンドの状態行（[出力](#出力)）と同じ形で、1 項目を 1 行にする。すべて標準エラーに出す（標準出力は、プログラムが読む形式の出力を足すときのために空けておく）。

```text
    Selected clang-cl 22.1.8 (--compiler)
             C:\Program Files\LLVM\bin\clang-cl.exe
       Using MSVC 19.52.37029 (C:\Program Files\Microsoft Visual Studio\18\Community)
       Using Windows SDK 10.0.28000.0
    Accepted by the MSVC standard library
       Found clang-format 22.1.8
       Found clang-tidy 22.1.8
        Info msvc 19.52.37029 (not selected)
        Info clang 22.1.8 (not selected)
    Finished no problems found
```

- `Selected`: 選ばれたコンパイラ、そのバージョン、選ばれた理由（`--compiler`、`CUNO_COMPILER`、設定ファイルのどれか、または `automatic selection`）。次の行に実行ファイルの場所。
- `Using`: 使う MSVC のツールセット（cl のバージョンと Visual Studio の場所。MSVC を選んだときは `Selected` の行が兼ねる）と Windows SDK。Linux で `[build] linker` に `"mold"` か `"lld"` を選んだときは、そのリンカ（`dev` プロファイルで決まる値。`Using linker mold 2.30.0 (/usr/bin/ld.mold)`。場所は、ビルドと同じ順で探して見つけたもの。[ビルドの仕様](build.md#linux-のリンカ)）。見つからなければ、ビルドと同じエラーを問題として出す。
- `Accepted`: Clang を選んだとき、MSVC 標準ライブラリがそれを受け付けたこと（[ツールチェーンの仕様](toolchain.md#コンパイラの最低バージョン)）。
- `Found`: clang-format と clang-tidy。
- `Info`: 選ぼうとしたもの以外のコンパイラ。そのコンパイラを選んだら使われるもののバージョン、見つからなければ `not found`、見つかったが使えなければ `not usable` とその理由（cuno の最低バージョンを満たさない、など）。
  - 判定は選択と同じで、`[toolchain.version]` だけは当てない。
    - 理由: 実際に使うコンパイラにだけ当てるため。
  - 終了コードに影響しない。ただし `[toolchain.paths]` に書いたものが使えない場合は、`Info` の代わりに問題として出す。
    - 理由: そのコンパイラに切り替えたときに初めて分かるのを防ぐため。

Linux では MSVC のツールセットも Windows SDK も使わないので、`Using` の行はリンカを選んだときの 1 行だけで、`Accepted` の行は出ない。`Info` の行は gcc と clang だけ（msvc と clang-cl は Linux で使えない。[ツールチェーンの仕様](toolchain.md#linux)）。

```text
    Selected gcc 13.3.0 (automatic selection)
             /usr/bin/gcc
       Found clang-format 18.1.3
       Found clang-tidy 18.1.3
        Info clang 18.1.3 (not selected)
    Finished no problems found
```

問題は、見つかった場所で `error:` と `help:` の行として出し、診断は続ける。設定ファイルの警告は `warning:` として最初に出す。

`-q` では、設定ファイルの警告と問題（`error:` と `help:`）だけを表示する。問題がなければ何も表示しない（終了コードで分かる）。

最後の行は `Finished no problems found`、問題があれば `Finished <数> problems found`（1 件なら `problem`）。

### `cuno toolchain list`

cuno が検出したコンパイラと、clang-format / clang-tidy を一覧にする。

プロジェクトの外でも実行できる。どのコンパイラが選ばれるかは、ビルド系コマンドと同じ選択の優先順位で決める（[ツールチェーンの仕様](toolchain.md#選択)）。

種類ごとに 1 行（`msvc`、`clang`、`clang-cl`、`gcc`、`apple-clang`、`clang-format`、`clang-tidy` の順）。その種類を選んだときに使われるもの（`[toolchain.paths]` に書いたものがあればそれ、なければ使える中で最新のもの）のバージョンと場所を出す。

- 選ばれるコンパイラの行は、選択と同じ判定（cuno の最低バージョンと `[toolchain.version]`）で選んだものを出し、末尾に `(selected: <理由>)` を付ける。理由は `cuno doctor` の `Selected` の行と同じ（`CUNO_COMPILER`、設定ファイルのどれか、または `automatic selection`。このコマンドに `--compiler` はない）。
- ワークスペースの中では、`cuno doctor` と同じく、メンバーごとにそのメンバーが選ぶコンパイラを選ぶ。全メンバーが同じコンパイラを選べば、その行に付ける。違うコンパイラを選ぶメンバー、またはコンパイラを選べないメンバーがあれば、どの行にも付けず、ビルドのエラーと同じ文を警告する（一覧は出し、終了コードは `0`）。
  - 理由: その場所のビルドは失敗するので、選ばれるコンパイラはない。`cuno metadata` が `compiler` を `null` にして同じ文を警告するのと揃える。
  - メンバーは `Cuno.toml` だけを読み、依存は解決しない。`cuno toolchain default` も同じ。
    - 理由: メンバーが選ぶコンパイラは、そのメンバーの設定だけで決まる。依存をまだ取得していないプロジェクトでも一覧を出せるように。
- ほかの行の判定は `cuno doctor` の `Info` の行と同じで、`[toolchain.version]` は当てない。
  - 理由: 実際に使うコンパイラにだけ当てるため。
- 見つからなければ `not found`、見つかったが使えなければ `not usable: <理由>`。`[toolchain.paths]` に書いたものが使えない場合も `not usable: <理由>` とする（問題として報告するのは `cuno doctor`）。
- 選ばれるはずのコンパイラが選べない場合（見つからない、バージョンが条件に合わない）は、その行に理由を出し、末尾に `(would be selected: <理由>)` を付ける。
- Linux では、`msvc` と `clang-cl` の行も出し、``not usable: `msvc` is not available on Linux`` のように使えない理由を出す（[ツールチェーンの仕様](toolchain.md#linux)）。

名前とバージョンは、最も長いものに揃えて空白で区切る。

```text
msvc          19.52.37029  C:\Program Files\Microsoft Visual Studio\18\Community\VC\Tools\MSVC\14.52.37025\bin\Hostx64\x64\cl.exe  (selected: automatic selection)
clang         22.1.8       C:\Program Files\LLVM\bin\clang.exe
clang-cl      22.1.8       C:\Program Files\LLVM\bin\clang-cl.exe
gcc           not found
clang-format  22.1.8       C:\Program Files\LLVM\bin\clang-format.exe
clang-tidy    22.1.8       C:\Program Files\LLVM\bin\clang-tidy.exe
```

一覧は標準出力に出す（このコマンドの結果のため。`-q` でも消えない）。設定ファイルの警告などは、ほかのコマンドと同じく標準エラーに出す。

- 理由: `cuno toolchain list > toolchains.txt` や、ほかのコマンドへのパイプで扱えるように。プログラムが読む形式が要るときは、別のオプション（`--format json` など）として足す。

終了コードは、一覧を出せれば `0`（何が見つからなくても）。設定ファイルを読めないときは、ほかのコマンドと同じくエラー（終了コード 3）。

### `cuno toolchain default <コンパイラ>`

既定のコンパイラを、ユーザー単位の `<管理ディレクトリ>/config.toml` の `[toolchain] compiler` に書く（[設定ファイルの仕様](manifest.md#cunoconfigtoml)）。そのユーザーの、ほかの層がコンパイラを選んでいないすべてのビルドに効く。

書き換えるのは `[toolchain] compiler` だけ。ファイルのほかのキー、コメント、並びはそのまま残す。ファイルや管理ディレクトリがなければ作る。

`<コンパイラ>` は `--compiler` と同じ名前。知らない名前は、`--compiler` に指定したときと同じエラー（終了コード 3）で、何も書かない。

設定ファイルを読めないとき、`[toolchain]` が表でないときは、エラー（終了コード 3）で、何も書かない。

書き換える設定ファイルが読み取り専用なら、`cuno add` の `Cuno.toml` と同じく、何も書かずにエラー（終了コード 3）。書き換えるときは、元のファイルの権限を引き継ぐ。

書いたら、状態行 `Updated` で、書いたキーとファイルを示す（標準エラー）。

```text
     Updated [toolchain] compiler = "gcc" in C:\Users\me\.cuno\config.toml
```

次の場合は、書いたうえで警告する（終了コード `0`）。

- 実行した場所では、より優先される層（`--compiler`、`CUNO_COMPILER`、プロジェクトの `.cuno/config.toml`・`Cuno.toml`）が別のコンパイラを選んでいる。ワークスペースの中では、メンバーごとに確かめ、最初に当てはまるメンバーについて警告する。

  ```text
  warning: gcc is the default, but here [toolchain] compiler in Cuno.toml selects clang
  ```

- そのコンパイラが、このマシンで見つからない、または使えない: `warning:` に、ビルドしたときと同じ理由を書き、`help:` に入れ方を書く。

理由: 既定はそのユーザーのすべてのビルドに効く設定で、これから入れるコンパイラを先に選んでおく使い方もあるため、書くこと自体は止めない。ただ、次のビルドが選ぶものと違うことには、書いた時点で気づけるようにする。

### `cuno self update`

cuno を最新のリリースに更新する。

プロジェクトの外でも実行できる。確認はしない（同じ手順で入れ直せば戻せるため）。

Linux では、この節の `cuno.exe` を `cuno`、zip を `cuno-<バージョン>-x86_64-unknown-linux-musl.tar.gz` と読む（[配布の仕様](distribution.md#配布形態)）。

入れ方（[配布の仕様](distribution.md#自己更新)）ごとに次のようにする。

- cuno 自身のインストーラで入れたもの: 最新のバージョンを調べ、実行中の cuno より新しければ、zip と `.sha256` をダウンロードして照合し、`cuno.exe` を置き換える。
- `cargo install` で入れたもの: 何もせず、次のエラー（終了コード 3）。

  ```text
  error: cuno was installed by cargo install, so cargo updates it
  help: run cargo install --locked cuno
  ```

- それ以外: 何もせず、次のエラー（終了コード 3）。`<exe>` は実行中の `cuno.exe` の場所。

  ```text
  error: <exe> was not installed by cuno's installer, so cuno cannot update it
  help: install cuno with: powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
  ```

  Linux・macOS では、`help:` にシェルのワンライナー（[配布の仕様](distribution.md#シェルのワンライナーlinuxmacos)）を示す。

  ```text
  help: install cuno with: curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
  ```

理由: 終了コード 0 にすると、更新を任せたスクリプトが、更新されたと受け取る。

最新のバージョンは、`https://github.com/itsakeyfut/cuno/releases/latest` の転送先（`…/releases/tag/v<version>`）から知り、`x.y.z` として実行中のバージョンと比べる。`x.y.z` の形でなければエラー（終了コード 3）。

実行中の cuno が候補版（`x.y.z-rc.n`、[配布の仕様](distribution.md#リリースの流れ)）なら、`x.y.z` 以上の正式版を新しいバージョンとする。表示するバージョンは、候補版なら `-rc.n` まで含める。

```text
   Unchanged cuno 0.3.0-rc.1 is newer than the latest release, 0.2.0
```

実行中のバージョンと同じか、実行中の方が新しければ（リリース前のビルドなど）、何もしない（終了コード 0）。古いバージョンに戻すことはしない。表示は、同じなら 1 行目、新しければ 2 行目。

```text
   Unchanged cuno 0.2.0 is the latest release
   Unchanged cuno 0.3.0 is newer than the latest release, 0.2.0
```

置き換え: 新しい `cuno.exe` を `bin\cuno.exe.new` に書いてから、`bin\cuno.exe` を `bin\cuno.exe.old` に名前を変えて退け（実行中のファイルは消せないが、名前は変えられる）、`cuno.exe.new` を `cuno.exe` に名前を変える。

最後の名前の変更ができなければ `cuno.exe.old` を元の名前に戻し、それもできなければ、エラーに元の cuno が `cuno.exe.old` にあることを書く。`cuno.exe.old` は、次の `cuno self update` と `cuno self uninstall` が消す。

- 理由: 途中で止まっても、`cuno.exe` がなくなる、または書きかけになる間を、名前の変更 2 回の間だけにする。

表示（標準エラー）:

```text
 Downloading cuno 0.2.0
     Updated cuno 0.1.0 -> 0.2.0
```

次の場合はエラー（終了コード 3）で、`cuno.exe` を置き換えない。

- `curl` を起動できない、ダウンロードに失敗した（[配布の仕様](distribution.md#ダウンロード)）。
- SHA-256 が合わない。`<zip>` は zip の名前。

  ```text
  error: <zip> does not match its checksum
  ```

- zip に `cuno.exe` がない、取り出せない、置き換えられない: 理由と場所を示す。

### `cuno self uninstall`

cuno の管理ディレクトリを消し、cuno 自身のインストーラで入れた cuno なら、その `cuno.exe` と `PATH` の項目も消す。

| オプション | 内容 |
|---|---|
| `-y` / `--yes` | 確認せずに消す |

消すもの: 管理ディレクトリ全体（`config.toml`、展開した同梱ヘッダ、自動インストールしたコンパイラなど）と、cuno 自身のインストーラで入れた場合は、ユーザーの `PATH` の `<管理ディレクトリ>\bin`。プロジェクトの中のもの（`.cuno/`、`target/`）と、ほかの場所のものには触れない。

管理ディレクトリが、ドライブか共有（`\\server\share`）のルートか、利用者のホームディレクトリ（`USERPROFILE`、`HOME`）か、それらを含むディレクトリなら（`\\?\` を付けた書き方でも同じ）、何も消さずにエラー（終了コード 3）。`<home>` は管理ディレクトリ。

```text
error: refusing to remove <home>: it is not a directory of cuno's own
```

- 理由: `CUNO_HOME` を誤って設定していると、利用者のファイルをまとめて消してしまう。

管理ディレクトリか `<管理ディレクトリ>\bin` がリンク（ジャンクション、シンボリックリンク）なら、何も消さずにエラー（終了コード 3）。管理ディレクトリの中にあるリンクは、リンクそのものだけを消し、リンク先は辿らない。

```text
error: refusing to remove <path>: it is a link; remove it and what it leads to by hand
```

- 理由: シンボリックリンクを辿ると、管理ディレクトリの外のファイルを消してしまう。

消す前に、消すものを 1 行ずつ示して `Continue? [y/N]` と聞く（標準エラー）。`y` か `yes`（大文字・小文字を問わない）なら続け、それ以外は何も消さずに終わる（終了コード 0）。

- `-y` があれば聞かない。
- `-y` がなく、標準入力が端末でなければ、何も消さずにエラー（終了コード 2）。

  ```text
  error: cuno self uninstall asks before deleting, and standard input is not a terminal
  help: pass -y to remove without asking
  ```

理由: 待っても応答が来ない入力で止まらないように。

入れ方ごとに次のようにする。

- cuno 自身のインストーラで入れたもの: `PATH` から除き、管理ディレクトリを消す。実行中の `cuno.exe` 自身は消せないので、それ以外を消したうえで、cuno の終了を待って `cuno.exe` と残ったディレクトリを消す PowerShell のプロセスを起動して終わる。
- `cargo install` で入れたもの: 管理ディレクトリだけを消し、次の行を示す（終了コード 0）。

  ```text
  help: cuno itself was installed by cargo install; run cargo uninstall cuno to remove it
  ```

- それ以外: 管理ディレクトリだけを消し、次の行を示す（終了コード 0）。

  ```text
  help: cuno itself is at <exe>; remove it yourself
  ```

管理ディレクトリがなければ、次の行を示す（終了コード 0）。

```text
warning: nothing to remove: <home> does not exist
```

表示（標準エラー）:

```text
This removes:
  C:\Users\me\.cuno
  C:\Users\me\.cuno\bin from PATH
Continue? [y/N] y
     Removed C:\Users\me\.cuno\bin from PATH
     Removed C:\Users\me\.cuno
```

消せないもの（`cuno.exe` 以外）があれば、エラー（終了コード 3）で、その場所と理由を示す。

Linux では、`PATH` の代わりに、`install.sh` が足した行を消す。入れ方にかかわらず、管理ディレクトリを消すときはこの行も消す（`cargo install` で入れた cuno から実行した場合を含む）。`~/.profile`・`~/.bashrc`・`~/.zshenv` のうちあるものから、`. "<管理ディレクトリ>/env"` と完全に一致する行をすべて消し、ほかの行には触れない。実行中の `cuno` は消せるので、管理ディレクトリはそのまま消し、終了を待つプロセスは起動しない。

```text
This removes:
  /home/me/.cuno
  the line that reads /home/me/.cuno/env from /home/me/.bashrc
Continue? [y/N] y
     Removed the line that reads /home/me/.cuno/env from /home/me/.bashrc
     Removed /home/me/.cuno
```

- 理由: 利用者が書き足した行や、似た別の行を消さないよう、インストーラが書いたとおりの行だけを消す。
- 理由: 行は管理ディレクトリの `env` を読むだけで、管理ディレクトリがなくなれば意味を持たない。残すと、dash などはシェルを開くたびにエラーで止まる。

### `cuno add`

依存を `Cuno.toml` の `[dependencies]` に足し、取得して `Cuno.lock` に記録する（[依存ライブラリの仕様](dependencies.md#cuno-形式のパッケージを-git--url--パスから使う)）。

| オプション | 説明 |
|---|---|
| `--git <URL>` | Git リポジトリから |
| `--tag <tag>` / `--rev <コミット>` / `--branch <ブランチ>` | `--git` で取り出すもの。どれか 1 つ。なければ既定のブランチ |
| `--url <URL>` | 圧縮ファイル（.zip / .tar.gz）から |
| `--path <パス>` | ローカルのパッケージから |
| `--version <条件>` | 取得したパッケージのバージョンが満たすべき条件を書き添える |
| `--offline` | 上の共通オプションと同じ（`--locked` は受け付けない。`add` は必ず `Cuno.lock` を書き換えるため） |

`--git`・`--url`・`--path` のどれか 1 つが要る。なければ、または 2 つ以上なら、使い方の誤り（終了コード 2）。`--tag`・`--rev`・`--branch` を 2 つ以上付けた場合や、`--git` なしで付けた場合も同じ。どれもないときのエラーは次のとおり。

```text
error: give one of --git, --url and --path
```

名前は、取得したパッケージの `[package] name`。キーはその名前で、`[dependencies]` の最後にインラインテーブルとして書く。`[dependencies]` がなければ作る。

`--path` の相対パスはカレントディレクトリから解決し、`Cuno.toml` のディレクトリからの相対パスを `/` で区切って書く。

各値は、`Cuno.toml` に書いた依存と同じ検査（[依存ライブラリの仕様](dependencies.md) の値の決まり、`url` の形、`version` の書き方）を、何かを取得する前に受ける。引っかかればエラー（終了コード 3）で、何も取得せず、何も書かない。

終了コードは、同じ値を `Cuno.toml` に書いたときと同じにする（`--compiler` に知らない名前を渡したときと同じく、値の誤りで、オプションの使い方の誤りではない）。エラーは、まだ `Cuno.toml` にないキーではなく、打ったオプションの名前を示す。理由の部分は `Cuno.toml` のエラーと同じ。

```text
error: --tag is "a..b", which git cannot take as a reference name
error: --url is "<値>", which is not an https:// or file:// URL
error: --version "<値>" is not a version requirement: <理由>
```

`--path` がドライブに依存する形（`/x`、`C:x`）なら、`cuno new` と同じエラー。

```text
error: the path is `<パス>`, which depends on the current drive
```

名前だけの `cuno add <名前>`（`<名前>@<条件>` も書ける）は、レシピインデックスから足す（[依存ライブラリの仕様](dependencies.md#レシピで既存ライブラリを使う)）。条件がなければ最も新しいバージョン（プレリリースは除く。`@` で指定すれば使える）を `<名前> = "<バージョン>"` として書き（Cargo と同じく、そのバージョン以上で互換なバージョンを意味する）、`@<条件>` があればその条件を書く。最も新しいバージョンは、`[upstream]` のレシピなら上流のタグから（そのときに問い合わせる。`verified` があれば、それと同じメジャーバージョンの中から）、`[[version]]` のレシピならレシピに並べたバージョンから選ぶ。条件を満たすバージョンが上流になければエラー（終了コード 3）。

インデックスにない名前や、条件を満たすバージョンがないときは、`Cuno.toml` に書いたときと同じエラー（終了コード 3）で、何も書かない。表示は次の行。

```text
      Adding <名前> v<バージョン> (index)
```

- 名前と `--git`・`--url`・`--path` を一緒に付けるのは使い方の誤り（終了コード 2）。
  - 理由: 名前は取得したものから決まるため。
- 名前と `--version` も使い方の誤り（条件は `@` で書く）。

名前を知るために、まず取得元を取得する。そのときの取得の表示は、名前がまだないので取得元だけ。解決では、取得したものをそのまま使い、取得し直さない。

```text
    Fetching <取得元>
```

すでに同じ名前の依存があれば、その書き方（インラインテーブル、`[dependencies.<名前>]` の表など）のまま、取得元のキー（`git`・`tag`・`rev`・`branch`・`url`・`path`）だけを置き換え、ほかのキー（`version` など）は残す。`version` は `--version` を付けたときだけ置き換える。

ただし名前で足すとき（`cuno add <名前>`）は、そのバージョンや条件を決めるのが目的なので `version` も置き換え、文字列で書かれた項目（`<名前> = "1.0"`）は、その値だけを置き換えてコメントや空白を残す。

`Cuno.toml` が読み取り専用なら、何も書かずにエラー（終了コード 3）。どの OS でも同じ。書き換えるときは、元のファイルの権限を引き継ぐ。

```text
error: cannot write <ファイル>: it is read-only
help: make it writable to let cuno change it
```

- 理由: 読み取り専用は、利用者が変えさせないために付けたもの。新しいファイルを書いて名前を変える置き換えは、Linux では読み取り専用でも通ってしまい、属性も消える。

同じ名前の依存があれば次の行を表示する。

```text
    Replacing <名前> in Cuno.toml
```

なければ次の行を表示する。`<取得元>` は `cuno tree` と同じ書き方。

```text
      Adding <名前> v<バージョン> (<取得元>)
```

続けて `Cuno.lock` の表示（[依存ライブラリの仕様](dependencies.md#いつ取得し何を使うか)）。

`Cuno.toml` のほかのキー、コメント、並びはそのまま残す。改行コードは元のファイルで多いほう（`\r\n` か `\n`）にし、BOM も元のとおりにする。`dependencies = { … }` のインラインテーブルで書かれていても、同じように加え、置き換える（`remove` も同じように消す）。

取得や解決に失敗したら、`Cuno.toml` も `Cuno.lock` も書き換えない。`Cuno.toml` を先に書き、書けたときだけ `Cuno.lock` を書く（`Cuno.toml` が書けなければ、どちらも元のまま）。解決のエラーは、まだ書いていない `Cuno.toml` の行を示さない。

### `cuno remove <名前>...`

`[dependencies]` から各 `<名前>` を消し、`Cuno.lock` を合わせる。`Cuno.toml` と `Cuno.lock` の書き方は `add` と同じ。名前ごとに（同じ名前は 1 度だけ）次の行を表示する。

```text
    Removing <名前> from Cuno.toml
```

名前のどれか 1 つでも依存になければエラー（終了コード 3）で、どれも消さない。

```text
error: `<名前>` is not a dependency in <ファイル>
help: cuno tree shows the dependencies
```

`--locked` は受け付けない（`add` と同じ理由）。

消す依存の直前の行にあるコメントは消さず、次の依存の前に残す。

取得や解決に失敗したら、`Cuno.toml` も `Cuno.lock` も書き換えない。

### `cuno update [名前]`

名前がなければすべての依存を、あれば `<名前>` と、`Cuno.lock` の記録でそこからたどれるすべてのパッケージ（ほかの依存と共有しているものも）を、記録を使わずに取得し直して解決し、`Cuno.lock` を書き換える。たどれる範囲は解決を始める前に決め、依存をたどる順によらない。tag やブランチの今のコミット、URL の今の中身を記録する。

変わった依存ごとに次の行を表示する。記録は、Git はコミットの先頭 12 桁、URL は SHA-256 の先頭 16 桁。

```text
    Updating <名前> <前の記録> -> <新しい記録>
```

何も変わらなければ何も表示しない（取得の表示は出る）。`Updating` は、示す記録が変わったときだけ表示する（`x -> x` にはならない）。記録のほかの部分だけが変わったパッケージと、新しく加わったパッケージは `Locking`、なくなったパッケージは `Removing` で表示する（[依存ライブラリの仕様](dependencies.md#いつ取得し何を使うか)）。

`<名前>` が、ルートの `Cuno.toml` に書かれた依存でなければエラー（終了コード 3）。依存の依存は、それを書いた依存と一緒に更新される。`path` の依存は取得しないが、バージョンが変わっていれば記録を書き換える（`Updating` の行に前と新しいバージョン）。

`--offline`・`--locked` と一緒には使えない（取得し直し、書き換えるため）。使い方の誤り（終了コード 2）。

### `cuno tree`

依存グラフを、ルートから字下げして表示する（標準出力）。子は名前の順。同じパッケージが 2 回目に出るときは `(*)` を付けて、その先を省く。

```text
app v0.1.0
├── fmt v1.2.0 (git https://github.com/example/fmt.git#4b825dc642cb)
└── mylib v1.0.0 (url https://example.com/mylib-1.0.zip)
    └── fmt v1.2.0 (*)
```

取得元は `git <URL>#<コミットの先頭 12 桁>`、`url <URL>`、`path <パス>`。取得元の中にあるパッケージは、その後に `:<取得元の中のパス>` を続ける（同じリポジトリの 2 つのパッケージを見分けるため）。

ライセンスが書かれていれば、行の末尾にその SPDX の式を示す（[依存ライブラリの仕様](dependencies.md#リンク方式)）。

取得や `Cuno.lock` の表示（状態の行）は標準エラーに出す。

### `cuno vendor`

依存を取得し、ソースを `vendor/` にコピーし、`.cuno/config.toml` に `[vendor] dir = "vendor"` を書く（なければ作る。ほかの行とコメントは残す）。何をコピーし、どう使うかは [依存ライブラリの仕様](dependencies.md#vendor依存をリポジトリに置く)。

コピーするたびに次の行を表示する。コピーするものがなければ何も表示しない。

```text
   Vendoring <名前> v<バージョン> (<取得元>)
```

`Cuno.lock` がなければ書く。`--offline` と `--locked` はビルドと同じ。

終了コードは、成功で 0、書き換えられた依存があるなど、コピーできなければ 3。

### `cuno fetch`

すべての依存を取得し、`Cuno.lock` を書く。ビルドはしない。オフラインで作業する前に使う。

ビルドと同じ確かめ（名前、`version`、`[lib]`、衝突）を行う。表示は取得と `Cuno.lock` の状態の行だけで、取得するものがなければ何も表示しない。

### `cuno metadata`

プロジェクト（ワークスペースならその全体）の情報を JSON で標準出力に出す。IDE・エディタの拡張・外部のツールが、`Cuno.toml` を自分で読まずにプロジェクトの形を知るためのもの。依存のグラフは `cuno tree` と同じに解決する（取得が要れば取得し、`--offline` と `--locked` はビルドと同じ）。ビルドはしない。

```json
{
  "version": 1,
  "workspace_root": null,
  "target_directory": "C:/work/app/target",
  "compiler": { "name": "msvc", "version": "19.52.37029" },
  "packages": [
    {
      "name": "app",
      "version": "0.1.0",
      "root": "C:/work/app",
      "manifest_path": "C:/work/app/Cuno.toml",
      "source": "root",
      "targets": [
        { "kind": "bin", "name": "app", "src": "C:/work/app/src/main.cpp",
          "outputs": { "dev": "C:/work/app/target/debug/app.exe", "release": "C:/work/app/target/release/app.exe" } }
      ],
      "dependencies": [ { "name": "glm", "version": "1.0.3", "source": "index" } ]
    }
  ]
}
```

- `version` は形式のバージョンで、今は `1`。欄を足すだけならバージョンは変えず、欄の意味を変えるか除くときに上げる。
  - 理由: 読む側が、知らない形を誤って読まずに断れるようにする。
- パスはすべて絶対パスで、区切りは `/`。
- `workspace_root` は、ワークスペースならそのルート、そうでなければ `null`。`packages` には、ワークスペースのメンバー（`-p` で絞れる）と、すべての依存を、依存の依存から順に並べる。
- `source` は、ルートかメンバーなら `root`、依存なら `cuno tree` と同じ取得元（`index`・`path <パス>` など）。
- `targets` の `kind` は `bin`（実行ファイル）・`lib`（ライブラリ。`outputs` はライブラリのファイル）・`test`（`tests/` の統合テスト）。依存の `targets` は `lib` だけ（ワークスペースのほかのメンバーが依存であるときも）。
  - ライブラリの `outputs` が空になるのは、ヘッダだけのもの、CMake がビルドするレシピのもの（ファイルの名前はレシピの `links` が決め、cuno は指定しない）、インストール済みのもの（`system = true`。cuno が書かない）、コンパイラが選べないとき（ファイルの名前はコンパイラの種類で決まる）。
- `cuno build` がソースを理由にエラーにするメンバー（実行ファイルもライブラリもない作りかけのパッケージ、cuno が使う名前の実行ファイルなど）は、`targets` を空にし、`cuno build` と同じ理由を警告して続ける。ソースの判定はビルドと同じで、カスタムルールが作るソースも数える。ただし、ルールを計画できないとき（依存のルールが許されていない、ルールの入力が見つからないなど）は、ルールが作るソースを数えずに判定する（ビルドはエラーにする）。
  - ルールのプログラムは探さない。
    - 理由: ルールが作るファイルはプログラムの場所に依らない。ビルドはコンパイラの環境（Windows では Visual Studio の環境）でプログラムを探すので、それを用意しないこのコマンドが探すと、ビルドが見つけるプログラム（`rc` など）を見つけられない。
  - 理由: エディタは端末と違う環境（`PATH` など）で cuno を呼ぶことがある。ソースと関係のない理由で、パッケージの形（デバッグする実行ファイルなど）を失わないようにする。
  - 理由: エディタは、作りかけのときこそプロジェクトの形を知りたい。ワークスペースの 1 つのメンバーのために、全体が読めなくならないようにする。
- `outputs` は `dev` と `release` それぞれの出力のパス（独自プロファイルのものは含めない。`cuno build` が書く場所。[プロジェクト構成の仕様](project-layout.md)）。
- `compiler` は、ビルドが選ぶコンパイラ。ただし、プロジェクトに置かれた層の `[toolchain.paths]` は使わない（[設定ファイルの仕様](manifest.md#プロジェクトの設定と信用)）。選べないとき（見つからない、条件に合わない、ワークスペースのメンバーが違うものを選ぶ）は `null` で、エラーにしない。メンバーが違うものを選ぶときは、`cuno build` のエラーと同じ文を警告する。
  - 理由: コンパイラのない環境でも、エディタがプロジェクトの形を知れるようにする。

終了コードは、成功で 0、`Cuno.toml` が読めない・依存を解決できない・標準出力に書けないなどで 3。読む側が先に閉じた（`| head` など）ときは 0。

### `cuno ide vs`

Visual Studio のソリューション `<名前>.sln` をプロジェクト（ワークスペースならそのルート）の直下に、プロジェクトごとの `<名前>.vcxproj` を出力先の `ide/vs/` に書く。

- 理由: 利用者が開くのはソリューションだけで、リポジトリを開いたときに直下で見つかる。`.vcxproj` は開くものではないので、出力先に置き、リポジトリを汚さない。
- `.sln` は、そのマシンの cuno の絶対パスを書いた `.vcxproj` を指すので、コミットするものではない。`cuno new` と `cuno init` の `.gitignore` に `/*.sln` を書く。プロジェクトの直下に `.gitignore` があり、`/*.sln` か `*.sln`、`/<名前>.sln`、`<名前>.sln` のどの行もなければ、次の警告を出す。

  ```text
  warning: <名前>.sln is not in .gitignore, though it names this machine's cuno
  help: add /*.sln to .gitignore
  ```

ソリューションの名前は、パッケージならパッケージ名、ワークスペースならルートのディレクトリの名前（ワークスペースには名前がないため）。ワークスペースなら、すべてのメンバーを 1 つのソリューションに入れる。メンバーのないワークスペースは、`cuno build` と同じエラー。書いたら次の行を表示する。

```text
   Generated <名前>.sln
```

- 各プロジェクトは、Visual Studio の Makefile プロジェクト（ビルドを外のコマンドに任せる形）。構成は `Debug` と `Release` の 2 つで、それぞれ cuno の `dev` と `release` のプロファイル。
  - ビルドは `cuno build`（`Release` では `--release`）、リビルドも同じ（cuno は何が古いかを自分で判定する）。VS のクリーンは何もしない（`cuno clean` は、VS が開いているプロジェクトのファイルのある出力先ごと消すため）。
  - cuno は、ソリューションを書いた cuno の実行ファイルの絶対パスで呼ぶ。作業ディレクトリはパッケージのルート。
  - 理由: ビルドのフラグを決めるのは cuno だけにし、`Cuno.toml` と違う設定でビルドされることをなくす。`.vcxproj` は出力先にあってコミットされず、そのマシンのパスを書ける。
- プロジェクトの名前は実行ファイルの名前（実行ファイルのないパッケージはパッケージ名）。ほかのプロジェクトと同じ名前になるとき（大文字と小文字の違いだけを含む。Windows では同じファイルのため）は `<パッケージ>-<実行ファイル>` にし、それもぶつかれば末尾に `-2`、`-3` … を付ける。
- 実行ファイルを持つパッケージは、その実行ファイルごとに 1 つのプロジェクトで、デバッガはそのプロファイルの実行ファイルを、パッケージのルートを作業ディレクトリにして起動する（F5）。実行ファイルを持たないパッケージ（ライブラリだけ）は、ビルドだけのプロジェクトを 1 つ持つ。
- IntelliSense のために、各プロジェクトに、そのパッケージの MSVC でのコンパイルと同じインクルードパス（カスタムルールが作るファイルのディレクトリを含む）・定義・規格を書く。`[build.msvc]` の `flags` に書いたフラグは、そのまま追加のオプション（`AdditionalOptions`）に書く（IntelliSense はそこの `/D` や `/I` も読む）。`compile_commands.json` と同じ設定から作る。ただし、ルールを計画できないパッケージ（依存のルールが許されていない、ルールの入力が見つからないなど）は、ルールが書き込むディレクトリを含めずに書き、その理由を警告する（`cuno metadata` と同じく、ソースと関係のない理由でソリューションを失わないため）。ルールのプログラムは、`cuno metadata` と同じく探さない。ソースとヘッダはプロジェクトのファイルとして並べる。並べるのは `cuno fmt` が扱うパッケージのコードのファイル（[プロジェクト構成の仕様](project-layout.md#パッケージのコードの置き場)）で、読まないもの（ディレクトリへのシンボリックリンク、別のパッケージ）は `cuno fmt` と同じく警告する。
- 書くのは cuno が生成したものだけ（先頭に cuno の印がある）。何度実行しても同じものを書き直す。印のないファイルがその場所にあれば、書き換えず、警告する。Visual Studio が横に作る `.vcxproj.user`（コマンドライン引数など、利用者の設定）は書き換えない。

  ```text
  warning: target/ide/vs/<ファイル> was not written: it is not one cuno generated
  ```

- 出力先がまだなければ作り、ビルドと同じく cuno の印を置く（`cuno clean` が消せるように。[ビルドの仕様](build.md#出力先ディレクトリ)）。
- ビルドのコマンドの `%` は、cmd.exe が環境変数として読まないように `%%` にして書く（パスに `%` を含むプロジェクトのため）。
- 選ぶコンパイラがデバッグ情報を PDB に書かなければ（GCC）、書いたうえで警告する。Visual Studio のデバッガは PDB しか読めないため。MSVC と clang-cl のほか、clang も Windows では MSVC のターゲットでビルドして PDB を書くので、警告しない（`cuno ide vscode` が `cppvsdbg` を選ぶのと同じ判定）。

  ```text
  warning: Visual Studio's debugger cannot read the debug information <コンパイラ> writes
  help: select msvc, clang-cl or clang in [toolchain] compiler
  ```

- Windows 以外ではエラー（終了コード 2）。

  ```text
  error: cuno ide vs makes a Visual Studio solution, which runs on Windows only
  ```

`cuno clean` は出力先の `.vcxproj` を消すが、直下の `.sln` は消さない。その後は、もう一度 `cuno ide vs` を実行する（それまで、Visual Studio ではプロジェクトを読み込めない）。

### `cuno ide vscode`

VS Code の `.vscode/tasks.json` と `.vscode/launch.json` を、プロジェクト（ワークスペースならそのルート）に書く。書いたら、ファイルごとに次の行を表示する。

```text
   Generated .vscode/tasks.json
```

- `tasks.json` は、`cuno build`（既定のビルドのタスク）・`cuno test` と、実行ファイルごとに `cuno run` を呼ぶタスク（`cuno: run <実行ファイル>`。`--bin <実行ファイル>` を付け、ワークスペースでは `-p <パッケージ>` も付ける。実行ファイルが複数あると、`cuno run` だけではどれを実行するか決まらないため）。コンパイラのエラーを VS Code の問題の一覧に出す設定（MSVC は `$msCompile`、clang-cl は cuno のマッチャー、それ以外は `$gcc`）を付ける。
  - clang-cl のマッチャーは、`<ファイル>(<行>,<列>): error: <メッセージ>` の形の行（`warning:`、`fatal error:` も。`/diagnostics:classic` での列のない `<ファイル>(<行>): error: <メッセージ>` も）を読む。`note:` は、`$gcc` と同じく読まない。
  - 理由: clang-cl は場所を cl の形で書くが、`error` の後に空白とエラー番号を書かない。`$msCompile` はその空白を求め、`$gcc` は `<ファイル>:<行>:<列>:` を求めるので、どちらも読めない。clang-cl の出力の形を変える（`/clang:-fdiagnostics-format=clang`）と、すべてのコマンドの出力と、MSVC の形を読む Visual Studio のエラー一覧に影響する。
- `launch.json` は、実行ファイルごとに、`cuno build` してから `dev` のプロファイルの実行ファイルをデバッガで起動する設定。作業ディレクトリはパッケージのルート。デバッガは、MSVC・clang-cl と Windows の Clang では `cppvsdbg`、それ以外では `cppdbg`（macOS では lldb、ほかでは gdb）。どちらも VS Code の C/C++ 拡張のもの。
  - 理由: Windows の Clang は MSVC のターゲットでビルドし、デバッグ情報を PDB に書く。gdb は PDB を読めない。
- パスは `${workspaceFolder}` からの相対で書き、cuno は `PATH` から呼ぶ。コミットして、ほかのマシンでも使える。
- 先頭の行が cuno の印（`// Generated by cuno; ...`）のファイルだけを書き直す（行頭の BOM は読み飛ばす）。印のない手書きのファイルと、テキストとして読めないファイル（UTF-8 でないものなど）は書き換えず、警告する（`.clang-format` などと同じ。[開発ツールの仕様](dev-tools.md#設定)）。`cuno ide vs` も同じ。

  ```text
  warning: .vscode/launch.json was not written: it is not one cuno generated
  ```

- シンボリックリンクとファイルでないもの（ディレクトリなど）は、印があっても、たどって書かず、警告する（`.clang-format` などと同じ）。`cuno ide vs` も同じ。

  ```text
  warning: could not write .vscode/launch.json: it is a link, which cuno does not write through
  ```

  - 理由: シンボリックリンクの先はプロジェクトの外かもしれない。
- `.vscode` そのものがシンボリックリンク（Windows のジャンクションを含む）なら、その中には何も書かず、警告する。出力先（`target/`）は、設定で別の場所に置けるので、シンボリックリンクでも書く。

  ```text
  warning: could not write .vscode: it is a link, which cuno does not write through
  ```

  - 理由: リポジトリが `.vscode` を外へのシンボリックリンクとして持っていても、プロジェクトの外に書かないため。

## 出力

### 言語

出力メッセージは**英語に統一**する。多言語対応は未実装。

- 理由: 海外の利用者も見込み、エラーメッセージで検索しやすくするため。

### ほかのツールの名前

cuno 自身の出力（`--help` の説明文、メッセージ）では、cuno が参考にしたツール（cargo、CMake など）の名前を出さない。

- 理由: cuno を「何かに似た道具」ではなく、それ自体で説明が完結する道具として伝えるため。参考にしたツールを知らない利用者にも通じる説明にする。

cuno が実際に呼び出すコンパイラやツール（MSVC、clang、clang-format など）の名前は、診断や案内に必要なので出してよい。

### 形式

状態の行は、右に揃えた動詞（`Compiling`、`Finished`、`Running` など）に内容を続ける。

```text
   Compiling mygame v0.1.0 (msvc 19.40)
    Finished `dev` profile [unoptimized + debuginfo] in 1.24s
     Running `target/debug/mygame.exe`
```

端末に表示していて `--quiet` でないとき、ビルド系コマンド（`build` / `run` / `check` / `test` / `bench`）は、ビルドの間、進み具合を最後の行に 1 行で示し、書き換えながら更新する。`cuno lint` も、clang-tidy の前にレシピをビルドしたりカスタムルールを動かしたりする間、同じ行を示す。

```text
    Building [===>                          ] 4/5004: sdl3 [build 120/340], box2d [configure]
    Building [=============>                ] 1234/5004: cuno-demo
```

- `[` と `]` の間は棒で、棒の幅に終わった割合を掛けた数（切り捨て）だけ `=` を並べ、その先頭を `>`（すべて終わったときは `=`）にする。行の頭（字下げを含む）から件数の終わりまでが 50 桁を超えないように、端末が 50 桁より狭ければ端末の幅に収まるように、棒の幅を決める。
- 続く `<済>/<全>` の `<全>` はビルドの手順（コンパイル、リンク、レシピのビルドなど）の数、`<済>` は終わった手順の数。最新だと分かって実行しなかった手順も、終わったものとして数える。
- `: ` のあとに、いま手順が動いているパッケージ（依存を含む）の名前を、手順が始まった順に `, ` で区切って並べる。どの手順も動いていないパッケージは並べない。レシピには、その段階を付ける（[依存ライブラリの仕様](dependencies.md#取得とキャッシュ)）。端末の幅に収まらなければ、末尾を `...` に置き換えて切る。
- ビルドが始まって 0.5 秒たつまでは出さない。そのあとは、前の書き換えから 0.1 秒たつごとに、手順が何も始まらず終わらないあいだも書き換える。0.1 秒に 2 回以上は書き換えない。ほかの行を出すときは、この行を消してから出し、また示す。ビルドが終われば消す。
- 端末でないとき（CI、リダイレクト）と `--quiet` のときは出さない。ほかの表示は変わらない。
- 理由: 5,000 個のソースのコンパイルには数分かかり、その間 `Compiling` の 1 行だけでは止まって見える。いま何をビルドしていて、全体のどこまで来たかが分かるようにする。
- 理由（`lint`）: SDL3 のようなレシピの最初のビルドには数分かかり、その間 `Compiling` の 1 行だけでは止まって見える。
- 理由（数え方）: 実行する手順の数は、手順ごとに最新かを確かめるまで分からない。すべての手順を数えれば、`<全>` が最初から決まり、`<済>` が戻ることもない。
- 理由（間隔）: 何も変えていないビルドでは、数千の手順が一瞬で最新と分かる。そのたびに書き換えると、端末への書き込みでビルドが遅くなる。すぐ終わるビルドで、行が一瞬だけ出て消えることもなくなる。手順が動いているだけのあいだも書き換えるのは、長いコンパイルや CMake の構成の間、行が出ないまま、または古いままにならないようにするため。
- 理由（幅）: 名前が見える余地を残すため。80 桁の端末でも、名前に 27 桁が残る。

cuno 自身のエラーは `error: ...`、対処法は `help: ...` の形で示す。

cuno のエラーが、確かめのために起動したツールの出力を理由として引用するとき（GCC が、cuno の尋ねたこと（ヘッダの場所など）に応答しない、MSVC 標準ライブラリの確認が判定できない、など）は、エラーの行を `:` で終え、次の行から字下げせずに引用する。出力の末尾の空白（改行を含む）は除いてから扱う。

何も残らない（出力が空か、空白だけ）なら、エラーの行を `:` で終えず、引用もしない。残りが 20 行を超えるなら、先頭の 20 行と、その次の行に `(and <数> more lines)`（`<数>` が 1 なら `(and 1 more line)`）を出す。ちょうど 20 行なら全部を出す。

- 理由: 空のまま `:` で終えると、続く空行が理由のように見える。ツールが何千行も出すと、その全部が 1 つの `error:` に入り、肝心の `help:` が埋もれる。GCC や Clang は、致命的なエラーを先に出すことが多いので、先頭を残す。

コンパイルやリンクの手順の出力は、この規則ではなく、下のコンパイラのエラー・警告の規則に従う。

端末に出すもののうち cuno が書いたのではないもの（コンパイラ・リンカ・clang-tidy の出力、エラーに引用するツールの出力、`Cuno.toml` などの設定の値）に含まれる制御文字は、`\x1b` の形（`\x` と 2 桁の 16 進数）で表示する。対象は 0x00–0x1F と 0x7F で、改行、タブ、改行の直前の CR、cuno が色を付けるときに色を頼んだコンパイラの出力の色は除く。

- 理由: プロジェクトの中身（ソースや設定の値）が、エスケープシーケンスで端末を書き換える（行を隠す、ウィンドウのタイトルを変える）のを防ぐ。捨てずに見せるのは、仕掛けがあることに利用者が気づけるようにするため。
- 理由: コンパイラの出力はコンソールのコードページ（CP932 など）のことがあり、CP932 では 0x80–0x9F が 2 バイト文字の 1 バイト目なので、バイトで判定できる 0x00–0x1F と 0x7F に限る。

ここで色とは、表示する文字の見た目だけを変えるもの（`ESC [` で始まり `m` で終わる SGR のうち、太字・斜体・下線・前景色・それらの取り消し・リセットだけからなるもの）と、GCC が色の後に出す行末までの消去（`ESC [ K`）。文字を隠す・反転・点滅・背景色を含むものは色とみなさず、エスケープして表示する。

- 理由: GCC はソースに書かれたエスケープシーケンスをそのまま出すので、GCC に色を頼んだときは、ソースに書かれた色も GCC 自身の色と区別できない。色を上の範囲に限るのは、そのときでも文字を隠せないようにするため（前景色を端末の背景色に近づけて見えにくくすることまでは防げない）。

cuno のメッセージに入る値は Unicode の文字列なので、そこでは U+0080–U+009F も `\u{9b}` の形で表示する。同じく cuno のメッセージでは、次の文字も `\u{202e}` の形で表示する。

- 表示の並びを変える双方向制御文字（Unicode の `Bidi_Control`: U+061C、U+200E、U+200F、U+202A–U+202E、U+2066–U+2069）
- 行を分けて見せる U+2028・U+2029（行区切り・段落区切り）
- 見えない U+200B（ゼロ幅スペース）・U+2060–U+2064・U+206A–U+206F（使われなくなった書式制御）・U+00AD（ソフトハイフン）・U+180E・U+FEFF

理由: 双方向制御文字などは、設定の値やパスに含まれると、エラーの行が書いてあることと違う並びで読める。行区切りは、値の中に 2 行目（`help:` に見える行など）を作れる。

ツールの出力はバイトのまま扱うため、これらは対象にしない。

- 理由: 日本語版の cl.exe の出力（CP932）の中で、同じバイトの並びが正しい日本語の一部になり得るため。

U+200C・U+200D（ゼロ幅非接合子・接合子）とタグ文字（U+E0020–U+E007F）は、そのまま表示する。

- 理由: 絵文字（旗など）やペルシャ語などの正しい表記に使うため。

cuno のメッセージの改行も `\x0a` の形で表示する（改行の直前の CR も `\x0d`）。メッセージの本文は 1 行で、続きの行（`Cuno.toml` の場所を示す ` --> Cuno.toml:2:1`、理由として引用するツールの出力など）は、cuno がメッセージとは別の行として出す。

`cuno self uninstall` の確認の問いのように cuno が複数行で組み立てるものも、1 行ずつ出す。コマンドラインの誤りを伝える clap の文言は、clap 自身が複数行で組み立てるため、改行はそのまま出す（引数は利用者が打つもの）。

- 理由: 値の中の改行が、cuno の行（`help:` など）に見える 2 行目を作れるため。値を埋め込む箇所ごとに守るのではなく、メッセージの改行をすべて止めることで、守り漏れがあれば `\x0a` として目に見える。

cuno のメッセージには、次のものを含む。

- `error:`・`warning:`・`help:` と状態の行
- コマンドラインの誤りを伝える文言。clap が作り、引数をそのまま引用する。`--help` と `--version` の表示は対象にしない。
  - clap の色は、ツールの出力と同じ色の規則で残す。色を付けないときは、clap 自身が引数の中のエスケープシーケンスを取り除いて引用する。
- `cuno test` が起動できなかったテストの理由の行
- `cuno self uninstall` の確認の問い

標準出力に出すデータ（`cuno tree`、`cuno toolchain list` の一覧、`compile_commands.json`）は、ほかのツールが読むものなので、そのまま出す。ただし、標準出力が端末のときは、その中の cuno が書いたのではない値（依存の出どころのパス、ライセンス、コンパイラのパスなど）を、上の規則でエスケープする。

- 理由: パイプやファイルでは、読むツールが元の値を受け取れる。端末では、プロジェクトの値が端末を書き換えるのを防ぐ。

`cuno test` と `cuno run` が実行するプログラムの出力（`cuno test` がそこから読むテスト名や失敗の理由を含む）は、そのまま表示する。

- 理由: 実行するプログラムは端末に直接書けるので、その出力を変えても守りにならず、利用者のプログラムの色や画面制御を壊すだけになる。

コンパイラのエラー・警告はそのまま（制御文字は上の規則で）表示する。

最新で実行しなかった手順は、前回成功したときの出力（警告など）をそのまま表示する（[ビルドの仕様](build.md#変更の判定)）。ただし、cuno が色を付けないとき（下の色の規則）は、その出力から色（上の意味の色）を取り除く。色でないエスケープシーケンスは取り除かず、上の規則でエスケープして表示する。

表示する位置は実行した手順と同じで、ほかの手順を実行するビルドでは `Compiling` の行の後、何も実行しないビルドでは `Finished` の行の前。

- 理由: 入力もコマンドも同じなので、出力も同じ。表示しないと、何も変えずにビルドし直しただけで警告が消え、見落とした警告をもう一度見る方法がなくなる。

例外として、cl.exe がコンパイルのたびに最初の行に出すソースのファイル名（`main.cpp` など）は表示しない。出力の最初の行が、コンパイルしたソースのファイル名と一致する場合だけ消す。ASCII 以外の文字を含むファイル名は、cl がコンソールのコードページ（日本語版 Windows では CP932）で出すため、名前の先頭と末尾の ASCII の部分が一致し、`:` を含まない行をファイル名の行とみなす（Windows のファイル名は `:` を含まず、cl の診断は必ず含む）。

- 理由: エラーでも警告でもない行で、MSVC のときだけソースの数だけ並び、ほかのコンパイラと表示が揃わないため。

翻訳はしない（日本語版 Visual Studio の cl.exe なら日本語のまま）。cuno 自身のメッセージだけを英語に統一する。

Clang のように色付きで出力できるコンパイラは色付きで表示する。MSVC は色を出さないため、そのまま色なしで表示する。

cuno の表示に色を付けるとき（上の「全コマンドで使えるもの」の順位）だけ、clang と clang-cl に `-fcolor-diagnostics -fansi-escape-codes`、GCC に `-fdiagnostics-color=always` を渡す。

- 理由: cuno はコンパイラの出力をパイプで受け取るため、指定しないと Clang は色を付けない。GCC も、パイプへの出力には指定しないと色を付けない。
- 理由: Windows では色をエスケープシーケンスで出すよう `-fansi-escape-codes` も要る。

これらのフラグは引数の先頭に置く。`[build.clang] flags` などに利用者が書いた `-fno-color-diagnostics` は後ろにあるため、そちらが優先される。

リンクには渡さない（リンカの出力に色はない）。`-v` で表示するコマンドには、これらのフラグも含める（実行したコマンドを表示するため）。

これらのフラグは、変更の判定に使うコマンドライン（[ビルドの仕様](build.md#変更の判定)）にも `compile_commands.json` にも含めない。

- 理由: 色の指定を変えただけで全体を再コンパイルしないため。生成されるコードは変わらない。

> [!NOTE]
> Clang と GCC はデバッグ情報にコマンドラインを記録するため、デバッグ情報を付けたビルドでは、これらのフラグの有無でオブジェクトファイルや PDB の中身が変わる（再コンパイルしないので、前のビルドのものが残る）。

## 終了コード

| コード | 意味 | 例 |
|---|---|---|
| `0` | 成功 | |
| `1` | 利用者のコード・成果物の問題 | コンパイルエラー、テスト失敗、`fmt --check` で未整形あり、lint の `deny` 違反、`doctor` で問題あり |
| `2` | コマンドの使い方の誤り | 不明なオプション、引数不足 |
| `3` | 設定・環境の問題 | `Cuno.toml` の誤り、コンパイラが見つからない、コンパイラのバージョンが条件に合わない |
| `101` | cuno 自身の内部エラー（バグ） | 想定外の失敗。Rust のパニックと同じ値 |

- 理由: CI で「コードの問題（1）」と「環境の問題（3）」を見分けられると、失敗の原因切り分けが速くなる。

`cuno run` は、実行したプログラムの終了コードをそのまま返す（cargo と同じ）。ビルドに失敗した場合は上の表に従う。

## 未決

- 未実装のコマンド（`doc`、`install`、`package`、`publish`、`toolchain install`）のオプション
