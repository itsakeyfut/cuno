# cuno 0.9.0

*2026-12-31* `リリース`

![cuno 0.9.0](../../../assets/news/thumbnail.svg)

次のプログラムは、3 つしかない要素の 4 つ目を読みます。

```cpp
#include <cstdio>
#include <vector>

int main() {
    std::vector<int> scores = {90, 75, 82};
    for (int i = 0; i <= 3; ++i) {
        std::printf("%d\n", scores[i]);
    }
}
```

C++ では、これは未定義動作です。それでも、ふつうのビルドは何も言わずに通ります。Linux の GCC でリリースのビルドを動かすと、プログラムは `90`、`75`、`82` の後に `0` を表示し、正常に終了しました。間違いに気づくのは、ずっと後になって、別の場所で何かが壊れたときかもしれません。

0.9.0 は、安全性のためのリリースです。コンパイラ、標準ライブラリ、サニタイザ、clang-tidy は、こうした間違いを見つける検査をすでに持っています。cuno は、それを `Cuno.toml` の 1 行で使えるようにし、間違いが見つかればコマンドを失敗させて、CI を止めます。0.9.0 の `cuno new` で作ったプロジェクトなら、上のプログラムは範囲外を読んだところで止まります。

ただし、cuno が C や C++ を安全な言語に変えるわけではありません。cuno が約束するのは、それぞれのツールが確かめることまでです。どの検査が何を捕まえ、何を捕まえないかは、新しいガイド「[安全のための検査](../guides/safety.md)」にまとめました。

## 範囲外のアクセスで止める：`hardening`

`[build] hardening = "standard"` は、コンパイラと標準ライブラリが持つ実行時の検査を有効にします。

```toml
[build]
hardening = "standard"   # none / standard
```

<video src="../../../assets/news/cuno-0-9-0/hardening.webm" autoplay loop muted playsinline></video>

| 検査 | MSVC・clang-cl・Windows の clang（MSVC STL） | GCC・Linux の clang（libstdc++） | Apple Clang・macOS の clang（libc++） |
|---|---|---|---|
| 標準ライブラリの範囲の検査（C++） | `_MSVC_STL_HARDENING=1` | `_GLIBCXX_ASSERTIONS` | `_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_FAST` |
| `_FORTIFY_SOURCE` | なし | `-U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=3` | 同左 |
| スタックの保護 | cl と clang-cl はなし（`/GS` が既定で有効）。Windows の clang は `-fstack-protector-strong` | `-fstack-protector-strong` | 同左 |

- 標準ライブラリの範囲の検査は、`std::vector` の `[]` などで範囲外にアクセスすると、プログラムを止めます。リリースのビルドでも働きます。
- `_FORTIFY_SOURCE` は、`memcpy` や `strcpy` などがバッファをあふれさせないかを調べます。最適化しないビルドでは働かないので、最適化したビルドにだけ付けます。AddressSanitizer を使うプロファイルでは、AddressSanitizer が同じ関数を調べるので付けません。
- 既定は `"none"` で、今あるプロジェクトのビルドは変わりません。`cuno new` と `cuno init` は `hardening = "standard"` を書くので、新しいプロジェクトは強化した状態から始まります。
- ルートのパッケージの値が、一緒にビルドする依存（パス依存、ワークスペースのメンバー）にも効きます。標準ライブラリのインライン関数は、プログラムの中で 1 つのコピーだけがリンクされるので、依存だけを強化しても、依存の中の範囲外のアクセスで止まらないことがあるからです。レシピ（CMake でビルドする依存）は強化しません。
- MSVC STL の検査は、Visual Studio 2022 17.14（cl 19.44）から使えます。それより古い STL は、この指定を黙って無視するので、cuno はビルドの前にエラー（終了コード 3）にします。

  ```text
  error: `hardening = "standard"` needs the MSVC STL of Visual Studio 2022 17.14 or later (cl 19.44); this toolset's cl is <バージョン>
  help: use Visual Studio 2022 17.14 or later, or set hardening = "none"
  ```

- MSVC の `/sdl` は付けません。`/sdl` は `strcpy` などの非推奨の関数の警告をエラーにするので、MSVC のときだけコンパイルが止まってしまうからです。安全でない関数は、下の lint のルール `no-unsafe-functions` で確かめます。
- 止まり方はコンパイラごとに違います。MSVC STL の範囲の検査で止まると、終了コードは cl では `0xC0000409`、clang-cl と Windows の clang では `0xC000001D` になります。libstdc++ の範囲の検査、`_FORTIFY_SOURCE`、スタックの保護は、`abort` でプログラムを止めます。テストでは、どれもほかのクラッシュと同じく失敗になります。

渡すフラグの全体と、それぞれの理由は、[ビルドの仕様の「ハードニング」](../specs/build.md#ハードニング)にあります。

## データ競合を見つける：`sanitize = ["thread"]`

プロファイルの `sanitize` に `"thread"` を書くと、[ThreadSanitizer](https://clang.llvm.org/docs/ThreadSanitizer.html) を付けてビルドします。スレッドのあいだのデータ競合を、実行時に見つけます。

```toml
[profile.tsan]
inherits = "dev"
sanitize = ["thread"]
```

次のテストでは、2 つのスレッドが同じ変数に、排他制御なしで 1 を 1000 回ずつ足します。

```cpp
#include <cuno/test.h>
#include <thread>

cuno_test("two threads count to 2000") {
    int count = 0;
    auto add = [&] { for (int i = 0; i < 1000; ++i) ++count; };
    std::thread a(add), b(add);
    a.join();
    b.join();
    cuno_check(count == 2000);
}
```

`cuno test` では、このテストは通ります。足す回数が少ないので、たまたま `2000` になるからです。`cuno test --profile tsan` では、`cuno_check` が通っても、ThreadSanitizer がデータ競合を報告するので、テストは失敗します。次は、Linux の clang 18 で実行した出力の一部です（パスとビルド ID は省きました）。

```text
running 1 test
test two threads count to 2000 ... FAILED

failures:
---- two threads count to 2000 ----
the test reported no failure, yet ended with exit code 66
==================
WARNING: ThreadSanitizer: data race (pid=1756)
  Write of size 4 at 0x7fffffffd9b4 by thread T2:
    #0 cuno_test_body_0()::$_0::operator()() const tests/counter.cpp:6:53
  ...
SUMMARY: ThreadSanitizer: data race tests/counter.cpp:6:53 in cuno_test_body_0()::$_0::operator()() const
==================

test result: FAILED. 0 passed; 1 failed; 0 skipped; finished in 0.10s
```

- 使えるのは、Linux の clang と GCC、macOS の Apple Clang です。Windows のコンパイラには ThreadSanitizer がないので、ビルドの前にエラー（終了コード 3）にします。
- `"address"` と同じプロファイルには書けません。どのコンパイラも、この 2 つを 1 つのプログラムに入れられないからです。

  ```text
  error: `sanitize` in profile `tsan` cannot hold both "address" and "thread"
  help: use one of them in this profile, and the other in a profile of its own
  ```

- ThreadSanitizer は競合を報告してもプログラムを止めず、終わるときに 0 でない終了コードを返します。上の出力の `ended with exit code 66` がそれです。そのため、`[test] isolation = "batch"` でも、テストを 1 つずつ別のプロセスで動かします。
- ThreadSanitizer が見つけるのは、実行した経路で起きた競合だけです。

## UndefinedBehaviorSanitizer は最初の報告で止まる

`sanitize = ["undefined"]` でビルドしたプログラムは、最初の報告で止まるようになりました。

これまでの UndefinedBehaviorSanitizer は、報告した後もプログラムを動かし続けました。そのため、未定義動作を起こしたテストが成功と報告され、通ったテストの出力は表示されないので、報告も見えませんでした。今は AddressSanitizer と同じく止まり、テストはほかのクラッシュと同じく失敗して、報告はそのテストの出力に表示されます。cuno の外でプログラムを動かしたときも同じように止まるよう、環境変数ではなく、コンパイルとリンクのフラグ（`-fno-sanitize-recover=undefined`）で止めます。

## 名前で選ぶコーディングルール：`[lint] rules`

`[lint] rules` には、チームで守るコーディングルールを名前で書きます。cuno は、それを確かめる clang-tidy のチェックを有効にし、指摘をエラーにします（`deny` と同じく、`cuno lint` は終了コード 1）。clang-tidy のチェックの名前を知らなくても、何を守りたいかで選べます。

```toml
[lint]
rules = ["no-unsafe-functions", "no-c-casts"]
```

<video src="../../../assets/news/cuno-0-9-0/rules.webm" autoplay loop muted playsinline></video>

| ルール | 意味 | 言語 |
|---|---|---|
| `no-owning-raw-pointers` | 所有する生ポインタを使わない | C++ |
| `no-malloc` | `malloc` と `free` を使わない | C++ |
| `smart-pointer-factories` | `make_unique` と `make_shared` で作る | C++ |
| `no-c-casts` | C の形のキャストを使わない | C++ |
| `no-c-arrays` | C の配列を使わない | C++ |
| `no-pointer-arithmetic` | ポインタの演算を使わない | C++ |
| `modern-syntax` | `nullptr`・`override`・`using` を使う | C++ |
| `no-unsafe-functions` | 安全でない標準関数（`strcpy`・`strcat`・`gets` など）を使わない | C と C++ |
| `no-unsafe-buffers` | 生のバッファへの添字やポインタの演算を使わない | C と C++ |

- それぞれのルールが使うチェックは、[開発ツールの仕様の「rules」](../specs/dev-tools.md#rules)にあります。
- C++ だけのルールを C のパッケージに書くと、エラーにします。clang-tidy は C のファイルで C++ のチェックを動かさないので、何も確かめないまま通ってしまうからです。`[workspace.lint]` や `[base]` のファイルから受け継いだものは、エラーにせず、C のパッケージには当てません。
- `no-unsafe-buffers` は clang の警告 `-Wunsafe-buffer-usage` を使います。ビルドのフラグは変えず、`cuno lint` の解析だけに効きます。
- `preset`（`recommended`、`strict`）のチェックは、これまでどおり警告で、終了コードを変えません。CI を失敗させるのは、`deny` に書いたチェックと、`rules` に書いたルールです。

## 何を捕まえ、何を捕まえないか

新しいガイド「[安全のための検査](../guides/safety.md)」は、cuno で使える検査（警告、実行時の強化、3 つのサニタイザ、静的解析、コーディングルール、整形、テストとカバレッジ）を 1 つの表に並べ、それぞれが何を捕まえ、何を捕まえないかを書いています。たとえば、実行時の強化は標準ライブラリを通らないアクセス（生のポインタや配列）を捕まえず、サニタイザは実行しなかった経路の誤りを見つけません。

CI では、次のコマンドを並べます。どれも、検査が失敗すれば終了コード `1` で、設定や環境の問題なら `3` で終わります。

```sh
cuno fmt --check               # 整形されていないファイルを示す
cuno lint                      # deny のチェックと rules の指摘があれば失敗する
cuno build                     # 警告をエラーにしたビルド
cuno test                      # テスト
cuno test --profile asan       # サニタイザを付けたテスト
```

## 手順を実行した理由：`-v`

`-v` を付けてビルドすると、なぜその手順を実行するのかを、`Running` の行の前の `Dirty` の行で示すようになりました。

```text
   Compiling app v0.1.0 (gcc 13.3.0)
       Dirty target/debug/obj/app/src/main.cpp.o: `src/answer.h` changed
     Running `/usr/bin/gcc -c ... src/main.cpp -o target/debug/obj/app/src/main.cpp.o ...`
       Dirty target/debug/app: `target/debug/obj/app/src/main.cpp.o` changed
     Running `/usr/bin/g++ -g ... -o target/debug/app ...`
    Finished `dev` profile [unoptimized + debuginfo] in 0.33s
```

（Linux の GCC で、ヘッダを書き換えてからビルドした出力です。コマンドの一部は `...` で省きました）

示す理由は、前回の記録と比べて最初に見つかった違いで、次のどれか 1 つです。

| 理由 | 表示 |
|---|---|
| 読める記録がない（初めてのビルド、前回の失敗、手順の実行中に入力が書き換えられた、など） | `no record of an earlier build` |
| コマンドライン（コンパイラの場所とバージョンを含む）、またはコンパイラに効く環境が違う | `the command changed (the compiler, its arguments or its environment)` |
| 出力、または一緒に作るファイルがない | `` `<パス>` is missing `` |
| 読んだ入力の中身が違う | `` `<パス>` changed `` |
| 前に読んだ入力が読めない | `` `<パス>` cannot be read `` |
| 読んだファイルを探す場所に、同じ名前のファイルが現れた | `` `<パス>` appeared where a file the step read is searched for `` |

「思ったより多くビルドし直す」「なぜかリンクし直す」というときは、`-v` を付けて 1 回ビルドすれば、どのファイルが原因かを確かめられます。最新と判定した手順には、`Dirty` の行は出ません。

## 失敗したコマンドを示す

コンパイルやリンクが失敗すると、エラーの行の後に、失敗した手順のコマンドを ` --> ` に続けて示すようになりました。

```text
error: could not compile `app`
 --> `/usr/bin/gcc -c -pipe -std=c++20 -Wall -Wextra -O0 -g -fstack-protector-strong -D_GLIBCXX_ASSERTIONS -I.../app/src -I.../include/0.9.0 -x c++ .../app/src/main.cpp -o .../app/target/debug/obj/app/src/main.cpp.o -MD -MF .../app/target/debug/obj/app/src/main.cpp.d`
```

（ディレクトリの部分は `...` で省きました）

どのフラグ、定義、インクルードディレクトリで失敗したかが分かるので、自分のコードの誤りか、`Cuno.toml` から作られたものの誤りかを判断できます。`-v` でやり直すと、すべての手順のコマンドに埋もれてしまいますし、そのときだけ起きた失敗は再現しないこともあります。

- エラーの一部なので、`-q` でも出します。
- レスポンスファイルは中身を展開せず、`@` に続けてそのパスを出します。大きなリンクでは中身が数十万文字になり、リンカ自身の説明を画面の外へ押し出してしまうからです。ファイルは残るので、開けば全体を読めます。
- 複数のコマンドを持つカスタムルールは、失敗したコマンドだけを出します。

## 例の一覧と、カスタムルールの例

[`examples/`](https://github.com/itsakeyfut/cuno/tree/main/examples) に、例の一覧（`examples/README.md`）を加えました。それぞれの例が何を見せるのかと、詳しく説明しているガイドへのリンクを並べています。

あわせて、カスタムルールの例（`examples/c/custom-rule`）を加えました。`config/version.h.in` から、ビルドの途中でヘッダ `version.h` を作り、`src/main.c` がそれを読みます。どの例も、cuno 自身のテストがビルドして動かし、表示を確かめています。

## そのほかの変更

- **C++20 のモジュールのインターフェースを断る**：パッケージの `src/` か `tests/` に `.cppm`、`.ixx`、`.mpp`、`.c++m` があると、コンパイルを始める前にエラー（終了コード 3）にします。これまでは黙って飛ばしていたので、そのモジュールを `import` するソースで起きるコンパイラのエラーしか見えず、cuno がモジュールをビルドしないことが分かりませんでした。依存のパッケージにあるときは、警告してそのファイルを飛ばします。

  ```text
  error: `src/greet.ixx` in `modapp` is a C++20 module interface, which cuno does not build yet
  help: move it out of the package's sources; cuno builds .c, .cpp, .cc and .cxx files
  ```

- **チェックがなくても `cuno lint` はエディタ用のファイルを書く**：`preset = "none"` で有効なチェックが 1 つもないときも、`.clang-format`、`.clang-tidy`、`compile_commands.json` を、選んだすべてのパッケージについて書き、カスタムルールも動かします。
- **macOS の `cuno lint` は `_FORTIFY_SOURCE` を外して解析する**：macOS の SDK のヘッダは、`_FORTIFY_SOURCE` が有効なとき、`strcpy` などをマクロで別の関数に置き換えます。そのため、`strcpy` を報告するチェックが、何も報告しないまま通っていました。ビルドのフラグは変えません。

## 修正点

- Windows で、ウィンドウを閉じたり、タスクマネージャーで終わらせたりして cuno を止めると、実行中のコンパイルが残っていました。今は cuno と一緒に終わります。Linux と macOS では、cuno に送った `SIGTERM` と `SIGHUP` が、動いている手順にも届きます。
- ワークスペースのメンバーの `Cuno.toml` にキーの綴りの誤りがあると、ビルドは止まりましたが、ルートで実行した `cuno fmt` と `cuno clean --profile` は止まりませんでした。今は、どのコマンドもエラーにします。
- `cuno lint --fix` で、clang-tidy が修正をファイルに書き込めなかったとき（Windows の読み取り専用のソースなど）も、成功と報告していました。
- 手順の実行中に入力を編集すると、編集前の内容でビルドした結果を、最新と記録することがありました。今は、記録するときに入力をもう一度調べ、変わっていれば記録せず、次のビルドで実行し直します。
- ライブラリやヘッダを、記録とは別の綴りのパスで見つけると、同じ名前の別のファイルが現れたと取り違え、何も変えていないのに手順を実行し直すことがありました。
- `cuno test --junit` に、ドライブごとのカレントディレクトリに頼るパス（`C:report.xml` など）を渡すと、それを今のカレントディレクトリにつないでいました。今は、ほかのパスの引数と同じくエラーにします。
- `cuno metadata`、`cuno ide vs`、`cuno ide vscode` が、ビルドと同じ確認を通ってパッケージを読み、`cuno fmt` と同じツールのパスを信用するようになりました。

## アップグレード時の注意点

ほとんどのプロジェクトは、書き換えずにそのまま使えます。次のことを知っておいてください。

- **今あるプロジェクトは強化されません。** `hardening` の既定は `"none"` です。使うときは、`[build]` に `hardening = "standard"` を書いてください。MSVC では Visual Studio 2022 17.14 以降が必要です。
- **未定義動作を起こしていたテストが失敗するようになります。** `sanitize = ["undefined"]` のプロファイルで、これまで報告が出ても通っていたテストは、0.9.0 では最初の報告で止まって失敗します。
- **C++20 のモジュールのインターフェースがソースにあると、エラーになります。** `.cppm`、`.ixx`、`.mpp`、`.c++m` のファイルは、パッケージの `src/` と `tests/` の外に移してください。
- **最初のビルドは、すべてをビルドし直します。** cuno のバージョンが変わると、前のバージョンの記録は使いません。

## これから

次のバージョンでは、ゲームエンジンとの共存に取り組みます。

Unreal Engine のプロジェクトでは、エンジンのビルドを変えずに、cuno の整形、静的解析、エディタの補完を使えるようにします。Godot では、GDExtension の共有ライブラリを cuno だけでビルドして、Godot から読み込めるようにします。cuno はエンジンを置き換えず、その中で C++ を書く体験を良くすることを目指します。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.8.0...v0.9.0)から、すべてのコミットと、そこにつながる PR をたどれます。
