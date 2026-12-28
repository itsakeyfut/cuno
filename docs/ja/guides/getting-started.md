# はじめに

このページでは、cuno を入れて、最初のプログラムを作り、ビルドして実行し、テストするところまでを案内します。使うコマンドは `cuno new`、`cuno run`、`cuno test` の 3 つです。

## cuno とは

cuno は、C と C++ のビルド・実行・テスト・整形・静的解析を、1 つの `Cuno.toml` から行うツールです。MSVC、Clang、GCC のどれを使っても、同じ `Cuno.toml` から同じ意味のフラグを作ります。CMake や Ninja は要らず、cuno が自分でコンパイラを呼びます（[コンセプト](../concept.md)、[ビルドの仕様](../specs/build.md#ビルドエンジン)）。

CMake では、`CMakeLists.txt` を書き、構成してからビルドし、できたものを探して実行します。

```sh
cmake -S . -B build -G Ninja
cmake --build build
./build/hello
```

cuno では、これが 1 行になります。

```sh
cuno run
```

Windows で MSVC を使うときも、Developer Command Prompt を開く必要はありません。Visual Studio の場所と必要な環境変数は、cuno が自分で見つけて組み立てます（[ツールチェーンの仕様](../specs/toolchain.md#windows-での環境解決)）。

## インストール

Windows では、PowerShell で次を実行します（[配布の仕様](../specs/distribution.md#powershell-のワンライナー)）。

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

Linux（x86_64）と macOS（Apple シリコン）では、シェルで次を実行します。Intel の macOS には cuno がなく、このスクリプトはエラーで止まります（[配布の仕様](../specs/distribution.md#シェルのワンライナーlinuxmacos)）。

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

- cuno は `~/.cuno/bin`（Windows では `%USERPROFILE%\.cuno\bin`）に入り、`PATH` に足されます。新しく開いた端末から `cuno` が使えます（[配布の仕様](../specs/distribution.md#管理ディレクトリ)）。
- Rust を使っているなら、`cargo install --locked cuno` でも入ります（[配布の仕様](../specs/distribution.md#インストール方法)）。
- cuno を新しいバージョンにするには、`cuno self update` を実行します。`cargo install` で入れたものは、もう一度 `cargo install --locked cuno` で上げます（[コマンドの仕様](../specs/commands.md#cuno-self-update)）。

cuno はコンパイラを含みません。Windows では Visual Studio か LLVM（入れ方は [コンパイラとツールチェーン](compilers.md)）、Linux では GCC か Clang、macOS では Apple Clang（Xcode の Command Line Tools）か LLVM の Clang を入れておきます（[ツールチェーンの仕様](../specs/toolchain.md#対象コンパイラ)）。

コンパイラが cuno から見えているか確かめたいときは、`cuno doctor` を実行します（[コマンドの仕様](../specs/commands.md#cuno-doctor)）。

```sh
cuno doctor
```

問題があれば、問題ごとに対処法を示し、終了コード 1 で終わります。ビルドできない問題のほかに、`cuno fmt` と `cuno lint` が使う clang-format と clang-tidy が見つからないことも問題として示します。ビルドするだけなら、この 2 つはなくてもかまいません。

## 最初のプログラム

`cuno new` でパッケージを作ります（[コマンドの仕様](../specs/commands.md#cuno-new-パス)）。

```sh
cuno new hello
cd hello
```

```text
hello/
├── Cuno.toml
├── .gitignore
└── src/
    ├── main.cpp
    ├── calc.cpp
    └── calc.h
```

`Cuno.toml` に書かれているのは、パッケージの名前とバージョン、C++ の規格と、実行時の強化（`hardening`）だけです（[コマンドの仕様](../specs/commands.md#生成するもの)）。`hardening = "standard"` は、範囲外のアクセスやバッファのあふれでプログラムを止めます（[安全のための検査](safety.md)）。

```toml
[package]
name = "hello"
version = "0.1.0"
cxx-std = "c++20"

[build]
hardening = "standard"
```

ほかの `[build]` の項目は、この表に書き足します。もう 1 つ `[build]` を書くと、表が重なってエラーになります。

同じことを CMake で書くと、ソースを 1 つずつ並べることになります。

```cmake
cmake_minimum_required(VERSION 3.20)
project(hello CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
add_executable(hello src/main.cpp src/calc.cpp)
```

cuno では、ソースを `Cuno.toml` に並べる必要はありません。`src/main.cpp` が `main` のあるファイル（エントリファイル）で、`src/` のほかのソースはパッケージ本体として一緒にビルドされます。ファイルを足すときは、`src/` に置きます（[プロジェクト構成の仕様](../specs/project-layout.md)）。

- C のパッケージは `cuno new hello --std c17` で作ります。`src/main.c` と `src/calc.c` ができます（[コマンドの仕様](../specs/commands.md#cuno-new-パス)）。
- いまあるディレクトリをパッケージにするには `cuno init` を使います（[コマンドの仕様](../specs/commands.md#cuno-init-パス)）。

## ビルドして実行する

`cuno run` は、ビルドしてから実行します（[コマンドの仕様](../specs/commands.md#cuno-run)）。このページの出力は、Windows で MSVC を使ったときのものです。

```sh
cuno run
```

```text
   Compiling hello v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.43s
     Running `target\debug\hello.exe`
1 + 2 = 3
```

- `Compiling` の行に、使ったコンパイラとそのバージョンが出ます。コンパイラを選ばなければ、Windows では MSVC、Linux では GCC、macOS では Apple Clang が選ばれます（[ツールチェーンの仕様](../specs/toolchain.md#選択)）。
- できたものは `target/` に置かれます。ビルドだけなら `cuno build`、最適化したビルドなら `cuno run --release` です（[コマンドの仕様](../specs/commands.md#cuno-build--cuno-check)）。

## テストする

`src/calc.cpp` には、関数と一緒にテストが書かれています。テストのフレームワークを入れたり、ビルドに組み込んだりする必要はありません。テスト用のヘッダは cuno に入っていて、`cuno new` の直後から使えます（[テストの仕様](../specs/testing.md#a-の要件)）。`cuno test` で実行します（[コマンドの仕様](../specs/commands.md#cuno-test-絞り込み)）。

```sh
cuno test
```

```text
   Compiling hello v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 0.48s
     Running `target\debug\test\hello\bin\hello.exe`

running 1 test
test add adds ... ok

test result: ok. 1 passed; 0 failed; 0 skipped; finished in 0.01s
```

テストの書き方は [テスト](testing.md) にあります。

## 次に読むもの

- [コンパイラとツールチェーン](compilers.md): Clang や GCC への切り替えかた。
- [テスト](testing.md): テストの書き方と実行のしかた。
- [ほかのツールからの移行](migration.md): CMake や Visual Studio でしていたことを、cuno でどうするか。

## 予定

- winget と Scoop でのインストール: 予定（時期未定、[配布の仕様](../specs/distribution.md#インストール方法)）。
