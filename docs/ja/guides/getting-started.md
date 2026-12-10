# はじめに

このページを読むと、cuno を入れて、最初のプログラムを作り、ビルドして実行し、テストできるようになります。

ここに書くことはどれも仕様（[concept.md](../concept.md)、[distribution.md](../specs/distribution.md#インストール方法)、[commands.md](../specs/commands.md#cuno-new-パス)、[project-layout.md](../specs/project-layout.md)）にあることです。このページは新しいことを決めません。食い違えば仕様が正しいものです。

## cuno とは

cuno は、C と C++ のビルド・実行・テスト・整形・静的解析を、1 つの `Cuno.toml` から行うツールです。MSVC、Clang、GCC のどれを使っても、同じ `Cuno.toml` から同じ意味のフラグを作ります。CMake や Ninja は要らず、cuno が自分でコンパイラを呼びます（[concept.md](../concept.md)、[build.md](../specs/build.md#ビルドエンジン)）。

## インストール

Windows では、PowerShell で次を実行します（[distribution.md](../specs/distribution.md#powershell-のワンライナー)）。

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

Linux（x86_64）と macOS（Apple シリコン）では、シェルで次を実行します。Intel の macOS には cuno がなく、このスクリプトはエラーで止まります（[distribution.md](../specs/distribution.md#シェルのワンライナーlinuxmacos)）。

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

- cuno は `~/.cuno/bin`（Windows では `%USERPROFILE%\.cuno\bin`）に入り、`PATH` に足されます。新しく開いた端末から `cuno` が使えます（[distribution.md](../specs/distribution.md#管理ディレクトリ)）。
- Rust を使っているなら、`cargo install --locked cuno` でも入ります（[distribution.md](../specs/distribution.md#インストール方法)）。
- 後から新しい版にするときは `cuno self update` です。`cargo install` で入れたものは、もう一度 `cargo install --locked cuno` で上げます（[commands.md](../specs/commands.md#cuno-self-update)）。

cuno はコンパイラを含みません。Windows では Visual Studio か LLVM（入れ方は [コンパイラとツールチェーン](compilers.md)）、Linux では GCC か Clang、macOS では Apple Clang（Xcode の Command Line Tools）か LLVM の Clang を入れておきます（[toolchain.md](../specs/toolchain.md#対象コンパイラ)）。入れたら、`cuno doctor` で cuno から見つかるかを確かめます（[commands.md](../specs/commands.md#cuno-doctor)）。

```sh
cuno doctor
```

問題があれば、問題ごとに対処法を示し、終了コード 1 で終わります。ビルドできない問題のほかに、`cuno fmt` と `cuno lint` が使う clang-format と clang-tidy が見つからないことも問題として示します。ビルドするだけなら、この 2 つはなくてもかまいません。

## 最初のプログラム

`cuno new` でパッケージを作ります（[commands.md](../specs/commands.md#cuno-new-パス)）。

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

`Cuno.toml` には、パッケージの名前と版、C++ の規格だけが書かれています（[commands.md](../specs/commands.md#生成するもの)）。

```toml
[package]
name = "hello"
version = "0.1.0"
cxx-std = "c++20"
```

- `src/main.cpp` が `main` のあるファイル（エントリファイル）で、`src/` のほかのソースはパッケージ本体として一緒にビルドされます。ソースを `Cuno.toml` に並べる必要はありません（[project-layout.md](../specs/project-layout.md)）。
- C で始めるなら `cuno new hello --std c17` です。`src/main.c` と `src/calc.c` ができます（[commands.md](../specs/commands.md#cuno-new-パス)）。
- いまあるディレクトリをパッケージにするなら `cuno init` です（[commands.md](../specs/commands.md#cuno-init-パス)）。

## ビルドして実行する

`cuno run` は、ビルドしてから実行します（[commands.md](../specs/commands.md#cuno-run)）。このページの出力は、Windows で MSVC を使ったときのものです。

```sh
cuno run
```

```text
   Compiling hello v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.43s
     Running `target\debug\hello.exe`
1 + 2 = 3
```

- `Compiling` の行に、使ったコンパイラとその版が出ます。コンパイラを選ばなければ、Windows では MSVC、Linux では GCC、macOS では Apple Clang が選ばれます（[toolchain.md](../specs/toolchain.md#選択)）。
- できたものは `target/` に置かれます。ビルドだけなら `cuno build`、最適化したビルドなら `cuno run --release` です（[commands.md](../specs/commands.md#cuno-build--cuno-check)）。

## テストする

`src/calc.cpp` には、関数と一緒にテストが書かれています。`cuno test` で実行します（[commands.md](../specs/commands.md#cuno-test-絞り込み)）。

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

- [コンパイラとツールチェーン](compilers.md): コンパイラの入れ方と選び方。
- [テスト](testing.md): テストの書き方と実行のしかた。
- [ほかのツールからの移行](migration.md): CMake や Visual Studio でしていたことを、cuno でどうするか。

## 予定

- winget と Scoop でのインストール: 予定（時期未定、[distribution.md](../specs/distribution.md#インストール方法)）。
