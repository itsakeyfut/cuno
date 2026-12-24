# cuno 0.2.0

*2026-11-29 · リリース*

![cuno 0.2.0](../../../assets/news/thumbnail.svg)

MSVC や clang だけでなく、GCC でも cuno を使いたくありませんか？ 0.2.0 から使えます！ 0.1.0 からわずか 3 日ですが、大きな一歩です。

このリリースで、**GCC** が MSVC、clang、clang-cl の仲間に加わりました。そして cuno は、**自分自身をインストールし、更新し、取り除ける**ようになりました。

## GCC がやってきた

cuno は最初から「主要なコンパイラを、どれも同じように扱う」ことを大事にしてきました。0.1.0 では Windows の MSVC と LLVM から始めましたが、GCC が抜けたままでは、その約束を果たしたとは言えません。

0.2.0 では、Windows の MinGW（UCRT64）の GCC を見つけて、`--compiler gcc` で選べます。

```sh
cuno run --compiler gcc
```

<video src="../../../assets/news/cuno-0-2-0/run-gcc.webm" autoplay loop muted playsinline></video>

`cuno build`、`run`、`test`、`lint`、`doctor` のどれも、GCC でそのまま動きます。プロジェクトのパスに日本語のような ASCII 以外の文字が入っていても大丈夫です。設定ファイルの `warnings-as-errors = true` は、MSVC には `/WX` として、GCC には `-Werror` として渡ります。コンパイラが変わっても、書く設定は変わりません。

## どのコンパイラを使うか

`cuno toolchain list` で、cuno がマシンの上に見つけたコンパイラとツールを一覧にできます。

```sh
cuno toolchain list
```

<video src="../../../assets/news/cuno-0-2-0/toolchain-list.webm" autoplay loop muted playsinline></video>

ふだん使うコンパイラは `cuno toolchain default` で決めておけます。

```sh
cuno toolchain default clang
```

<video src="../../../assets/news/cuno-0-2-0/toolchain-default.webm" autoplay loop muted playsinline></video>

この設定はユーザーごとの設定ファイルに書かれるので、プロジェクトごとに書き直す必要はありません。

## 設定ファイルは `Cuno.toml` に

設定ファイルの名前を `Cuno.toml` に変えました。`Cargo.toml` と同じく、大文字から始まる名前です。Windows では、これまでの `cuno.toml` もそのまま読めます。

## 今あるディレクトリを、そのまま cuno に

`cuno init` で、今いるディレクトリを cuno のパッケージにできます。

```sh
cuno init
```

<video src="../../../assets/news/cuno-0-2-0/init.webm" autoplay loop muted playsinline></video>

`src/main.cpp` にコードがすでにあるなら、cuno が書くのは `Cuno.toml` だけで、そのまますぐに `cuno run` できます。今あるファイルを上書きすることはありません。

## cuno をコマンド 1 つで

cuno のインストールは、PowerShell の 1 行で済むようになりました。

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

ダウンロードしたファイルは、リリースに付いている SHA-256 で確かめてから置きます。一度入れてしまえば、あとは cuno 自身が面倒を見ます。

```sh
cuno self update      # 公開された最新のバージョンに更新する
cuno self uninstall   # cuno を取り除く
```

リリースの前には、リリース候補（`x.y.z-rc.n`）を GitHub のプレリリースとして出すことにしました。インストーラーの `-Version` で指定すれば試せます。ふだんの 1 行のインストールや `cuno self update` は、リリース候補を入れません。

## ガイドが増えました

ドキュメントにガイドを加えました。

- **コンパイラごとのガイド**：MSVC、Clang、GCC の入れ方と、それぞれの違い
- **ほかのツールからの移行**：CMake や Visual Studio、ctest、clang-format でしていたことを、cuno でどうするか
- **ゲーム開発向けの設定**：例外や RTTI を切る、C ランタイムを取り込むなど、ゲームでよく選ぶ設定

サンプルのプロジェクト（`examples/`）も増やし、C と C++ に分けました。どれも CI の上で、すべてのコンパイラでビルドして動かしています。

## これから

次のバージョンでは、いよいよライブラリを扱えるようにします。

- **ライブラリのプロジェクト**：`[lib]` と `cuno new --lib` で、static、shared、header-only のライブラリを作れるようにします。
- **依存ライブラリ**：`[dependencies]` に Git や URL で依存を書き、`cuno add`、`remove`、`update`、`tree`、`fetch` で扱えるようにします。
- **`Cuno.lock`**：ハッシュ値を自分で調べなくても、cuno が取ってきて記録します。いつビルドしても、同じバージョンが使われます。

C/C++ でいちばん面倒な「ライブラリを足す」を、`cuno add` の 1 行にするのが目標です。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.1.0...v0.2.0)から、すべてのコミットと、そこにつながる PR をたどれます。
