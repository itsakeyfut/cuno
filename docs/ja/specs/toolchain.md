# ツールチェーン

cuno が対象とするコンパイラと、その検出・選択・最低バージョン・バージョン固定を決める。Windows で MSVC の環境を cuno が組み立てる方法と、コンパイラを追加する手順もここで決める。

## 対象コンパイラ

主要な 3 系統すべてを対象とする。

| 系統 | コンパイラ |
|---|---|
| GCC 系 | GCC、MinGW-w64 |
| Clang 系 | Clang、clang-cl、Apple Clang、Emscripten（未実装）、Android NDK（未実装）、Intel oneAPI (icx)（未実装） |
| MSVC 系 | cl.exe |

オプションの書き方は GCC 系と Clang 系がほぼ共通、MSVC と clang-cl が共通。

NVCC（CUDA）は未実装。

コンソール SDK（PS5 / Switch 等）は NDA のため公式には対応しない。拡張で対応できる設計にしたいと考えている。

### Windows

- OS: Windows 11
- コンパイラ: **MSVC** と **Clang（clang-cl を含む）**

Windows では、GCC として MinGW-w64（ターゲットは `x86_64-w64-mingw32`）に対応する。MinGW は MSVC のツールセットを使わず、自分のランタイムで動くため、Visual Studio がなくても使える。

- 理由: cuno 自体は Windows のまま、コンパイラだけを増やせる。

Linux の GCC は [Linux](#linux) で扱う。

### Linux

OS は Linux x86_64。コンパイラは **GCC** と **Clang**。

`PATH` から、C は `gcc` / `clang`、C++ は `g++` / `clang++` の名前で探す。`gcc-13` や `clang-18` のようなバージョン付きの名前は探さない。別の場所やバージョンのものは `[toolchain.paths]` で指定する。

- 理由: バージョン付きの名前をすべて探すと、どれを選ぶかの規則が増え、同じ `Cuno.toml` でもマシンの入れ方によって選ばれるものが変わる。

ターゲットはコンパイラの既定（ホストの `x86_64-unknown-linux-gnu`）で、cuno は `--target` を渡さない。MSVC のツールセットも Visual Studio も要らない。C++ の標準ライブラリはコンパイラの既定（GCC・Clang とも、ふつうは libstdc++）。

GCC は、`-dumpmachine` が x86_64 の Linux（glibc）を示すもの（`x86_64-` で始まり、`-linux-gnu` か `-linux` で終わるもの。Debian 系の `x86_64-linux-gnu`、GCC 自身の `x86_64-pc-linux-gnu`、Fedora 系の `x86_64-redhat-linux` など）だけを使う。ほかのもの（MinGW の `x86_64-w64-mingw32` など）は、Windows で UCRT でない GCC と同じく、理由を添えて候補から外す。

Clang も同じく、既定のターゲット（`--version` の `Target:` の行）が x86_64 の Linux（glibc）を示すもの（`x86_64-unknown-linux-gnu`、`x86_64-pc-linux-gnu` など。判定は GCC と同じ）だけを使う。

- ほかのもの（`--target=x86_64-w64-windows-gnu` を付けて Clang を起動するラッパーや、Clang の設定ファイルで既定のターゲットを変えたものなど）は、`it targets <ターゲット>, not x86_64-linux-gnu` という理由を添えて候補から外す。
- `Target:` の行がないものも、`it reports no target` という理由で外す。

理由: Linux では cuno は `--target` を渡さないので、既定のターゲットが別のシステムの Clang を選ぶと、黙ってそのシステム向けにビルドし、成功と報告する。

`gcc` が見つからない、または使えるものがないときの `help:` は、ディストリビューションのパッケージマネージャーで GCC を入れるか、`[toolchain.paths] gcc` に場所を書くよう案内する。このとき、選べば使える Clang が見つかっていれば、``, or build with the clang found (--compiler clang, or [toolchain] compiler = "clang")`` を続けて、Clang を使う道も示す。使える Clang がなければ付けない。

- 理由: Linux の既定は GCC なので、コンパイラを選んでいない利用者がこのエラーに会う。Clang だけを入れたマシンでは、GCC を入れなくても Clang を選べばビルドできる。

自動選択の既定は GCC（下の「選択」）。

cuno が対応していない OS（今は Windows、Linux、macOS 以外）で、ビルドに関わるコマンド（`build`・`check`・`run`・`test`・`clean`・`lint`・`doctor`・依存のコマンド）を実行するとエラー（終了コード 3）。`<OS>` は Rust の名前（`macos` など）。

```text
error: cuno cannot build on <OS> yet
help: cuno builds on Windows, Linux and macOS
```

`new`・`init`・`fmt`・`toolchain`・`self` は OS に関係しないので、そのまま動く。

Linux で `msvc` か `clang-cl` が選ばれたらエラー（終了コード 3）。別のコンパイラで黙ってビルドしない。

```text
error: `<名前>` is not available on Linux
help: use gcc or clang
```

エラーになるのは選ぶとき（ビルド系コマンド、`cuno doctor`）。名前を書くだけの `cuno new --compiler msvc` と `cuno toolchain default msvc` は Linux でも受け付ける（`toolchain default` は、ほかの使えないコンパイラと同じく警告を出す。[コマンドの仕様](commands.md#cuno-toolchain-default-コンパイラ)）。

- 理由: 同じ `Cuno.toml` やユーザー単位の設定を Windows と共有できるように。名前を書くこと自体は OS に関係しない。

GCC を見つけるときに読むもの（「MinGW（GCC）」）のうち、C ランタイムが UCRT か（`_mingw.h`）は Windows でだけ調べる。Linux では、空の入力を前処理できること（`-dM -E -x c /dev/null`）だけを確かめ、できない GCC は動かないものとして扱う。

- 理由: Linux の GCC には `_mingw.h` がなく、`-include _mingw.h` を付けると前処理が失敗して、どの GCC も動かないと判定される。UCRT かどうかは Windows の C ランタイムの問いで、Linux の選択は `-dumpmachine` とバージョンだけで決まる。

### macOS

OS は macOS arm64（Apple シリコン）。コンパイラは **Apple Clang**（`apple-clang`）と **LLVM の Clang**（`clang`）。自動選択の既定は `apple-clang`。

Apple Clang は、LLVM の Clang を元に Apple が Xcode とともに出している別のコンパイラとして扱う。バージョンの番号は Xcode に合わせた Apple のもので（Apple clang 16 は LLVM 17 におおよそ当たる）、使える機能も LLVM のバージョンと 1 対 1 に対応しない。

- 理由: `[toolchain.version]` や `--compiler` で同じ `clang` の名前を使うと、LLVM の番号のつもりで書いた制約が Apple の番号で満たされ、意図と違うバージョンで黙ってビルドしうる。名前を分ければ、書いた番号がどちらのものかが名前から読める。

`PATH` から `clang` / `clang++` の名前で探し、`--version` の 1 行目が `Apple clang version` で始まるものを `apple-clang`、それ以外を `clang` とする。バージョン付きの名前は Linux と同じく探さない。別の場所のものは `[toolchain.paths] apple-clang` / `clang` で指定する。macOS の `/usr/bin/clang` は Xcode か Command Line Tools の Apple Clang を指す。

- 既定のターゲット（`--version` の `Target:` の行）が arm64 の macOS（`arm64-apple-darwin` か `arm64-apple-macosx` で始まるもの）でないものは、Linux と同じく理由を添えて候補から外す。cuno は `--target` を渡さない。
- どちらの Clang にも、`xcrun --show-sdk-path` が示す SDK を、コンパイラを起動する環境の `SDKROOT` として渡す（Clang は `-isysroot` がなければ `SDKROOT` を読む）。`xcrun` は `SDKROOT` が既にあればそれに従う。SDK が見つからないときはエラー（終了コード 3）。

```text
error: cannot find the macOS SDK: `xcrun --show-sdk-path` named none
help: install Xcode's Command Line Tools: xcode-select --install
```

- 理由: LLVM の Clang は SDK を自分では見つけない。

`compile_commands.json` のコマンドには、同じ SDK を `-isysroot <SDK>` として書く。

- 理由: エディタの clangd や手で起動した clang-tidy は cuno の環境を持たないので、`SDKROOT` を渡さなければ別の SDK を読むか、SDK を見つけられない。

動く最低の macOS のバージョン（deployment target）は指定せず、コンパイラの既定（`MACOSX_DEPLOYMENT_TARGET` があればそれ、なければ SDK とビルドするマシンのバージョンから決まる）に任せる。

コマンドの同一性には、次のものを入れる（[ビルドの仕様](build.md#変更の判定)）。

- コンパイラの `--version` の 1 行目
  - 理由: Apple Clang は、バージョンの番号を変えずに中身を更新する（Apple clang 16.0.0 のまま `clang-1600.0.26.3` から `.6` まで）。1 行目にはビルド番号が入る。
- `SDKROOT`、`xcrun --show-sdk-version` が示す SDK のバージョン、ドライバが示すヘッダのディレクトリ
  - 理由: `xcrun --show-sdk-path` はバージョンの付かないパス（`MacOSX.sdk`）を返すので、パスだけでは SDK の更新が分からない。
- `MACOSX_DEPLOYMENT_TARGET`
  - 理由: 変えると、プログラムが動く最低の macOS のバージョンと、使えるライブラリの機能が変わる。

コンパイラが見つからないときの `help:` は、`apple-clang` では Xcode の Command Line Tools（`xcode-select --install`）、`clang` と clang-format・clang-tidy では Homebrew の LLVM（`brew install llvm`）を入れて、その `bin`（`$(brew --prefix llvm)/bin`）を `PATH` に足すよう案内する。

- 理由: Homebrew の LLVM は `PATH` に入らない（keg-only）。cuno は `PATH` だけを探すので、入れただけでは見つからない。

macOS では GCC を探さない（`cuno toolchain list` でも）。

- 理由: Xcode の道具がないマシンで `/usr/bin/gcc` を起動すると、道具を入れるダイアログが開く。

macOS では、ファイルやディレクトリの名前を、Windows と同じく大文字と小文字を区別せずに比べる。この仕様で Windows について「大文字と小文字を区別しない」とある比べ方は、macOS でも同じ。

- 理由: macOS の既定のファイルシステム（APFS）は、大文字と小文字を区別しない。区別して比べると、`Target/` と `target/` のように同じディレクトリを別のものとみなし、出力先の保護をすり抜けうる。区別するボリュームでは、別のファイルを同じとみなして、読めるエラーで止まる側に倒れる。

C++ の標準ライブラリはコンパイラの既定（libc++）。`apple-clang` のフラグは `clang` と同じ形式で、`[build.clang]` の `flags` は `apple-clang` にも渡す（[設定ファイルの仕様](manifest.md)）。

macOS で `msvc`・`clang-cl`・`gcc` が選ばれたらエラー（終了コード 3）。Linux の `msvc` と同じく、選ぶときだけで、名前を書くだけなら受け付ける。

```text
error: `<名前>` is not available on macOS
help: use apple-clang or clang
```

- 理由: macOS の `gcc` は多くの場合 Apple Clang の別名で、GCC として扱うと別のコンパイラで黙ってビルドする。本物の GCC（Homebrew の `gcc-14` など）への対応は未実装で、必要になったときに加えればよいと考えている。

Linux と Windows で `apple-clang` が選ばれたら、同じ形のエラー（終了コード 3）。`help:` は、Linux では `use gcc or clang`、Windows では `use msvc, clang, clang-cl or gcc`。

clang-format と clang-tidy は Apple Clang に含まれないので、macOS の fmt・lint は LLVM を別に入れて使う（[開発ツールの仕様](dev-tools.md)）。LLVM の道具（`clang`・clang-format・clang-tidy）は、Linux と同じく `PATH` と `[toolchain.paths]` だけから探す。Homebrew の LLVM の場所（`$(brew --prefix llvm)/bin`）は探さない。

- 理由: 探す場所を OS ごとに増やすと、同じ `Cuno.toml` でもマシンの入れ方によって選ばれるものが変わる。見つからないときの `help:` が `PATH` への足し方を案内する（上記）。

## 言語規格

| | 最低サポート | `cuno new` の既定 |
|---|---|---|
| C++ | C++17 | C++20 |
| C | C11 | C17 |

`c-std` / `cxx-std` で指定した規格を、使用するコンパイラが受け付けない場合（例: cl 19.52 未満で `c++23`、cl 19.37 未満で `c23`、GCC 11 未満で `c++23`）はエラーにし、必要なコンパイラのバージョンを案内する。

確かめるのは書かれたキーと、パッケージの言語（[設定ファイルの仕様](manifest.md#package)。`c-std` だけなら C、それ以外は C++）の規格（書いていなければ既定）。書いていないもう一方の言語の既定は確かめない（その言語のソースがないことが多いため）。

依存の規格も、その依存の `Cuno.toml` の `c-std` / `cxx-std` で同じように確かめる（依存のソースはその規格でコンパイルするため。[依存ライブラリの仕様](dependencies.md#依存とともにビルドする)）。ヘッダだけのライブラリ（`[lib] kind = "header-only"`）の依存は確かめない。そのヘッダは使う側のソースの中で使う側の規格でコンパイルされ、その依存の規格でコンパイルするものがないため。

依存の規格を受け付けなければ、その依存の名前と `Cuno.toml` の場所を前に付けたエラーにする。

```text
error: `<名前>` (<パス>): <上のエラー>
```

cl は知らない `/std` を警告だけ出して無視するため、受け付けるかどうかはコンパイラのバージョンで判定する。

`c-std` / `cxx-std` と各コンパイラの規格フラグの対応は [ビルドの仕様](build.md#設定とフラグの対応) にある。

### コンパイラの最低バージョン

C++20 の指定を受け付けるものとする。

| コンパイラ | 最低バージョン |
|---|---|
| MSVC | VS 2019 16.11 以降（cl.exe 19.29 以降） |
| Clang | 17 以降、かつ Windows では使用する MSVC 標準ライブラリが受け付けるもの |
| GCC | 10 以降 |
| Apple Clang | 16 以降（Xcode 16 以降） |

理由: Clang を 17 以降とするのは、cuno が対応する Clang の最も古いバージョンとして、すべての OS で共通の下限を置くため。17 は VS 2022 17.10〜17.12 の標準ライブラリ（MSVC STL）が要求するバージョンで、それ以前の Clang を対象に含めない。また、GNU 形式の `clang` で C ランタイムの種類を指定する `-fms-runtime-lib` は Clang 16 以降でしか使えない（指定しないと既定が静的ランタイムになり、`runtime = "dynamic"` の既定と食い違う）。17 は下限であり、Windows では下の確認でさらに上がりうる。

Apple Clang を 16 以降とするのは、LLVM の Clang の下限（17）にそろえるため。Apple Clang 15 は LLVM 16 相当で、C++23 を指定しても `__cplusplus` が `202101L` になり、LLVM の Clang の `202302L` と食い違う。

**Windows では、MSVC 標準ライブラリ（MSVC STL）が受け付ける Clang であることも条件とする。** MSVC STL は自分の下限より古い Clang をエラー（STL1000）にし、その下限は Visual Studio の更新とともに上がる。固定の数値では表せないため、cuno は標準ライブラリ自身に確かめる。

- 理由: ヘッダの条件式を読んだり、MSVC のバージョンごとの対応表を cuno が持ったりすると、新しい Visual Studio で書き方やバージョンが変わったときに、使えない組み合わせを「問題なし」と判定しうる。試しのコンパイルは数十ミリ秒で、標準ライブラリの結果そのものを使える。

下限の例（MSVC STL の `yvals_core.h`）:

| 標準ライブラリ | Clang の下限 |
|---|---|
| VS 2022 17.0 | 12 |
| VS 2022 17.7 | 16 |
| VS 2022 17.10 | 17 |
| VS 2022 17.13 | 18 |
| VS 2022 17.14 | 19 |
| MSVC 14.51 | 20 |
| MSVC 14.52 | 22 |

**確認の方法**: `<yvals_core.h>` だけを含むファイルを、ビルドのコンパイルコマンドと同じ条件（同じ Clang、解決した Windows の環境、ターゲット `x86_64-pc-windows-msvc`、そしてビルドのコンパイルフラグのうち入力と出力の指定を除くすべて。言語規格、RTTI や例外の設定、インクルードパス、`defines`、利用者の `flags` を含む）で、**C++ として**構文チェックだけ行う（`clang-cl` は `/TP /Zs`、`clang` は `-x c++ -fsyntax-only`）。

- 理由: C++ として行うのは、C として扱うと標準ライブラリが別のエラー（STL1003）で止まるため。
- 理由: ビルドのフラグを渡すのは、MSVC STL の判定がフラグとマクロに左右されるため。`_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH` が定義されていれば STL1000 を出さず（利用者が意図的に許した組み合わせは、実際のビルドと同じく通す）、`rtti = false` で `_HAS_STATIC_RTTI=0` を定義したプロジェクトは `/GR-` なしでは別のエラーで止まる。一部のフラグだけを渡すと、実際のビルドとは違う判定になる。

ファイルはプロジェクトの外（一時ディレクトリ）に置き、コンパイラはビルドと同じくプロジェクトのルートで実行する（プロジェクトの外ではカレントディレクトリ）。

- 理由: `flags` の相対パスがビルドと同じ意味になるように。

**判定**: 終了コードが 0 でなく、標準出力・標準エラーのどちらかに `STL1000:` があれば、その組み合わせは使えない。必要な Clang のバージョンは、標準ライブラリのメッセージ `expected Clang <バージョン> or newer` の `<バージョン>` から取り、そのままの形で示す（`22` のことも `17.0.0` のこともある）。取り出せなければ、標準ライブラリのメッセージをそのまま `help:` に出す。

**判定できない場合**: STL1000 以外の理由で失敗したとき（ヘッダが見つからない、他の STL エラー等）、または 30 秒以内に終わらないときは、組み合わせの可否を判定できない。通ったとは扱わず、環境の問題としてコンパイラの出力を示す（終了コードは下と同じ）。

**clang-tidy にも同じ確認を適用する。** clang-tidy は compile_commands.json のコマンドで解析し、MSVC の標準ヘッダを読むので、古い clang-tidy は STL1000 で全ファイルの解析に失敗する。

方法: 同じファイルを、clang-tidy に `--checks=-*,readability-braces-around-statements`（チェックが 1 つもないと解析せずに止まるため、影響のない 1 つだけを有効にする）と、`--` に続けて、compile_commands.json がそのファイルに書くはずのコマンドを渡して解析させる。つまり `dev` プロファイルで `CUNO_TEST` を定義したコンパイルの条件に、MSVC / Windows SDK のインクルードパスと MSVC のバージョン（`-fms-compatibility-version`）を加え、clang 系のツールが読む形に書き換えたもの（[ビルドの仕様](build.md#出力)）。

- 理由: `cuno lint` は compile_commands.json のコマンドで clang-tidy を動かす。別の条件（たとえばビルドのプロファイル、`CUNO_TEST` なし、インクルードパスを環境変数の `INCLUDE` だけで渡すこと）で確かめると、`cuno doctor` が問題なしとした clang-tidy が、`cuno lint` では別のコマンドで解析して失敗しうる。

プロジェクトの `.clang-tidy` は読ませない。STL1000 は clang-tidy では標準出力に出る。判定は上と同じ。

compile_commands.json と違い、`--` の後のコマンドにはコンパイラのプログラム名がない。そのため、cl 形式のコマンド（MSVC、clang-cl）は `--driver-mode=cl` を付けて clang-cl のものとして読ませ、MSVC を選んだときはターゲット `x86_64-pc-windows-msvc` も渡す（cl の条件はターゲットを指定しないため）。

**どこで確認するか**:

| コマンド | 確認するもの | C のパッケージ（`[package]` に `c-std` だけ） |
|---|---|---|
| ビルド系コマンド | 選ばれた Clang | 行わない（C++ の標準ライブラリを使わないため）。ただし、パッケージの言語が C++ の依存（ヘッダだけのライブラリを除く）があれば、その依存の設定で行う（その依存のソースが C++ の標準ライブラリでコンパイルされるため） |
| `cuno lint` | clang-tidy | 行わない（解析するのはパッケージ自身のコードのため。C++ の依存があっても同じ）。ただし、ビルドするレシピの依存は、選ばれた Clang でビルド系コマンドと同じく行う（下記） |
| `cuno doctor`（プロジェクトの中・外） | 選ばれた Clang と clang-tidy | 選ばれた Clang はビルド系コマンドと同じ条件で行う。clang-tidy は行わない |

確認は、パッケージの言語が C++ のものごとに、その設定で行う。パッケージ自身（C++ のとき）と、コンパイルされる依存（依存の依存を含み、ヘッダだけのライブラリを除く）のうち C++ のものそれぞれ。言語が C のパッケージが持つ `.cpp` は、この確認の対象にならない。

- 理由: 依存のソースはその依存の設定（`[build]` のフラグや定義を含む）でコンパイルされるため、別のパッケージの設定で確かめると、ビルドと違う結果になる。

`cuno check` と `cuno lint` は依存をコンパイルしないので、依存の設定での確認は行わない。ただし、両方ともレシピの依存はビルドする（[依存ライブラリの仕様](dependencies.md#ビルド)）ので、レシピの依存はビルド系コマンドと同じく確かめる。

依存の設定での確認が失敗したときは、その依存の名前と `Cuno.toml` の場所を前に付けたエラーにする。

```text
error: `<名前>` (<パス>): <上のエラー>
```

GCC を選んだときは、どれも行わない。GCC は MSVC の標準ライブラリを使わないため。

選ばれていない Clang（MSVC を選んでいるときの Clang 等）は確認しない。

最低バージョンと上の確認は、`cuno doctor` とビルド系コマンドが同じ 1 つの判定を使う。`cuno doctor` は満たさない・判定できない場合に「問題あり」（終了コード 1）、ビルド系コマンドと `cuno lint` は処理の前にエラー（終了コード 3）にする。

拒否されたときの表示:

```text
error: clang 20.1.8 is not accepted by the MSVC standard library in use (STL1000)
help: install Clang 22 or newer, or select another compiler
```

clang-tidy の場合は次のとおり。

```text
error: clang-tidy 20.1.8 is not accepted by ...
help: install clang-tidy 22 or newer
```

cuno 内部および `Cuno.toml` の `[toolchain.version]`、出力メッセージでは、MSVC のバージョンを **cl.exe のバージョン**（例: `19.29`）で表す。Visual Studio の製品バージョン（例: `16.11`）は使わない。

## コンパイラ抽象化

コンパイラ系統ごとの差（検出、`Cuno.toml` 設定からフラグへの翻訳、依存ヘッダ情報の取得、診断出力の解釈）を **1 つのインターフェースの背後に閉じ込める**。

コンパイラの種類は 1 つの列挙（`CompilerKind`）で表し、種類ごとの決め方は、すべての種類を名前で指定する `match` に書く。新しいコンパイラは、種類を 1 つ足すと、決めるべき箇所がコンパイルエラーとして挙がる。他の開発者による追加を想定し、手順を下に書く。

`Cuno.toml` の `[build]` 設定（例: `warnings-as-errors = true`）を各系統のフラグ（`-Werror` / `/WX`）に翻訳する。

### コンパイラを追加する手順

GCC（MinGW-w64）を追加したときに要ったものの一覧。プルリクエストは、1 と 2、3 から 6、7 から 9 の 3 つ（と、その後の修正）に分けた。

- 理由: 種類を足すと 3 から 6 の `match` がまとめてコンパイルエラーになり、実際のコンパイラで動かすテストは、CI がそのコンパイラを入れていなければ CI で失敗するため、それぞれの中では分けられない。

1. **仕様を先に書く。** この文書に、探す場所と順、バージョンの読み方、選ぶ条件、最低バージョンを書く。
   - [ビルドの仕様](build.md#設定とフラグの対応) の表すべてに列を足し、どのフラグも実際のコンパイラで確かめる。
   - 表が決めない設定（ランタイムの選び方、`check` の方式、LTO）は、理由とともに書く。
2. **検出**（`cuno-toolchain`）。そのコンパイラの検出のモジュール（GCC は `gcc.rs`）を作る。
   - 探す順: `[toolchain.paths]` の設定、`PATH`、配布物の標準の場所。同じファイルは 1 つにまとめる。
   - バージョン、プレリリースか、ターゲット、ランタイムなど、選ぶ条件に要るものを、言語の設定によらない出力から読む（GCC は `-dumpfullversion`、`-dumpmachine`）。ビルドと同じ環境（GCC は自分のディレクトリを `PATH` に加え、コンパイラに渡さない環境変数を取り除く。[内部構成の仕様](architecture.md) の「子プログラムの環境」）と、プロジェクトのファイルを読まない作業ディレクトリで起動する。
   - 使うときだけ探す。そのコンパイラを選んだとき（`cuno-build` の `toolchain::ready`）と、`cuno doctor`・`cuno toolchain list` で呼び、ほかのコンパイラのビルドや `fmt`・`lint` では起動しない。
   - `[toolchain.paths]` の設定は、`cuno-manifest` の `Settings` の読み出し（GCC は `Settings::gcc_path`）で読む。`config.rs` の `Tool` にそのツールがあることを確かめ、設定の表のテストに足す。
3. **種類**（`cuno-toolchain` の `compiler.rs`）。`CompilerKind` に種類を、`CompilerKind::ALL` に同じ種類を足し、コンパイルエラーになった `match` の結果をすべて書く。新しい系統（`Family`）、書き方（`Syntax`）、ヘッダ依存の取り方（`Dependencies`）が要るなら足す。主な決め方:
   - 名前、最低バージョン、MSVC のツールセットと標準ライブラリを使うか、`check` をコンパイルで行うか、リンクに使うドライバ（GCC の C++ は `g++`）。
   - `cuno-manifest` の `CompilerName` との対応と、`[toolchain.version]` の置き場所（`Constraints::slot`）。
4. **選択**（`select.rs`）。`Found` に検出の結果を足し、`copy_of` で選ぶ条件を書く。
   - `[toolchain.paths]` に書いたものはそれだけを使い、使えなければ設定の名前を示したエラーにする。
   - 見つからないとき、使えるものがないときの `help:` に、入れ方を書く（`error.rs`）。
   - MSVC のツールセットを使わないコンパイラなら、Visual Studio が見つからなくてもビルドが止まらないこと（`toolchain::ready`）と、`cuno doctor` がそれを問題にしないことを確かめる。
5. **環境**（`prepare.rs`）。起動に要る環境を作る。
   - そのコンパイラが自分で読む環境変数は、コンパイラに渡さない環境変数の一覧（`cuno-core` の `Child::Compiler`）に足して取り除く。
   - コマンドの識別（変更の判定）に要るもの、つまり標準ヘッダのディレクトリ（`Prepared::include_dirs`）と、全プログラムにリンクするランタイムのファイルを、`Prepared` に持たせる。[ビルドの仕様](build.md#変更の判定) の、同じ名前のファイルの出現を見逃さないため。
6. **フラグ**（`flags/`）。`compile.rs`、`link.rs` の各行と、`library_files`（リンカが探すライブラリのファイル名を、探す順に）、色の指定、ヘッダ依存のファイル、規格を受け付けるバージョン（`check_edition`）。
   - clang 系のツールに渡すコマンド（`clang_tools.rs`）には、ターゲットと、ビルドが見るバージョンのマクロ（GCC は `-fgnuc-version`。どのバージョンをどのマクロで伝えるかは、`ToolContext::of` の、系統ごとの `match` で決める）を書く。
   - MSVC の標準ライブラリを使わないコンパイラでは、clang-tidy の標準ライブラリの確認（`toolchain::tidy_compile`）を行わない。
7. **テストのランタイム**（`cuno-build` の `headers/cuno/`）。テストの登録がそのコンパイラで動くか（`constructor` 属性か、MSVC の `.CRT$XCU` か）、通常ビルドがランタイムなしでリンクできるか、`long double` などの表示、そのコンパイラが知らない `#pragma` を確かめる。
8. **テスト。**
   - 各モジュールの単体テストの表に、そのコンパイラの行を足す。
   - `tests/support/compilers.rs` の `Compiler` に足し、探す場所を `CUNO_TEST_*` で変えられるようにする。
   - 実際のコンパイラで動かすテスト（`tests/compile_flags.rs`、`tests/examples.rs`、`tests/test_headers.rs`、`tests/lint.rs`）の対象に足し、そのコンパイラだけのテスト（GCC は `tests/gcc.rs`）で、`cuno new` から `lint` までを通す。
   - 例の `examples/cpp/per-compiler-flags` に、そのコンパイラの `[build.<compiler>]` を足す。
   - ASCII でないパスで試す。プロジェクトのディレクトリ、ソース、実行ファイルの名前、一時ディレクトリを ASCII 以外の文字で名付け、そのコンパイラが起動するプログラム（コンパイラの本体、アセンブラ、リンカなど）がそれを開けるか、開けないものを cuno がビルドの前に拒むかを、そのコンパイラだけのテストで確かめる（GCC は `tests/gcc.rs` の `paths_that_are_not_ascii_build_or_are_refused`）。
     - ANSI コードページがその文字を持つ Windows（日本語版の CP932）と、持たない Windows（英語版の CP1252。CI の Windows はこちら）の両方で通す。
     - 理由: GCC では、プロジェクトのディレクトリ名による失敗はレビューで、一時ディレクトリによる失敗は CI で初めて見つかった。後者は CP932 の手元では通り、CP1252 の CI で失敗した（[MinGW（GCC）](#mingwgcc) の「ASCII でないパス」）。
9. **CI。** `.github/workflows/ci.yml` の test ジョブで、そのコンパイラを、利用者が入れる場所に入れる。見つからなければテストは失敗する。
10. **文書。** [コマンドの仕様](commands.md) と [設定ファイルの仕様](manifest.md) の、コンパイラの名前の一覧に足す。

## Windows での環境解決

利用者が Developer Command Prompt を開かなくても MSVC を使えること。Visual Studio（または Build Tools）の場所と、必要な環境（環境変数等）は cuno が自動で解決する。

**Clang（`clang` / `clang-cl`）にも同じ解決を適用する**。

- 理由: Windows の Clang も MSVC のヘッダ・ライブラリ・Windows SDK を使うため。

Visual Studio / Build Tools が見つからない場合は、Clang を選んでいてもエラーにし、`cuno doctor` と同じ案内を出す。

### 解決の方法

**環境は、ツールセットと Windows SDK のディレクトリから cuno が組み立てる。** `vcvars64.bat` は実行しない。

- 理由: `vcvars64.bat` の実行は 1 回あたり約 1.75 秒かかり、その出力はコンソールのコードページ（日本語版 Windows では CP932）で、正しく復号しないと日本語のパスで黙って壊れる。組み立ては 10 ミリ秒程度で、文字コードの問題がない。ディレクトリの構成は Visual Studio 2017 から変わっておらず、cuno のテストが `vcvars64.bat` の結果と照合して、構成の変化を CI で検出する。

Windows SDK の場所: レジストリの `HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots` の `KitsRoot10`、次に `%ProgramFiles(x86)%\Windows Kits\10` の順に探し、使えるバージョンがある最初の場所を使う（レジストリの値が古く、そこに SDK が残っていない場合があるため）。絶対パスでない場所は探さない。

Windows SDK のバージョン: `Include\<バージョン>` のうち、`um\windows.h`、`ucrt\stdio.h`、`Lib\<バージョン>\um\x64`、`Lib\<バージョン>\ucrt\x64` がすべてあるものの最新（バージョンは数値として比べ、数値でない名前のディレクトリはバージョンとして扱わない）。

- 理由: 一部だけ入ったバージョンを選ぶと、後でヘッダやライブラリが見つからないエラーになるため。

組み立てる値（`<MSVC>` は MSVC のツールセットのディレクトリ、`<SDK>` は SDK の場所、`<バージョン>` は SDK のバージョン）:

| 変数 | 値 |
|---|---|
| `INCLUDE` | `<MSVC>\include`、Visual Studio の `VC\Auxiliary\VS\include`（あれば）、`<SDK>\Include\<バージョン>\` の `ucrt` / `um` / `shared` / `winrt` / `cppwinrt` |
| `LIB` | `<MSVC>\lib\x64`、`<SDK>\Lib\<バージョン>\ucrt\x64`、`<SDK>\Lib\<バージョン>\um\x64` |
| `LIBPATH` | `<MSVC>\lib\x64` |
| `PATH`（先頭に足す） | `<MSVC>\bin\Hostx64\x64`、`<SDK>\bin\<バージョン>\x64` |

**コンパイラやリンカが自分で読む環境変数は渡さない。** 次の変数は、ビルド、標準ライブラリの確認、`cuno doctor`、GCC と LLVM の検出の環境から取り除く。

| 変数 | 内容 |
|---|---|
| `CL` / `_CL_` | cl.exe と clang-cl のオプション |
| `LINK` / `_LINK_` | link.exe と lld-link のオプション |
| `CCC_OVERRIDE_OPTIONS` | clang と clang-cl が自分のコマンドラインに加える編集 |
| `CPATH` / `C_INCLUDE_PATH` / `CPLUS_INCLUDE_PATH` | Clang と GCC のインクルードパス |
| `LIBRARY_PATH` / `GCC_EXEC_PREFIX` / `COMPILER_PATH` | GCC がライブラリと自分のプログラムを探す場所 |
| `DEPENDENCIES_OUTPUT` / `SUNPRO_DEPENDENCIES` | GCC が書くもう 1 つのヘッダ依存のファイル |
| `GCC_COMPARE_DEBUG` | GCC が `-fcompare-debug` を加える |

ビルド系コマンドは、設定されていたものを 1 つずつ警告する。

```text
warning: CL is set in the environment and is not used
help: write the flags in Cuno.toml
```

- 理由: これらはコマンドラインに現れずにフラグを足すため、`Cuno.toml` と違うフラグで黙ってビルドし、成功と報告することになる（例: `_CL_=-DNDEBUG` で dev プロファイルにも `NDEBUG` が定義される）。`-v` の表示にも出ない。エラーにしないのは、全体に `CL=/MP` などを設定している利用者が、cuno を使うたびに消さずに済むように。
- 理由: LLVM の検出から取り除くのは、`CCC_OVERRIDE_OPTIONS` が `--version` と `/?` の出力（ターゲット・バージョン・cl 形式かどうか）を変え、使える clang を使えないと判定してしまうため。

`SOURCE_DATE_EPOCH`（GCC と Clang が `__DATE__`・`__TIME__` をその時刻にする）は渡す。

- 理由: フラグを足すものではなく、再現できるビルドのために利用者が意図して設定するもの。

**Developer Command Prompt の変数は取り除く。** `VSINSTALLDIR`、`VCINSTALLDIR`、`VCToolsInstallDir`、`EXTERNAL_INCLUDE`、`WindowsSdkDir`、`WindowsSDKVersion`、`UniversalCRTSdkDir`、`UCRTVersion`。

- 理由: clang / clang-cl はこれらからツールセットとリンカーを探すため、別の Visual Studio の Developer Command Prompt から cuno を実行すると、cuno が選んだものと違うツールセットで成功してしまう。

`vcvars64.bat` が設定するもののうち、次は設定しない（使えばエラーで分かる）。

- .NET Framework SDK（`NETFXSDK`）のヘッダとライブラリ（`metahost.h`、`mscoree.lib` など）。
- C++/CLI（`/clr`）と C++/CX（`/ZW`）のための `LIBPATH` の項目。

Windows SDK が見つからない場合はエラー（終了コード 3）にし、Build Tools の Windows SDK の入れ方を案内する。

### Windows の Clang は MSVC 互換で動かす

`clang` / `clang-cl` とも、ターゲットは `x86_64-pc-windows-msvc`（MSVC と同じ ABI）。MSVC でビルドしたライブラリと混ぜてリンクできる。

MinGW 系の Clang は対象外。

### リンカ

| コンパイラ | リンカ | 理由 |
|---|---|---|
| `msvc` | `link.exe` | MSVC 標準 |
| `clang` / `clang-cl` | `lld-link`（LLVM 同梱） | `link.exe` より高速 |

**`%` を含むディレクトリ。** Windows の `lld-link` と、clang・clang-cl のライブラリを作る `llvm-lib` は、書き出すファイルのディレクトリに `%` があると、そのファイルを作れずに失敗する（LLVM は、出力のパスの `%` をすべて乱数の文字に置き換えた一時ファイルに書いてから名前を変えるため、ディレクトリの `%` が置き換わると、ないディレクトリに書こうとする）。ファイル名だけの `%` は、置き換わっても同じディレクトリなので書ける。cuno は、次のように扱う。

- clang・clang-cl に渡す出力のパスは、プロジェクトの中にあれば、プロジェクトのルートからの相対パスで書く（コンパイルとリンクはルートで実行する）。`%` がプロジェクトより上のディレクトリにあるだけなら、ビルドできる。
- それでも、リンクかライブラリの作成で書くファイルのディレクトリに `%` が残る場合（出力先が `%` を含むディレクトリの中にある場合）は、コンパイルの前にエラー（終了コード 3）にし、そのファイルのパスを示す。リンクもライブラリの作成もしないビルド（`cuno check`、ヘッダだけのライブラリ）は断らない。

  ```text
  error: the build would write <パス>, which holds `%`, which LLVM's linker and archiver cannot write
  help: build into a directory whose path has no `%` (--target-dir, CUNO_TARGET_DIR or [build] target-dir), or build with msvc
  ```

## 検出

PATH、Visual Studio のインストール先（vswhere）、LLVM の標準インストール先、環境変数から探す。`cuno toolchain list` で検出したコンパイラを一覧表示する。

**`PATH` からプログラムを探すときは、どのプログラムでも同じ規則による**（コンパイラと LLVM の道具、依存の取得に使う curl・unzip・git、カスタムルールのコマンド）。

- `PATH` の各ディレクトリのうち、絶対パスのものだけを、書かれた順に見る（[LLVM の探し方](#llvmclang--clang-cl--clang-format--clang-tidy)）。
- Windows 以外では、実行権限のないファイルは、名前が同じでも飛ばして次を見る。シェルと同じく、実行できない同じ名前のファイルが `PATH` の前にあっても、後ろにある本物を使う。実行ビットは誰のものでも 1 つ立っていればよく、自分が実行できるかまでは確かめない。ディレクトリは対象外。Windows には実行権限がないので、ファイルであればよい。
  - 理由: 飛ばさないと、実行できないファイルを選んで起動に失敗し（`Permission denied`）、後ろにある本物が使われない。
- 名前に `.exe` を足すのは Windows だけ。どの名前で探すかは、プログラムごとに決める（コンパイラは `gcc.exe` など、カスタムルールは [ビルドの仕様](build.md#カスタムルール)）。

**検出と確認のために cuno が実行するツールは、30 秒以内に終わらなければ打ち切る**（vswhere、cl.exe のバージョンの読み取り、各ツールの `--version`、標準ライブラリの試しのコンパイル）。打ち切ったツールは止め、実行に失敗したものとして扱う（成功とは扱わない）。

- 理由: ウイルス対策のスキャンや壊れたインストールでツールが固まると、cuno ごと止まるため。普段は 1 秒もかからないので、30 秒は初回起動が遅い環境でも正常なツールを誤って打ち切らない長さとして、試しのコンパイルと同じ値に揃える。

### Visual Studio / Build Tools

**vswhere だけで探す。** `%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe` を `-all -products * -prerelease -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -utf8 -format json` で実行し、C++ の x64 ツールを含むインストールをすべて得る。

- 理由: vswhere は Visual Studio 2017 以降と Build Tools に必ず付き、インストール先を正しく知っている唯一の方法。`-utf8 -format json` で、コンソールのコードページ（日本語版 Windows では CP932）に左右されずに読める。

各インストールの MSVC ツールセットは、`VC\Tools\MSVC\<バージョン>` のうち `bin\Hostx64\x64\cl.exe` があるもの。既定のツールセットは `VC\Auxiliary\Build\Microsoft.VCToolsVersion.default.txt` に書かれたバージョン。

**cl.exe のバージョンは、cl.exe を引数なしで実行し、その表示の最初の `<数>.<数>.<数>` から読む。** ツールセットのフォルダ名（例: `14.52.37025`）は cl.exe のバージョン（例: `19.52.37029`）と一致しないので使わない。

- 理由: 表示の言語（日本語版の Visual Studio を含む）に関係なく、数字の部分は同じだから。

このとき環境変数 `CL` / `_CL_` は渡さない。

- 理由: cl.exe はこれらからオプションを読み、利用者が `CL=/nologo` を設定していると表示が出なくなるため。

バージョンを読めない cl.exe のツールセットは使えないものとして除き、ほかのツールセットの検出は続ける。使えるツールセットが 1 つもなければエラーにする。

**ビルド系コマンド（`build` / `run` / `check` / `test`）は、vswhere と cl.exe の表示を出力先に覚えておき、次のビルドで変わっていなければ実行し直さない。** 覚えるのは成功した実行の表示だけで、出力先の直下の `.cuno-msvc` に書く。

- vswhere の表示は、vswhere.exe のサイズと更新日時、`%ProgramData%\Microsoft\VisualStudio\Packages\_Instances` の中のディレクトリの一覧、それぞれの `state.json` のサイズと更新日時が、覚えたときとすべて同じときだけ使う。この場所がないか読めないときは覚えず、毎回 vswhere を実行する。
- cl.exe の表示は、その cl.exe のパス・サイズ・更新日時が、覚えたときと同じときだけ使う。
- 覚えたときと cuno のバージョンが違うときは、どれも使わない。ファイルがない・読めない・壊れているときは、何も覚えていないものとして扱う。
- 書くのは、ビルドが出力先を cuno のものとして使い始めた（`.cuno-target` がある）ときだけ（[ビルドの仕様](build.md#出力先ディレクトリ)）。書けなくてもエラーにしない。
- ほかのコマンド（`cuno toolchain`、`cuno metadata`、`fmt`、`lint`、`ide` など）は、覚えた表示を使わず、毎回実行する。
- 理由: 何もしないビルドの時間のうち、約 50 ms をこの 2 つの実行が占めるため。cl.exe のバージョンは変更の判定に使うので（[ビルドの仕様](build.md#変更の判定)）、古い表示を使うと、コンパイラを更新しても古いオブジェクトを最新とみなしてしまう。そこで、Visual Studio の追加・更新・削除と cl.exe の入れ替えで必ず変わるものだけを比べる。`_Instances` は Visual Studio のインストーラーが書く場所で、文書化されていないので、見つからなければ覚えない側に倒す。
- clang の `--version` は覚えない。理由: scoop などの中継ぎのプログラム（shim）は、中身のコンパイラが更新されても自身は変わらないので、比べるものがないため。
- 覚えた表示を疑うときは、`cuno clean` で出力先ごと消せる。

プレビュー版と、不完全なインストール（vswhere が complete / launchable と報告しないもの。セットアップのエラーや再起動待ち）も検出はする（`cuno doctor` で示せるように）。選ぶかどうかは「選択」が決め、どちらも選ばない。vswhere がこれらの情報を返さない場合は、プレビュー・不完全として扱う。

C++ の x64 ツールを含むインストールが 1 つもない、または vswhere がない場合はエラー（終了コード 3）にし、Build Tools の「C++ によるデスクトップ開発」ワークロードの入れ方を案内する。

### LLVM（clang / clang-cl / clang-format / clang-tidy）

4 つのツールそれぞれについて、次の順に探し、見つかったものをすべて記録する。

1. `[toolchain.paths]` に書いたパス（[設定ファイルの仕様](manifest.md)）
2. `PATH` の各ディレクトリ（絶対パスのものだけ。空や相対の項目は cuno の作業ディレクトリ（多くはプロジェクト）を指してしまい、そこにツールと同じ名前のファイルがあると使われるため、探さない）
3. Windows では `%ProgramFiles%\LLVM\bin`（LLVM の公式インストーラーの既定の場所）
4. Windows では、検出した各 Visual Studio の `VC\Tools\Llvm\x64\bin`（Visual Studio に同梱された Clang）

同じファイルを複数の場所から見つけた場合は 1 つとして扱う。

**バージョンは、ツールを `--version` 付きで実行した表示から読む。** `version` を含む行の、`version` の後の最初の `<数>.<数>.<数>`（`clang version 22.1.8`、clang-tidy は `LLVM version 22.1.8`）。後の行の数字（インストール先のパスなど）は読まない。

- 数字の直後に続く文字がある場合（`19.1.0-rc1`、`23.0.0git`）はプレリリースとして記録する。
- `Target:` の行があれば、その既定のターゲット（`x86_64-pc-windows-msvc` など）を記録する。
- 起動できない、またはエラーで終了したツールは「実行に失敗した」と記録し、バージョンを読まない。バージョンの行がないものは「バージョンなし」と記録する。いずれも一覧には残す（`cuno doctor` で示せるように）。

複数見つかった場合にどれを使うかは「選択」が決める。選ぶのは、実行でき、プレリリースでなく、Windows では既定のターゲットが MSVC（`*-windows-msvc`）、Linux では x86_64 の Linux（[Linux](#linux)）のもののうち、バージョンの条件を満たす最新のもの（MinGW 向けの Clang は MSVC と混ぜてリンクできないため。並びはこの探索順を保つ）。

- clang-format と clang-tidy は既定のターゲットを問わない（clang-tidy は表示しない）。

**`[toolchain.paths]` にパスを書いたツールは、そのファイルだけを使う。** ほかに見つかったものが新しくても使わない。

- 理由: 書いたものの代わりに黙って別のツールを使うと、ユーザーが指定したのとは違うツールでビルドや lint をして成功と報告することになる。

書いたパスにファイルがない場合、または書いたツールが上の条件を満たさない（実行できない、バージョンを表示しない、プレリリース、MSVC 向けでない Clang、バージョンの条件を満たさない）場合はエラー（終了コード 3、`cuno doctor` では問題）にし、その設定と理由を示す。

書いたファイルが、キーとは別の LLVM のツールである場合も同じくエラーにする（例: `clang` に clang-cl のパス）。見分け方は次のとおり。

- clang-format は `--version` の出力が `clang-format version` を含み、clang と clang-cl は `clang version` を含む。どちらも含まず、`LLVM (http://llvm.org` か `LLVM version`（配布元の名前が前に付いた `Ubuntu LLVM version` など）を含むものは clang-tidy。`--version` は 1 回だけ実行し、その出力でツールの種類とバージョンの両方を読む。
- clang と clang-cl は、中身が同じ実行ファイルで、ファイル名によって振る舞いが決まるため、`--version` では見分けられない。書いたパスを `/?` を付けて実行し、成功して `OVERVIEW:` で始まる出力を返せば clang-cl、そうでなければ clang とみなす。

理由: clang の代わりに clang-cl を（またはその逆を）使うと、もう一方の形式のフラグを渡すことになり、設定を指さないエラーで失敗するか、別の意味のフラグのままコンパイルして成功と報告する。名前ではなく実際の振る舞いで見分けるのは、別の名前のラッパー（`ccache` など）を誤って弾かないため。検出で見つけたツールは、名前で探しているため確かめない。

ツールが見つからないこと自体は、検出ではエラーにしない。使うときに必要かどうかを決めるのは各コマンド（`cuno doctor`、`cuno fmt` / `cuno lint`、ビルド系コマンド）。

**各コマンドは、使うコンパイラとツールだけを探して実行する。**

| コマンド | 探して実行するもの |
|---|---|
| ビルド系コマンド（`build` / `run` / `check` / `test` / `bench`）、`cuno metadata` | 選ばれたコンパイラ（Windows の clang / clang-cl は、それに加えてツールセットを借りる Visual Studio） |
| `cuno fmt` | clang-format |
| `cuno lint` | 選ばれたコンパイラと clang-tidy |
| `cuno doctor`、`cuno toolchain list` | その OS で探すものすべて（macOS の GCC のように、その OS では探さないものは除く） |

`[toolchain.paths]` に書いたパスも、そのツールを探すコマンドでだけ確かめる。たとえば MSVC でビルドするとき、書いた clang-tidy のパスにファイルがなくてもビルドはエラーにしない（`cuno lint` と `cuno doctor` でエラーになる）。

- 理由: 使わないツールまで `--version` で実行すると、すべて最新でコンパイルするものがないビルドでも、Windows で 200 ms ほどかかる（#893）。使わないツールの設定の誤りで、そのツールを使わないコマンドを止めないため。

### MinGW（GCC）

GCC（`gcc` と `g++`）を、次の順に探し、見つかったものをすべて記録する。

1. `[toolchain.paths] gcc` に書いたパス（[設定ファイルの仕様](manifest.md)）
2. `PATH` の各ディレクトリ（LLVM と同じく、絶対パスのものだけ）
3. Windows では MSYS2 の標準の場所（`C:\msys64\ucrt64\bin`、`C:\msys64\mingw64\bin` の順）

理由: MSYS2 を入れただけで、`PATH` を設定しなくても使えるようにする。LLVM の公式インストーラーの場所を探すのと同じ考え方。

同じファイルを複数の場所から見つけた場合は 1 つとして扱う。

見つけた GCC ごとに、次を記録する。いずれも言語の設定によらない出力から読む。

- バージョン: `-dumpfullversion` の表示（`14.2.0`）。
- プレリリースか: `--version` の 1 行目が `experimental` または `prerelease` を含むか。
- ターゲット: `-dumpmachine` の表示（`x86_64-w64-mingw32`）。
- C ランタイムが UCRT か: MinGW-w64 のヘッダー `_mingw.h` を読んだ後のマクロに `_UCRT` があるか（`-dM -E -include _mingw.h` で空の入力を前処理した表示）。`_UCRT` はコンパイラが定義するのではなく、`_mingw.h` が定義する。

理由: `--version` の 1 行目の最初の数字は、配布元が付けた名前の中の数字（`gcc (Buildroot 2023.02.1) 12.3.0` の `2023.02.1`）のことがある。`-v` の `gcc version` の行は、言語の設定によって訳される。

GCC は、その GCC のあるディレクトリを `PATH` の先頭に加えた環境で起動する。変えるのは cuno が起動する GCC の環境だけで、利用者やシステムの `PATH` は変えない。

- 理由: GCC の本体（`cc1`）は、同じディレクトリにある DLL を使う。そのディレクトリが `PATH` にないと、前処理もコンパイルも、何も表示せずに失敗する（MSYS2 は、標準では `PATH` を変えない）。

これらを調べるとき、GCC は、その GCC のあるディレクトリを作業ディレクトリにして起動する。

- 理由: `-include` は、作業ディレクトリを最初に探す。プロジェクトのディレクトリで起動すると、プロジェクトにある `_mingw.h` が GCC のものの代わりに読まれ、C ランタイムの判定が変わる。

検出でも、ビルドと同じく、コンパイラが自分で読む環境変数（[Windows での環境解決](#windows-での環境解決)）を取り除いた環境で起動する。

- 理由: `CPATH` などが別の `_mingw.h` を指していると、UCRT の GCC を MSVCRT と判定し、入っている GCC を入れるよう案内してしまう。`GCC_EXEC_PREFIX` や `COMPILER_PATH` があると、ビルドとは別の `cc1` で調べることになる。

前処理（`-dM -E`）が失敗した GCC は、実行できないものとして扱う。MSVCRT とは扱わない。

- 理由: 前処理できない GCC はビルドもできない。MSVCRT として扱うと、UCRT の GCC を入れている利用者に、UCRT の GCC を入れるよう案内してしまう。

`--version` の 1 行目が `clang version` を含むもの（`gcc -> clang` のシンボリックリンクなど、`gcc` という名前の Clang）は GCC ではないものとして、`it is clang, not gcc` という理由を添えて候補から外す。`-dumpfullversion` の応答によらない。

- 理由: `gcc` という名前の Clang は `-dumpfullversion` に何も表示しない（Ubuntu の Clang 18。`no input files` と出して成功で終わる）ので、そのままでは「バージョンを表示しない」と、事実と違う理由で外すことになる。表示したとしても、それは Clang のバージョンで、GCC として選ぶと GCC 用のフラグで Clang を動かす。

複数見つかった場合にどれを使うかは、LLVM と同じく「選択」が決める。選ぶのは、実行でき、プレリリースでなく、ターゲットが `x86_64-w64-mingw32` で、C ランタイムが UCRT のもののうち、バージョンの条件を満たす最新のもの。

C ランタイムが MSVCRT の GCC（MSYS2 の mingw64、古い配布物など）は使わない。それしか見つからない場合はエラー（終了コード 3）にし、UCRT の GCC（MSYS2 の ucrt64）を入れるよう案内する。

- 理由: UCRT は Windows 10 以降の標準の C ランタイムで、MSVC も使う。MSVCRT の GCC と UCRT の GCC は同じターゲットを名乗るため、区別せずに新しいものを選ぶと、どちらのランタイムの実行ファイルができるかが、その時に入っている GCC 次第になる。

GCC を探すのは、GCC を使うとき（GCC を選ぶとき）と、すべてを示すとき（`cuno doctor`、`cuno toolchain list`）だけ。MSVC や Clang でのビルド、`cuno fmt`、`cuno lint` では GCC を起動しない。

`g++` は、使う `gcc` と同じディレクトリのものを使う。`g++` の場所を別に書く設定はない。

選んだ GCC には、ビルドの前に、インクルードのディレクトリ（`-E -v -x c++` で空の入力を前処理したときの `#include <...> search starts here:` と `End of search list.` の間）と、ライブラリのディレクトリ（`-print-search-dirs` の `libraries: =` の行）を尋ねる。言語の設定は `LC_ALL=C` にし、その GCC のディレクトリで起動する。どちらかが読めなければエラー（終了コード 3）にする。

- 理由: 変更の判定は、これらを MSVC の `INCLUDE` と同じように使う（[ビルドの仕様](build.md#変更の判定)）。知らないままでは、プロジェクトに置いた `sys/stat.h` が GCC の `sys/stat.h` の代わりに読まれるようになっても気づかず、古いコードのまま成功と報告する。

ビルド（コンパイルとリンク）でも、GCC は、そのディレクトリを `PATH` の先頭に加えた環境で起動する（理由は上と同じ）。作った実行ファイルを `cuno run` などで実行する環境には加えない。

- 理由: 加えると、作った実行ファイルが GCC の DLL を必要としても cuno の中では動いてしまい、外で起動しないことに気づけない（[ビルドの仕様](build.md#理由)）。

**ASCII でないパス。** MSYS2 の GCC は、`gcc` とコンパイラの本体（`cc1`）が UTF-8 で動き、アセンブラ（`as`）とリンカ（`ld`）は ANSI コードページ（日本語版の Windows では CP932）で動く。`gcc` が渡す UTF-8 のパスを `as` と `ld` は別の文字として読むため、ASCII でないパスのファイルを開けない（日本語の名前のディレクトリ、日本語のユーザー名の一時ディレクトリ）。cuno は、次のように扱う。

- コンパイルに `-pipe` を付ける。GCC は、付けないと、アセンブリを一時ディレクトリのファイルに書いて `as` に渡すため、一時ディレクトリが ASCII でないと（日本語のユーザー名で起きる）、どのコンパイルも失敗する。
- GCC に渡すパスのうち、`as` と `ld` が開くもの（オブジェクト、実行ファイル、`lib-dirs`）は、プロジェクトの中にあれば、プロジェクトのルートからの相対パスで書く（GCC はルートで実行する）。プロジェクトのディレクトリ名が ASCII でなくても、ビルドできるようにするため。
- 出力先の中のファイル名は、ASCII でない文字を書き換える（[ビルドの仕様](build.md#出力先ディレクトリ)）。ソースやテストの名前が ASCII でなくても、ビルドできるようにするため。
- それでも `as` や `ld` に ASCII でないパスを渡すことになる場合は、コンパイルの前にエラー（終了コード 3）にし、そのパスを示す。
  - 出力先のパスが、プロジェクトの中ならルートからの相対で書いても、外ならそのままで、ASCII でない:

    ```text
    error: the target directory <パス> is not ASCII, which MinGW's assembler and linker cannot open
    help: build into a directory whose path is ASCII (--target-dir, CUNO_TARGET_DIR or [build] target-dir)
    ```

  - `lib-dirs` のディレクトリのパスが、プロジェクトのルートからの相対で書いても ASCII でない。リンクするとき（`cuno check` 以外）だけ:

    ```text
    error: `lib-dirs` names <パス>, which is not ASCII, which MinGW's linker cannot open
    help: move the libraries to a directory whose path is ASCII
    ```

  - `src/bin/` のファイル名から付く実行ファイルの名前が ASCII でない。プログラムをリンクするとき（`cuno build`、`cuno run`）だけ。`<パス>` はそのファイル。実行ファイルの名前は利用者が使うものなので、書き換えはしない:

    ```text
    error: <パス> names an executable that is not ASCII, which MinGW's linker cannot write
    help: rename the file to an ASCII name, or list it in [[bin]] with an ASCII name
    ```

  - リンクするとき、一時ディレクトリ（下記）が ASCII でなく、ASCII の短い名前もなく、LTO を使うか、そのパスを ANSI コードページで表せない:

    ```text
    error: the temporary directory <パス> is not ASCII and has no short name, which GCC's linker cannot use
    help: set TMP and TEMP to a directory whose path is ASCII
    ```

- **一時ディレクトリ。** GCC が使う一時ディレクトリは、Windows が決めるとおり、`TMP`、なければ `TEMP`、なければ `USERPROFILE`。GCC のリンクは、そこにファイルを作り（`collect2` は ANSI コードページで動く）、LTO のリンクと長いリンクは、そのファイルを `ld` に渡す。
  - そのため、一時ディレクトリのパスが ASCII でないとき、cuno は、その短い名前（8.3 形式。ASCII のもの）を `TMP` と `TEMP` にして GCC を起動する。短い名前は、ボリュームが作る設定のとき（システムのドライブでは通常そう）にある。
  - 短い名前がないとき、ANSI コードページで表せるパス（日本語版の Windows の日本語の名前）なら、普通のリンクは通るのでそのまま起動する。ただし、リンクのコマンドラインがとても長い（3 万文字ほど）と、GCC は引数をその一時ディレクトリのファイルに書いて `ld` に渡すため、`ld` の、文字化けしたパスのエラーで失敗する。前もって確かめる確実な方法がないため、cuno は止めない。

理由: 黙って失敗させると、GCC のアセンブラの、文字化けしたパスのエラーだけが出る。ソースの名前が ASCII でない場合は、`as` が文字化けした名前でオブジェクトを書き、cuno が記録したオブジェクトがいつまでもないため、何も変えなくても毎回コンパイルとリンクをし直す。

GCC は MSVC のツールセットを使わないため、GCC を選んでも Visual Studio は要らない。MSVC の環境（`INCLUDE`、`LIB`、`LIBPATH`）も組み立てない。

`[toolchain.paths] gcc` に書いた場合は、LLVM と同じく、そのファイルだけを使い、条件を満たさなければエラー（終了コード 3）にする。

## 選択

優先順位（上ほど優先）:

1. コマンド引数 `--compiler`
2. 環境変数 `CUNO_COMPILER`
3. プロジェクト単位の `.cuno/config.toml`
4. `Cuno.toml` の `[toolchain]`
5. ユーザー単位の `<管理ディレクトリ>/config.toml`
6. 自動選択

プロジェクトで決めた設定（`Cuno.toml`）は、個人の全体設定（ユーザー単位の config）より優先する。

プロジェクトの外（`cuno doctor` をプロジェクトの外で実行した場合など）では、プロジェクトの層（`.cuno/config.toml` と `Cuno.toml` の `[toolchain]`）がないので、`--compiler` → `CUNO_COMPILER` → ユーザー単位の config → 自動選択 の順で選ぶ。

- 理由: 新しいプロジェクトで `cuno build` したときに使われるコンパイラと一致させるため。自動選択だけを見ると、ユーザー単位の config で clang を選んでいる人に MSVC を診断して「問題なし」と返し、その後のビルドが失敗しうる。

知らないコンパイラの名前が選ばれた場合はエラー（終了コード 3）。警告して別のコンパイラでビルドすることはしない。

- 理由: 黙って別のコンパイラでビルドされるのを防ぐため。

自動選択の既定: Windows は MSVC、Linux は GCC、macOS は Apple Clang（`apple-clang`）。

Windows で Visual Studio / Build Tools が見つからない場合はエラーにする（Clang も Visual Studio を必要とするため、Clang への切り替えでは解決しない）。

**同じコンパイラが複数バージョン入っている場合**は、バージョン制約を満たすもののうち最新を選ぶ。プレビュー版は選ばない。

**Windows で clang / clang-cl を選んだ場合も、MSVC のツールセットを 1 つ使う**（ヘッダ・ライブラリと環境の解決のため）。使うのは、完全でプレビュー版でない Visual Studio のツールセットのうち cl.exe が最新のもの。MSVC のバージョン制約は MSVC を選んだときだけ見る（[設定ファイルの仕様](manifest.md)）。

## バージョン固定

`Cuno.toml` の `[toolchain.version]` に、コンパイラごとの範囲または厳密なバージョンを書く（[設定ファイルの仕様](manifest.md)）。

実際に使用するコンパイラの制約だけを確認する。満たさない場合はエラーにし、対処法を案内する。

rust-toolchain.toml のような別ファイルは作らない（設定ファイルを増やさない方針）。

## 自動インストール

コンパイラの自動インストールは未実装。方式は次のように考えている。

| コンパイラ | 方式 |
|---|---|
| LLVM / Clang | 公式配布物をダウンロードし、cuno の管理下に置く |
| MinGW（GCC） | 同上 |
| MSVC | ライセンス上 cuno からは再配布できない。公式 Build Tools インストーラを必要な構成で起動する |

## クロスコンパイル

クロスコンパイルは未実装。今はターゲットが常にビルドするマシンと同じで、`--target` オプションは予約のみ（[コマンドの仕様](commands.md)）。次の形を考えている。

- `--target <ターゲット>` で指定する。名前は Rust / LLVM の表記に合わせる（例: `x86_64-pc-windows-msvc`、`aarch64-linux-android`、`wasm32-unknown-emscripten`）。
- 各環境のツール（Android NDK、Emscripten 等）の場所は `.cuno/config.toml` に書くか、自動検出する。
- ビルドスクリプト（未実装）は Lua で書くため、ビルドするマシン用のコンパイラは要らない。

## 未決

- 対応するターゲットの一覧と、各環境のツールの検出方法
