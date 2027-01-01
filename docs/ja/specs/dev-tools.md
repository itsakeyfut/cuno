# 開発ツール

`cuno fmt` と `cuno lint` が何を包み、どのファイルを対象にし、`Cuno.toml` の `[fmt]` / `[lint]` で何を設定できるかを決める。ツールのバージョン、ドキュメント生成、IDE / エディタ連携の方針もここで扱う。

## コマンド

| コマンド | 中身 | cargo での対応 |
|---|---|---|
| `cuno fmt` | clang-format を包む | `cargo fmt` |
| `cuno lint` | clang-tidy を包む（compile_commands.json を利用） | `cargo clippy` |

## 設定

フォーマッタ / リンタの設定は `Cuno.toml` の `[fmt]` / `[lint]` に書く。利用者は `.clang-format` / `.clang-tidy` を書かない。cuno が設定を各ツールに渡す。

**エディタ用の生成物**: cuno は `Cuno.toml` の `[fmt]` / `[lint]` から `.clang-format` / `.clang-tidy` を生成し、プロジェクト直下に置く（`cuno new` が `.gitignore` に追加する）。

- 理由: エディタが clangd 等で整形・解析すると、これらのファイルがない場合は LLVM の既定（インデント 2 等）で動き、`cuno fmt` / `cuno lint` と結果が食い違うため。

正は常に `Cuno.toml`。生成物を利用者が編集しても、次の生成で上書きされる。生成物には、cuno が生成したことを示す 1 行目を付ける。

1 行目がその印でないファイル（利用者が書いた `.clang-format` など）や、ファイルではないもの（リンク、ディレクトリ）は書き換えない。そのまま残し、生成するたびに次の警告を出す（リンクやディレクトリのときは「書き込めなかった」警告）。どちらもコマンドは続ける。

```text
warning: kept the hand-written `.clang-format`; remove it to have cuno write it from Cuno.toml
```

- 理由: git で管理している既存のリポジトリでは、黙って上書きすると利用者のファイルが失われる。シンボリックリンクをたどって書くと、プロジェクトの外のファイルを書き換えてしまう。

中身が変わらないときは書き直さない（エディタが設定を読み直さずに済む）。

生成物は利用者が書く設定ファイルではないため、「設定ファイルを増やさない」方針には触れない（compile_commands.json と同じ扱い。[ビルドの仕様](build.md)）。

`build` / `run` / `check` / `test` / `lint` / `fmt` の実行時に生成する（`fmt --check` は何も書き込まないので生成しない）。compile_commands.json を生成するコマンドは [ビルドの仕様](build.md#出力) が決め、`fmt` は含まない。

## 実装方針

- **フォーマッタ**: clang-format を包む。自作の実装に差し替えられる設計にしたいと考えている。
  - 理由: 字句解析 + 整形ルールで実現でき、C++ の完全な意味解析は不要なため、長期的には自作が現実的と考えている。
- **リンタ**: clang-tidy を包む。cuno 独自の軽量チェック（未実装）を追加できるようにしたいと考えている。
  - 理由: 多くのチェックが C++ の完全な意味解析を必要とし、自作は非現実的なため。

## 対象ファイル

| コマンド | 対象 |
|---|---|
| `cuno fmt` | パッケージのコードの置き場（[プロジェクト構成の仕様](project-layout.md#パッケージのコードの置き場)）にある C/C++ ファイル（`[fmt] exclude` を除く） |
| `cuno lint` | パッケージのコードの置き場にある C/C++ ファイル（`[lint] exclude` を除く）。ソースは compile_commands.json のコマンドで、ヘッダはそれを含むソースを通して解析する。テストコード（`CUNO_TEST` を有効にした状態）も解析する |

対象の拡張子: `.c` / `.h` / `.cpp` / `.cc` / `.cxx` / `.hpp` / `.hh` / `.hxx` / `.inl`。

macOS では、`cuno lint` は clang-tidy に `-U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=0` を渡して解析する（生成する `.clang-tidy` の `ExtraArgs`）。パッケージが `defines` や `flags` で `_FORTIFY_SOURCE` を定義していても同じ。ビルドのフラグは変えない。Windows と Linux では渡さず、ビルドと同じ条件で解析する。

- 理由: macOS の SDK のヘッダは、C で `_FORTIFY_SOURCE` が有効なとき（既定で有効）、`strcpy` や `strcat` などをマクロで `__builtin___strcpy_chk` などに置き換える。clang-tidy はその呼び出しを `strcpy` として報告しないため、`strcpy` を報告するチェック（`clang-analyzer-security.insecureAPI.strcpy` など）が、何も報告しないまま通る（#1167）。ルールで有効にしたときだけでなく、`deny` や `preset` で有効にしたときも同じなので、ルールによらず渡す。
- 理由（macOS だけ）: Linux の glibc のヘッダは、`_FORTIFY_SOURCE` が有効なときだけ `read` などに `warn_unused_result` を付ける。渡すと、ビルドでは出るこの警告を、解析が見逃す。glibc は `strcpy` を置き換えないので、渡さなくても `strcpy` は報告される。
- macOS で、ソースが自分で `_FORTIFY_SOURCE` を定義すると（`#define _FORTIFY_SOURCE 2`）、そのファイルでは置き換えが起き、`strcpy` は報告されない。また、解析だけが、マクロの再定義の警告（`clang-diagnostic-macro-redefined`）を出す。`#ifdef _FORTIFY_SOURCE` も、ビルドと違う側を通る。

`.h` はパッケージの言語（[設定ファイルの仕様](manifest.md#package)）として扱う。

- 理由: cuno 既定スタイルのポインタ位置が C と C++ で異なるため。

整形のスタイルは、`.c` や `.cpp` も含めて、すべてのファイルにパッケージの言語のものを使う。C++ のパッケージに同梱した `.c` も `int* p` になる。

- 理由: `.clang-format` で言語ごとにスタイルを分ける `Language: C` は新しい clang-format で加わったもので、最低バージョン 17 で読めることを確かめられない。分けられない形に揃えれば、エディタの整形と `cuno fmt` の結果が必ず一致する。

`exclude` のパターン（`[fmt]` / `[lint]` 共通）は、プロジェクトのルートからのパスに当てる glob。

| 書き方 | 意味 |
|---|---|
| `*` | ディレクトリの区切りをまたがない 0 文字以上 |
| `**` | 0 段以上のディレクトリ |
| `?` | 区切り以外の 1 文字 |

区切りは `/` で書く。Windows と macOS では大文字と小文字を区別しない。例: `third_party/**`、`src/generated/*.cpp`。

- 理由: .gitignore の書き方（深さを問わない一致や `!` での打ち消し）は規則が込み入っていて、意図しないファイルを黙って除いてしまうことがある。

パターンとして読めない値（`***` など）はエラー（終了コード 3）で、設定ファイルのどの行に書いたかを示す。

`cuno fmt` と `cuno lint` は、同じ「パッケージのコードの置き場」から対象を決める。`[[bin]] path` で `src/` の外に置いたファイルとその隣のヘッダも対象になる。対象の一覧は `cuno-build` がソースの分類と同じ走査で作り、`cuno-cli` が受け取って fmt / lint の実装に渡す（[内部構成の仕様](architecture.md#クレート間の依存)）。

- 理由: fmt と lint で対象の決め方が違うと、同じファイルが一方では解析され他方では整形されない。固定のディレクトリだけを見ると、`src/` の外に置いたファイルが `build` と `lint` では使われるのに、未整形のまま `fmt --check` を通る。配置を強制しない方針（[コンセプト](../concept.md) の設計原則 3）とも合わない。

`cuno fmt` は、ファイルへのシンボリックリンクを書き換えない。対象から外し、次の警告を出す。

```text
warning: `src/x.cpp` is a link; cuno fmt leaves it
```

- 理由: シンボリックリンクの先はプロジェクトの外にあることがあり、たどって書くと利用者のものではないファイルを黙って書き換える。ビルドはシンボリックリンクをソースとして使う（[プロジェクト構成の仕様](project-layout.md#ソースの集め方とリンク)）が、読むだけで書かない。

ハードリンクはパスからは見分けられない。`cuno fmt` はファイルを書き直すのではなく置き換えるので、リンクは切れ、もう一方の名前のファイルは元のまま残る。

`cuno fmt` はコンパイラなしで動く。対象を決めるのにコンパイラの検出も選択も使わない。

- 理由: `fmt` は clang-format だけで動き、コンパイラが入っていない環境（整形だけを確かめる CI など）でも使えるようにするため。compile_commands.json を `fmt` で生成しないのも同じ理由。

`cuno lint` は `--release` / `--profile` を受け付けない。指定すると不明なオプションとして終了コード 2。

- 理由: compile_commands.json の内容は常に dev 固定なので（[ビルドの仕様](build.md#出力)）、受け付けても効かない。受け付けて何もしないと、利用者は release の設定で解析したと思い込む。拒否すればすぐ気づく。

`--compiler` は受け付け、そのコンパイラ向けのコマンドで解析する。

`cuno lint` は、ビルド系コマンドと同じく `--target`（予約。指定するとエラー、終了コード 3）、`--target-dir`、`-j`、`--priority`（clang-tidy を動かす優先度）も受け付ける（[コマンドの仕様](commands.md#ビルド系コマンドと-lintbuild--run--check--test--lintで使えるもの)）。

- 理由: `lint` は出力先（compile_commands.json に書くコマンドの出力パスと、ソースの走査から外す場所）と並列数（clang-tidy を並べて動かす数）をビルドと同じく使う。設定ファイルと環境変数でしか変えられないと、`cuno build --target-dir <パス>` の後の `cuno lint` が、compile_commands.json のコマンドを、ビルドの出力先ではなく既定の出力先を指すものに書き直してしまう。`-j` も、ビルドと同じく 1 回の実行だけ並列数を変えられるようにする。
- 理由: `--target` を不明なオプション（終了コード 2）にせず予約として拒む（終了コード 3）のは、ビルド系コマンドと同じ指定が lint でも同じ意味になるようにするため。

## `[fmt]` / `[lint]` の項目

方針: **調整項目は少なく**する。clang-format の全オプションをそのまま公開しない。

- 理由: 自作フォーマッタ（未実装）への移行を楽にするため。

```toml
[fmt]
style = "cuno"         # 基本スタイル（cuno / llvm / google / microsoft / mozilla / webkit / chromium / gnu）
indent-width = 4       # インデント幅
column-limit = 100     # 1 行の最大文字数
use-tabs = false       # タブでインデントするか（true / false）
exclude = []           # 整形しないファイル（例: ["third_party/**"]）

[fmt.clang-format]     # 逃げ道: clang-format のオプションを直接指定（clang-format 使用時のみ有効）
# PointerAlignment = "Left"

[lint]
preset = "recommended" # チェックの基本セット（none / recommended / strict）
guides = []            # 重ねるスタイルガイド（core-guidelines / google / cert / hicpp / llvm）
rules = []             # 守らせるコーディングルール
allow = []             # 無効にするチェック
warn = []              # 警告にするチェック
deny = []              # エラーにするチェック
exclude = []           # 解析しないファイル

[lint.disallowed]      # チームが禁止する関数とヘッダ
functions = {}         # 関数の名前と置き換え先（例: { "std::rand" = "engine::random", "malloc" = "" }）
headers = []           # ヘッダの名前（例: ["iostream", "thread"]）

[lint.check-options.readability-identifier-naming]  # チェックのオプション（clang-tidy の CheckOptions）
# ClassCase = "CamelCase"
```

### `[fmt]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `style` | `"cuno"` | 基本スタイル |
| `indent-width` | 選んだ `style` に従う（`cuno` なら 4） | インデント幅 |
| `column-limit` | 選んだ `style` に従う（`cuno` なら 100） | 1 行の最大文字数 |
| `use-tabs` | 選んだ `style` に従う（`cuno` なら `false`） | タブでインデントするか |
| `exclude` | `[]` | 整形しないファイルのパターン |

`style` の値:

| 値 | 意味 |
|---|---|
| `cuno` | cuno の既定スタイル（下記）。既定値 |
| `llvm` | LLVM プロジェクトのスタイル（インデント 2、80 文字） |
| `google` | Google のスタイル（インデント 2、80 文字） |
| `microsoft` | Microsoft のスタイル（インデント 4、波括弧を次の行に置く Allman 形式）。Visual Studio / Unreal Engine に近い見た目を好む人向け |
| `mozilla` | Mozilla のスタイル |
| `webkit` | WebKit のスタイル |
| `chromium` | Chromium のスタイル |
| `gnu` | GNU のスタイル |

`indent-width` / `column-limit` / `use-tabs` は、**書いた場合だけ**選んだ `style` の値を上書きする。書かなければ `style` の値を使う（例: `style = "llvm"` だけならインデント 2、80 文字）。上の TOML 例の 4 / 100 / false は `style = "cuno"` の値。

`use-tabs`:

| 値 | 意味 |
|---|---|
| `true` | タブでインデントする |
| `false` | スペースでインデントする。`cuno` スタイルの値（GitHub やレビューツールなど、どこで見ても同じ見た目になるため） |

`[fmt.clang-format]` は、clang-format のオプションを直接指定する逃げ道。

キー（入れ子の表のキーも）は英字で始まる英数字だけ、文字列の値は制御文字（改行を含む）を含まないこと。そうでなければエラー（終了コード 3）で、その行を示す。

- 理由: 生成する `.clang-format` が壊れ、エディタと `cuno fmt` が黙って別の整形をするのを防ぐため。

オプション名や値そのものが正しいかは clang-format が判断する。

`[fmt.clang-format]` は clang-format を使っている間だけ有効。自作フォーマッタ（未実装）へ移行した後は、無視するか、対応する設定へ変換すると考えている。

### cuno 既定スタイル（`style = "cuno"`）

| 項目 | 内容 | 理由 |
|---|---|---|
| ベース | LLVM | clang-format 本来のスタイルで最も検証されている。調整を加えたときの副作用が少ない |
| インデント | 4（スペース） | 入れ子の深さが分かりやすい |
| 1 行の最大文字数 | 100 | 80 はインデント 4 と C++ の長い型名で窮屈。120 は差分の左右表示ではみ出しやすい |
| 波括弧 | 同じ行（`if (x) {`） | 1 画面の情報量が増える |
| ポインタ・参照 | C++: `int* p` / C: `int *p` | 言語ごとの慣習に合わせる。C++ は Stroustrup・C++ Core Guidelines の流儀（`int*` を型として読む）、C は K&R・Linux カーネル等の伝統的な流儀 |
| include | 自動で並べ替える | 順序が機械的に決まり、マージ時の衝突が減る。順序が意味を持つヘッダ（`windows.h` 等）は空行で区切れば、区切りをまたいで並べ替えない |

`int* a, b;`（`b` はポインタにならない）の紛らわしさは、「1 行に 1 宣言」を lint で指摘して防ぐ。

### `[lint]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `preset` | `"recommended"` | チェックの基本セット |
| `guides` | `[]` | preset に重ねるスタイルガイド（下の「guides」） |
| `rules` | `[]` | 守らせるコーディングルール（下の「rules」） |
| `disallowed` | `{}` | チームが禁止する関数とヘッダ（下の「disallowed」） |
| `allow` | `[]` | 無効にするチェック |
| `warn` | `[]` | 警告にするチェック |
| `deny` | `[]` | エラーにするチェック |
| `exclude` | `[]` | 解析しないファイルのパターン |
| `check-options` | `{}` | チェックごとのオプション |

`preset` の値:

| 値 | 意味 |
|---|---|
| `none` | チェックなし。`guides`・`rules`・`disallowed`・`warn`・`deny` で指定したものだけをチェックする |
| `recommended` | バグの可能性（bugprone）、性能（performance）、モダン化（modernize の一部）など、誤検知が少ないもの。既定値 |
| `strict` | `recommended` に加え、可読性（readability）や C++ Core Guidelines 系など厳しめのもの |

#### preset の中身

チェック名は clang-tidy のグループ名。

**recommended**（既定）: 誤検知が少なく、バグや性能に直結するもの。

| 含めるもの | 内容 |
|---|---|
| `bugprone-*` | バグの可能性（ムーブ後の使用、整数オーバーフローの疑い等） |
| `clang-analyzer-*` | 静的解析（ヌル参照、メモリリーク等）。遅いが価値が高い |
| `performance-*` | 不要なコピー等 |
| `modernize-*` の一部 | `use-nullptr`、`use-override`、`make-unique`、`use-emplace` など、意見が分かれないもの |
| `readability-isolate-declaration` | 1 行に 1 宣言（`int* a, b;` 対策。cuno 既定スタイルの前提） |
| 規格のバージョンで働く `modernize-*` | `use-starts-ends-with`・`use-std-numbers`・`use-integer-sign-comparison` は C++20 から、`use-std-print` は C++23 から働く。標準ライブラリの型には、ソースをコンパイルする規格のバージョンが、古い書き方を置き換える手段を持つときだけ報告する（自分の型については下の段落） |

除外:

- `bugprone-easily-swappable-parameters`
  - 理由: 誤検知が非常に多い。
- `bugprone-throwing-static-initialization`
  - 理由: `static const std::string name = "x";` のように、標準ライブラリの型を静的に初期化するだけで必ずこの指摘を受ける（メモリの確保が例外を投げうるため）。静的初期化が実際に例外を投げれば起動時に必ず止まるので、気づかないまま誤ることはない。
- `bugprone-exception-escape`。必要なら `warn` で有効に戻せる。
  - 理由: 例外を使う設定、つまり既定の `exceptions = true` では、`std::cout` や `std::println` で出力するだけの `main` が、出力が例外を投げうるとして必ずこの指摘を受ける。`main` やデストラクタから漏れた例外は `std::terminate` でプログラムを止めるので、気づかないまま誤ることはない。

**strict**: recommended に加えて次のもの。

| 加えるもの | 内容 |
|---|---|
| `readability-*` | 可読性全般 |
| `cppcoreguidelines-*` | C++ Core Guidelines |
| `modernize-*` の残り | |

除外:

- `modernize-use-trailing-return-type`: `auto f() -> int` の書き方を強制する。
- `readability-identifier-length`: 短い変数名を禁止する。

理由: 好みの問題で、厳しさとは関係ないもの。

C のプロジェクトでは、C++ 専用のチェックは自動的に対象外になる。clang-tidy 自身が C のファイルには働かせないので、cuno はグループごと外すことはしない（`cppcoreguidelines-init-variables` のように C にも当てはまるチェックは、`strict` で有効）。

除外リストを調整したときは、この仕様に書き戻す。

規格のバージョンで働くチェックを `recommended` に入れる。

- 理由: その規格で古い書き方を置き換えるためにできた書き方で、好みの問題ではない。警告なので、終了コードは変わらない。
- どの規格のバージョンで報告するかは、clang-tidy が、ソースごとのコンパイルコマンドの規格のバージョンを見て自分で決める。cuno は規格のバージョンを見ない（`std::string` の `find` と `printf` は、C++17 ではどちらも報告せず、C++20 では前者だけ、C++23 では両方を報告する。`starts_with` を持つ自分の型では、`use-starts-ends-with` は C++17 でも報告する。すでに含めている `use-nullptr` も、C では C23 から `NULL` と `0` を報告する。clang-tidy 22 で確認）。
- 選んだのは、その規格のバージョンから働き、直し方がその規格で足された標準の書き方になるもの。`use-ranges`・`use-constraints`・`use-designated-initializers` は、書き方の好みが分かれるので、`strict` のまま。`use-std-format` は、既定では `absl::StrFormat` だけを置き換え、ふつうのコードには何も報告しないので、選ばない。

#### guides

`guides` には、preset に重ねるスタイルガイドを名前で書く。ガイドのチェックは preset のチェックと同じく警告で、CI を止めるには、そのチェックの名前かワイルドカードを `deny` に書く。

| ガイド | 意味 | チェック |
|---|---|---|
| `core-guidelines` | C++ Core Guidelines | `cppcoreguidelines-*` |
| `google` | Google C++ Style Guide | `google-*` |
| `cert` | SEI CERT C / C++ Coding Standard | `cert-*` |
| `hicpp` | High Integrity C++ | `hicpp-*` |
| `llvm` | LLVM Coding Standards | `llvm-*` |

- ガイドのチェックは、preset のチェックと同じ優先度で扱う。`allow` / `warn` / `deny` のワイルドカードと名前が、ガイドのチェックより優先される。選んだ preset の除外（上の「除外」。`strict` の除外は `strict` のときだけ）は、ガイドのチェックにも働く。除外したチェックの別名（`bugprone-throwing-static-initialization` の別名 `cert-err58-cpp` など）も除く。
- ガイドは `[fmt] style` を変えない。`google` や `llvm` の整形にそろえるときは、`[fmt] style` にも書く。
  - 理由: 整形は `[fmt]`、解析は `[lint]` と、1 つのことを 1 か所で決めるため。
- ガイドの中で cuno の決まりと両立しないチェックは、ガイドから除き、その理由とともにこの仕様に書く。
- 知らない名前はエラー（終了コード 3）で、その行と、書けるガイドの一覧を示す。同じ名前を 2 度書いても、1 度と同じ。
- C のパッケージにも、どのガイドも書ける。C のファイルに当てはまるチェック（`cppcoreguidelines-init-variables`・`hicpp-signed-bitwise`・`cert` の C のチェックなど）だけが働く（clang-tidy 22 で確認）。
- `[workspace.lint]` の `guides` は、メンバーの `guides` に足される。

#### rules

`rules` には、チームが守らせるコーディングルールを名前で書く。cuno は、それを確かめる clang-tidy のチェックを有効にし、指摘をエラー（`deny` と同じ。終了コード `1`）にする。チェックの名前を知らなくても、意図で選べるようにするため。

| ルール | 意味 | チェック | 言語 |
|---|---|---|---|
| `no-owning-raw-pointers` | 所有する生ポインタを使わない | `cppcoreguidelines-owning-memory` | C++ |
| `no-malloc` | `malloc` と `free` を使わない | `cppcoreguidelines-no-malloc` | C++ |
| `smart-pointer-factories` | `make_unique` と `make_shared` で作る | `modernize-make-unique`、`modernize-make-shared` | C++ |
| `no-c-casts` | C の形のキャストを使わない | `google-readability-casting` | C++ |
| `no-c-arrays` | C の配列を使わない | `modernize-avoid-c-arrays` | C++ |
| `no-pointer-arithmetic` | ポインタの演算を使わない | `cppcoreguidelines-pro-bounds-pointer-arithmetic` | C++ |
| `modern-syntax` | `nullptr`・`override`・`using` を使う | `modernize-use-nullptr`、`modernize-use-override`、`modernize-use-using` | C++ |
| `no-unsafe-functions` | 安全でない標準関数（`strcpy`・`strcat`・`gets` など）を使わない | `bugprone-unsafe-functions`、`clang-analyzer-security.insecureAPI.strcpy` | C と C++ |
| `no-unsafe-buffers` | 生のバッファへの添字やポインタの演算を使わない | clang の警告 `-Wunsafe-buffer-usage`（`clang-diagnostic-unsafe-buffer-usage`） | C と C++ |
| `no-global-constructors` | 起動時や終了時にコードが走るグローバル変数（コンストラクタやデストラクタを持つもの、関数の呼び出しで初期化するもの）を使わない | clang の警告 `-Wglobal-constructors` | C++ |
| `no-double-promotion` | `float` を暗黙に `double` にしない | clang の警告 `-Wdouble-promotion` | C と C++ |
| `no-needless-copies` | 参照で済む引数・ループ変数・ローカル変数をコピーしない | `performance-unnecessary-value-param`、`performance-for-range-copy`、`performance-unnecessary-copy-initialization` | C++ |
| `no-narrowing` | 値が切り捨てられうる暗黙の変換をしない | `bugprone-narrowing-conversions`、clang の警告 `-Wimplicit-int-conversion`、`-Wshorten-64-to-32` | C と C++ |

- `no-c-casts` は `google-readability-casting` を使う。`cppcoreguidelines-pro-type-cstyle-cast` は使わない。
  - 理由: `cppcoreguidelines-pro-type-cstyle-cast` は数値のキャスト（`(int)d`）を報告しない。両方を使うと、同じキャストに 2 つの直し方が重なり、`--fix` がどちらも直さない（clang-tidy 22 で確認）。
  - `google-readability-casting` も、`void` へのキャスト（`(void)x`）、`extern "C"` の中、マクロで書いたキャストは報告しない。`no-c-arrays` も `extern "C"` の中の配列は報告しない。
- `no-unsafe-functions` に 2 つのチェックを使うのは、`bugprone-unsafe-functions` が `gets` などを報告し、`strcpy` と `strcat` を報告しないため（clang-tidy 18 と 22 で確認）。
- `no-global-constructors`・`no-double-promotion`・`no-needless-copies`・`no-narrowing` は、ゲームとエンジンのコード向けのルール。
  - 理由: グローバル変数のコンストラクタは `main` の前に、ファイルをまたいで決まらない順で走り、デストラクタは終了時に走る。エンジンは、初期化と終了の順を自分で決める。ゲームは `float` で計算するので、`v * 1.5` のような暗黙の `double` への変換は、気づかないまま計算を遅くする。毎フレーム走るコードでは、引数やループ変数の無駄なコピーも気づかないまま時間を使い、色や添字を詰めた `uint8_t` や `uint16_t` への変換では、値が黙って切り捨てられる。
  - `constexpr` で初期化されるグローバル変数と、`constinit` で初期化され、型のデストラクタが自明な（コンパイラが作り、何もしない）グローバル変数は、`no-global-constructors` の指摘を受けない。`constinit` でも、デストラクタがコードを実行する型（`std::string` など）のグローバル変数は指摘を受ける。
  - 関数の中の `static` 変数は指摘を受けない。
    - 理由: 関数が初めて呼ばれたときに作られるので、作られる順番をエンジンが決められる。初期化の順番の問題を避けるための、普通の書き方でもある。
  - `no-needless-copies` が指摘するのは、コピーにコードが走る型（`std::string`・`std::vector` など）だけ。`float` の配列だけを持つ行列のように、メモリの写しだけでコピーできる型は、大きくても指摘しない。clang-tidy のチェックがそう決めているため（clang-tidy 22 で確認）。
  - `no-narrowing` は、`int` から `short` のように符号付きの型への変換を、`bugprone-narrowing-conversions` と clang の警告の 2 つから指摘することがある。
    - 理由: `bugprone-narrowing-conversions` は、`int` から `uint8_t` のような符号なしの型への変換を指摘しない。`-Wimplicit-int-conversion` がそれを指摘し、`long long` から `unsigned` のような 64 ビットから 32 ビットへの変換は `-Wshorten-64-to-32` が指摘する（clang-tidy 22 で確認）。
- ルールは `cuno lint`（clang-tidy）の中だけで確かめる。ビルドのフラグは変えない。コンパイラの警告を使うルール（`no-unsafe-buffers`・`no-global-constructors`・`no-double-promotion`・`no-narrowing`）も、clang-tidy にその警告を渡して確かめるので、MSVC や GCC でビルドするパッケージでも効く。
  - 理由: lint の設定がビルドの結果を変えると、同じ `Cuno.toml` のビルドがコンパイラごとに違う結果になる。`warnings` と `warnings-as-errors` は `[build]` の設定のまま。
  - コンパイラの警告を使うルールを書いたときは、clang-tidy が読む `compile_commands.json` から、すべての警告を消すフラグ（`-w`、`/w`、`/W0`）を除く。ビルドは除かない。
    - 理由: その後に `-Wunsafe-buffer-usage` などを足しても、警告は出ず、ルールは何も確かめないまま通る。
  - `preset = "none"` で、動くチェックが `no-unsafe-buffers` のようなコンパイラの警告だけのときは、`objc-dealloc-in-category` も動かす。clang-tidy は、コンパイラの警告だけでは動かないため。このチェックは Objective-C だけを調べるので、C と C++ では何も報告しない。
  - ルールの指摘も、ほかのチェックと同じく、パッケージのファイル（`exclude` に当てはまらないもの）のものだけを示す。`warnings-as-errors = true` のビルドのフラグ（`-Werror`、`/WX`）でエラーになったコンパイラの警告も同じ。ほかのファイルでも示すのは、ソースを解析できなかったコンパイルのエラー（`clang-diagnostic-error`）だけ。
- 知らない名前はエラー（終了コード 3）で、その行と、書けるルールの一覧を示す。
- C のパッケージ（`cxx-std` がなく `c-std` だけ）の `[lint]` に C++ だけのルールを書くとエラー（終了コード 3）。
  - 理由: clang-tidy は C のファイルで C++ のチェックを動かさないので、書いても何も確かめないまま通る。
  - `[workspace.lint]` や `[base]` のファイルから受け継いだ C++ だけのルールは、エラーにせず、C のパッケージには当てない。
    - 理由: 受け継いだルールはパッケージの側から外せない。C と C++ のパッケージで、同じ設定を共有できるようにするため。
  - C++ のパッケージでも、`.c` のソースには C++ だけのルールは働かない。
- ルールのチェックは、`deny` に名前で書いたのと同じ優先度で扱う（下の「優先規則」）。`allow` に同じ名前を書いても、ルールのほうが勝つ。
- `[workspace.lint]` の `rules` は、`deny` と同じくメンバーの `rules` に足される。
- 確かめられるのは書き方で、設計ではない。たとえば、型が資源を RAII で持つかどうかは確かめられない。`no-owning-raw-pointers` は、`new` の結果を `gsl::owner` でない生ポインタに入れることを指摘する。

#### disallowed

`[lint.disallowed]` には、チームが禁止する関数とヘッダを書く。使っていれば、その指摘はエラー（`deny` と同じ。終了コード `1`）。

```toml
[lint.disallowed]
functions = { "std::rand" = "engine::random", "malloc" = "" }
headers = ["iostream", "thread", "SDL3/SDL_opengl.h"]
```

`functions`:

- キーは関数の名前、値は代わりに使うもの（なければ `""`）。指摘は clang-tidy の `bugprone-unsafe-functions` が出す（``function 'rand' is disallowed by Cuno.toml; 'engine::random' should be used instead``。代わりがなければ ``...; it should not be used``）。
- 名前は、識別子を `::` でつないだもの（先頭の `::` は書ける）。テンプレートの引数や引数の型は書けない。同じ名前のオーバーロードは、すべて指摘する。メンバー関数も `engine::Allocator::raw` のように書ける。
- 名前は、その名前の関数にだけ一致する。ただし、`std::` で始まる名前と `::` を含まない名前は、グローバルの関数と `std::` の関数の両方に一致する（`"std::rand"` も `"rand"` も、`::rand` と `::std::rand` に一致する）。
  - 理由: 標準ライブラリによっては、`std::rand` の中身はグローバルの `::rand` で（MSVC の標準ライブラリと clang-tidy 22 で確認）、`std::rand` だけに一致させると、使っていても報告されない。
- 値には、制御文字と `,`・`;`・`'` を書けない（clang-tidy の設定の区切りになるため）。名前が上の形でないとき、または値にこれらの文字を含むときはエラー（終了コード 3）で、その行を示す。
- `functions` を書いたパッケージでは、`bugprone-unsafe-functions` の指摘はすべてエラーになる。`recommended` では警告だった、`gets` などの安全でない標準関数の指摘もエラーになる。
  - 理由: clang-tidy では、1 つのチェックの指摘は、すべて警告かすべてエラーのどちらかになる。`bugprone-unsafe-functions` に標準関数を報告させない設定にすると、`recommended` で出ていた `gets` などの警告が、気づかないまま消える。
- clang-tidy 21 以上が要る。それより古い clang-tidy で `functions` を書いていれば、エラー（終了コード 3）。
  - 理由: 関数を足す設定は clang-tidy 20 から、メンバー関数に一致させるのは 21 から（LLVM のリリースノート）。古い clang-tidy は知らない設定を黙って無視するので、禁止が何も確かめないまま通る。

`headers`:

- 標準ライブラリと依存ライブラリ（システムヘッダとして渡すもの）のヘッダを、`#include` に書く名前で書く。`*` で複数のヘッダに一致させられる（`"SDL3/*"`）。指摘は clang-tidy の `portability-restrict-system-includes` が出す（``system include iostream not allowed``）。
- 禁止できるのは、システムヘッダとして見つかるヘッダだけ。`<>` と `""` のどちらで読み込んでも同じ。パッケージ自身のヘッダ（`include-dirs` のものを含む）は禁止できない。clang-tidy が、見つかった場所がシステムヘッダのディレクトリかどうかで決めるため（clang-tidy 22 で確認）。
- 名前は空にできず、使えるのは英数字と `/` `.` `_` `-` `+` `*` だけ。違えばエラー（終了コード 3）で、その行を示す。
- 指摘するのは、パッケージのファイルに書いた `#include` だけ。依存ライブラリのヘッダが中で読み込むものは指摘しない。

共通:

- 禁止の指摘は、ルールと同じく `deny` に名前で書いたのと同じ優先度で扱う。`allow` にそのチェック（`bugprone-unsafe-functions`、`portability-restrict-system-includes`）を書いても外れない。
- `check-options` に、`bugprone-unsafe-functions` の `CustomFunctions`、または `portability-restrict-system-includes` の `Includes` を書いたパッケージで、対応する `functions` か `headers` を書くとエラー（終了コード 3）。
  - 理由: どちらの設定が使われるかが、`Cuno.toml` から見えないため。
- `[workspace.lint.disallowed]` は、メンバーの `[lint.disallowed]` に足される。同じ関数に違う代わりを書いたときは、メンバーのものを使う。
- 生成する `.clang-tidy` にも同じ設定を書くので、エディタの clang-tidy も同じ指摘を出す。
- C のパッケージでも書ける（どちらのチェックも C のファイルを調べる）。

#### allow / warn / deny

`allow` / `warn` / `deny` のチェック名は clang-tidy の名前（例: `bugprone-use-after-move`）。ワイルドカード（例: `modernize-*`）も使える。

名前は英字か `*` で始まり、使えるのは英数字と `-` `_` `.` `*` だけで、それ以外を含む値はエラー（終了コード 3）で、その行を示す。

- 理由: 生成する `.clang-tidy` が壊れるのを防ぐため。

| 項目 | 意味 |
|---|---|
| `allow` | そのチェックを無効にする |
| `warn` | 指摘を警告として表示する。終了コードには影響しない |
| `deny` | 指摘をエラーとして表示し、終了コードを `1` にする |

**優先規則**（同じチェックが複数のリストに該当する場合）:

1. 具体的な名前（`modernize-use-auto`）は、ワイルドカード（`modernize-*`）より優先する。ワイルドカード同士では、`*` より前が長い（当てはまる範囲が狭い）方を優先する（`modernize-use-*` は `modernize-*` より優先）。
2. 具体度が同じなら `deny` > `warn` > `allow` の順に優先する。
3. preset が除いたチェック（上の「除外」）は、ワイルドカードでは有効に戻らない。名前で書いたときだけ有効になる（`deny = ["bugprone-*"]` でも `bugprone-easily-swappable-parameters` は動かない）。
   - 理由: 除外は誤検知の多さや好みによるもので、グループを指定しただけで、終了コード 1 を出すチェックが増えないようにする。

例: `warn = ["modernize-*"]` と `allow = ["modernize-use-auto"]` なら、`modernize-use-auto` だけ無効で、他の `modernize-*` は警告。

#### check-options

`[lint.check-options.<チェック名>]` に、そのチェックのオプションを clang-tidy の名前のまま書く。cuno はこれを `.clang-tidy` の `CheckOptions` として渡す（`cuno lint` にも、生成する `.clang-tidy` にも）。

```toml
[lint.check-options.readability-identifier-naming]
ClassCase = "CamelCase"
FunctionCase = "lower_case"

[lint.check-options.readability-function-size]
LineThreshold = 80
```

書けるのはチェックのオプションだけで、`.clang-tidy` の他のキー（`Checks`、`HeaderFilterRegex`、`ExtraArgs` など）は書けない。どのチェックを動かすかは `preset` / `rules` / `allow` / `warn` / `deny` が、解析の条件は `Cuno.toml` のビルド設定が決める。

- 理由: それらを `.clang-tidy` で変えられると、`Cuno.toml` と違う条件で解析されても気づけない。

チェック名は `allow` / `warn` / `deny` と同じ規則で、`*` は使えない（オプションは 1 つのチェックのもの）。`.` を含むチェック名は引用符で囲む（`[lint.check-options."clang-analyzer-core.NullDereference"]`。囲まないと TOML は `.` で表を分ける）。オプション名は英字で始まる英数字だけ。値は文字列・整数・真偽値で、文字列は制御文字（改行を含む）と U+FEFF・U+FFFE・U+FFFF（clang-tidy が設定ファイルを読めなくなる）を含まないこと。複数の値を取るオプションは、clang-tidy の書き方どおり `;` で区切った文字列で書く（例: `"strcpy;sprintf"`）。そうでなければエラー（終了コード 3）で、その行を示す。

オプション名や値が正しいか、そのチェックにあるオプションかは clang-tidy が判断する。動いていないチェックのオプションは効果がない。

#### 終了コード

| 状況 | 終了コード |
|---|---|
| 指摘なし、または警告（preset のチェック・`warn`）のみ | `0` |
| `deny` のチェック、`rules` のルール、`disallowed` の禁止に該当する指摘がある | `1` |
| clang-tidy 自身のコンパイルエラー（`clang-diagnostic-error`。標準ライブラリとの不一致（STL1000）は解析の前の確認で終了コード 3 になるので、ここには来ない） | `1` |

preset とガイドに含まれるチェックは、`deny` に書くか、`rules` か `disallowed` がそのチェックを使わない限り**警告**扱い。

## ツールのバージョン

clang-format / clang-tidy の最低バージョンは **17**。clang-tidy は MSVC の標準ヘッダを読むので、Windows ではさらに Clang と同じく、使用する MSVC 標準ライブラリが受け付けることを条件とする（[ツールチェーンの仕様](toolchain.md#コンパイラの最低バージョン)）。clang-format は標準ライブラリを読まないので、固定の 17 だけを条件とする。

- 理由: バージョンによって整形結果が変わり、手元と CI で `fmt --check` の結果が食い違うのを防ぐため。

`[lint.disallowed] functions` を書いたパッケージの `cuno lint` には、clang-tidy 21 以上が要る（上の「disallowed」）。

`cuno doctor` で確認する。

## ツールが見つからない場合

clang-format / clang-tidy が見つからない、または最低バージョン未満の場合は、インストール方法を案内するエラーメッセージを出し、終了コード `3`（設定・環境の問題）で終わる。

## ドキュメント生成（`cuno doc`）

`cuno doc` は未実装。Doxygen を包み、設定は `Cuno.toml` の `[doc]` に書いて、Doxyfile は利用者に書かせない形を考えている。

ドキュメント生成を自作することは考えていない。

- 理由: C++ の構文解析が必要になるため。

## IDE / エディタ連携

| 対象 | 方式 |
|---|---|
| clangd を使うエディタ（VS Code / CLion / Neovim 等） | compile_commands.json を常に出力（[ビルドの仕様](build.md)） |
| Visual Studio | `cuno ide vs` で .sln を生成。VS からのビルドは cuno を呼ぶ。VS のデバッガを使える（[コマンドの仕様](commands.md#cuno-ide-vs)） |
| VS Code | `cuno ide vscode` で launch.json / tasks.json を生成（[コマンドの仕様](commands.md#cuno-ide-vscode)） |
| IDE プラグイン等 | `cuno metadata` の JSON でプロジェクト情報を提供（[コマンドの仕様](commands.md#cuno-metadata)） |

ビルド設定の正は常に `Cuno.toml`。IDE 用ファイルは生成物にすぎない。

IDE 用の生成物は `target/` 内に置き、リポジトリを汚さない。例外として compile_commands.json・`.clang-format`・`.clang-tidy`・`cuno ide vs` の `.sln`・`.vscode/` の `tasks.json` と `launch.json` はプロジェクト直下に置く。

- 理由: clangd や VS Code 等のエディタが自動で見つけられ、利用者が Visual Studio のソリューションを迷わず開けるようにするため。

compile_commands.json・`.clang-format`・`.clang-tidy`・`.sln` は `.gitignore` に追加する。`.vscode/` のファイルは追加しない。

- 理由: `.vscode/` のファイルは、パスを `${workspaceFolder}` からの相対で書き、cuno を `PATH` から呼ぶので、コミットしてチームで使える（[コマンドの仕様](commands.md#cuno-ide-vscode)）。

## 未決

- preset の除外リストの細かな調整
- 自作フォーマッタへの移行時期と、clang-format との互換性の扱い
- `[doc]` の項目
- VS ソリューションの具体的な生成内容（構成・プラットフォームの対応付け）
