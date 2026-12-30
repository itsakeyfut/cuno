# ビルド

cuno のビルドを定める。ビルドエンジン、差分ビルドと変更の判定、`Cuno.toml` の設定から各コンパイラのフラグへの対応、カスタムビルド処理、出力と出力先、プロファイルを扱う。各設定の正確な項目名は [設定ファイルの仕様](manifest.md) を正とする（このページの例は概要）。

## ビルドエンジン

**自前のビルドエンジンを持つ**。cuno 単体で動き、Ninja / CMake を必要としない。

Ninja との選択式は採用しない。

- 理由: 2 経路の挙動のずれ、テスト、保守の負担に見合わないと考えたため。

**ビルドグラフの構築と実行を分離する**。

- 理由: compile_commands.json を、グラフを実行せずにグラフから作るため。Ninja バックエンドを足すことになった場合も、同じグラフから作れると考えている。

## 差分ビルド・並列ビルド

ヘッダ依存は、GCC / Clang は `-MD` 系の依存ファイル、MSVC は `/sourceDependencies`（JSON 出力。VS 16.7 以降）から取得する。clang-cl も `/clang:` で clang の `-MD` を使う。

- 理由: clang-cl で `/showIncludes` を使わないのは、`#embed` で読むファイルが出力に現れず、その変更を見逃すため（`-MD` の依存ファイルには現れる）。
- 理由: MSVC で `/showIncludes` を使わないのは、日本語版 Visual Studio では出力が日本語（「メモ: インクルード ファイル:」）になり、言語に依存してしまうため。

変更のあったものだけ再コンパイルする。並列コンパイルを行う。

### 並列数と優先度

同時に動かす手順の数（並列数）は、`-j` か `[build] jobs`（[設定ファイルの仕様](manifest.md)）で決まり、既定は CPU コア数。

レシピの CMake のビルド（`cmake --build`、インストールを含む）は、並列の枠をすべて使う。ほかに動いている手順がすべて終わってから始め、終わるまでほかの手順を始めない。CMake には `--parallel <並列数>` を渡す。構成（configure）は、ほかの手順と同じく枠を 1 つ使う。

- 理由: 並列数を渡さないと、レシピの中の Ninja が自分の既定（論理プロセッサ数に 2 を足した数）で動き、`-j` で決めた数を超える。2 つのレシピが同時に動けば、その倍になる。枠をすべて使えば、レシピの中とほかの手順を合わせても、`-j` を超えない。
- `--parallel <並列数>` は、手順を判定するコマンドに含めない。`-j` を変えただけでは、レシピをビルドし直さない。

ビルドの手順（コンパイル、リンク、アーカイブ、レシピの CMake、カスタムルールのコマンド、`cuno lint` の clang-tidy）は、通常より低い優先度で動かす。Windows では「通常以下」（`BELOW_NORMAL_PRIORITY_CLASS`）、Linux と macOS では nice 値 10。どの OS でも、cuno がすでにそれより低い優先度で動いていれば、手順はその優先度のまま動く。OS が優先度の変更を拒んだときも、手順は cuno と同じ優先度で動き、ビルドは止まらない。`cuno run`・`cuno test`・`cuno bench` が実行する利用者のプログラムは、通常の優先度で動かす。

- 通常の優先度でビルドするには、`--priority normal` か `[build] priority = "normal"` を指定する。引数が設定より優先する。値は `low`（既定）と `normal` だけで、ほかの値はエラー（引数なら使い方の誤りとして終了コード 2、設定なら終了コード 3）。
- 理由: 利用者は、ビルドしながらほかの作業をすることが多い。ビルドが CPU を使い切っても、OS が操作中のアプリを先に動かすので、操作が止まらない。利用者がほかの作業をしていないときは、ビルドが CPU を使い切るので、ほとんど遅くならない（1,000 ソースのクリーンビルドで 64 秒が 65 秒）。
- 理由（利用者のプログラムは下げない）: ベンチマークの計測や、ゲームの動きが、ほかの作業に左右されないようにするため。
- 優先度で譲れるのは CPU だけで、メモリが足りなくなるのは防げない。そのときは並列数を減らす。
- 通常より高い優先度は用意しない。
  - 理由: 上げると、ビルドが利用者の操作しているアプリより先に動き、操作を止める。Linux と macOS では、通常より上げるには管理者の権限が要る。

Windows では、cuno が終わったときに動いていたビルドの手順（上と同じもの）と、それが起動したプログラムは、cuno と一緒に終わる。cuno がタスクマネージャーや `Stop-Process` で強制終了された場合も同じ。cuno がプローブなどで起動するほかのツールも同じ。

- 理由: 残ったコンパイラが出力を開いたままにするため、次のビルドが出力を書けずに失敗していた（cl の `C1083 ... Permission denied`）。残ったコンパイラが後から出力を書けば、次のビルドが作ったものを古い内容で上書きすることもある（#1122）。
- 終わった手順が残したプログラムは、終わらせない。`[build.msvc] flags` に `/Zi` を書いたときに cl が起動する `mspdbsrv.exe` や、コンパイラのキャッシュのサーバなど。
  - 理由: これらは、ほかの手順や、同時に動くほかのビルドと共有される。cuno が終わるたびに終わらせると、それを使っているほかのビルドが失敗する（`mspdbsrv.exe` なら cl の `C1090`）。
  - cuno が強制終了されたときに動いていた手順がそれを起動していれば、それも終わり、それを共有するほかのビルドは失敗し得る。
- `cuno run` で動かす利用者のプログラムは含めない。cuno が終わっても動き続ける。`cuno test` のテストは、テストごとのジョブオブジェクトで、以前から cuno と一緒に終わる。
- 手順を cuno に結び付けられないとき（ジョブオブジェクトを作れないときなど）は、エラーにせず、結び付けずに動かす。
- Linux と macOS では、ビルドの手順は cuno と同じプロセスグループで動く。端末の Ctrl+C・Ctrl+Z・Ctrl+\ は、これまでどおり cuno と手順に届く。cuno だけに届く `SIGTERM` と `SIGHUP` は、cuno が手順に伝えてから終わる。
  - cuno がプロセスグループの先頭のとき（シェルから実行したとき）は、そのグループに送る。手順と、それが起動したプログラムに届き、Ninja も自分の起動したものに伝える。
  - そうでないとき（スクリプトの中から実行したときなど）は、グループは親のものなので送らず、動いている手順にだけ送る。手順が起動したプログラムは残り得る。
  - 理由: IDE の停止ボタンや `kill` は `SIGTERM` を cuno だけに送るので、cuno だけが終わり、コンパイラ（GCC の `cc1plus` など）が残っていた（#1171）。手順を自分のプロセスグループに移すと、端末の Ctrl+C が Ninja に届かなくなる、端末を読む手順（ssh のパスフレーズの問い合わせなど）が止まったままになる、Ctrl+Z でビルドが止まらない、などが起きるので、移さない。
  - `SIGKILL` で終わらせると、cuno は何もできないので、動いていた手順は残る。

### 変更の判定

各手順（ソース 1 つのコンパイル、実行ファイル 1 つのリンク）について、前回成功したときの次の内容を記録する。

- コマンドライン
- 入力ごとの更新時刻・サイズ・内容のハッシュ

記録するコマンドラインは、引数と、コンパイラの場所・バージョン、cuno が組み立てる環境変数 `INCLUDE` / `LIB` / `LIBPATH`。Clang と GCC に色を付けさせるフラグ（[コマンドの仕様](commands.md#形式)）は含めない。

- 理由: 環境変数を含めるのは、Windows SDK や MSVC のツールセットが更新されたとき、引数は同じでも読むヘッダとライブラリが変わるため。

GCC では、すべてのプログラムにリンクするランタイムのファイル（`crt2.o`、`libmingw32.a`、`libmingwex.a`、`libgcc.a`、`libgcc_eh.a`、`libstdc++.a`、`libstdc++exp.a`、`libwinpthread.a`、`libucrt.a` のうち、GCC のライブラリのディレクトリで見つかるもの）それぞれの場所・サイズ・更新時刻もコマンドラインに含める。

- 理由: MSYS2 は、これらを GCC のバージョンを変えずに更新するため。

Linux の Clang では、Clang 自身のインクルードのディレクトリ（下の「調べる名前」）の一覧もコマンドラインに含める。

- 理由: 新しい libstdc++ を入れると、Clang のバージョンも引数も変わらないまま、Clang が探すディレクトリ（`/usr/include/c++/13` から `/usr/include/c++/14` へ）と読む標準ヘッダが変わるため。

記録する入力は、コンパイルならソースとそれが読んだすべてのヘッダ（上のヘッダ依存）。リンクならオブジェクトファイル、依存のライブラリのファイル（[依存ライブラリの仕様](dependencies.md#依存とともにビルドする)）と、`links` のうち `lib-dirs` で見つかるライブラリ。

`lib-dirs` で見つかるライブラリとは、`lib-dirs` を順に探し、最初に見つかったライブラリのファイル。ディレクトリごとに探す名前と順は次のとおり。

| OS とコンパイラ | 探す名前（この順） |
|---|---|
| Windows の MSVC と Clang | `<lib>.lib` |
| Windows の GCC | その `ld` が探す順 `lib<lib>.dll.a`、`<lib>.dll.a`、`lib<lib>.a`、`<lib>.lib`、`lib<lib>.lib`、`lib<lib>.dll`、`<lib>.dll`。この順は `-Wl,--verbose` が示す |
| Linux（どのコンパイラでも） | `lib<lib>.so`、`lib<lib>.a`。`ld` と lld が `-l<lib>` を探す順 |

見つからないもの（`kernel32` などシステムのライブラリ）は、Windows では上の `LIB` で識別する（GCC では、GCC に付属するライブラリなので、コンパイラのバージョンと、上のランタイムのファイルで識別する）。Linux では、見つからないもの（`libm` などシステムのライブラリ）はまだ識別しない。システムのライブラリだけが更新されても、再リンクしない。

次のビルドでは、次のどれかに当てはまる手順だけを実行する。

- 記録がない、または出力がない
- コマンドラインが記録と違う（設定、コンパイラ、プロファイルを変えた場合）
- 入力の更新時刻かサイズが記録と違い、内容のハッシュも記録と違う
- 読んだヘッダやライブラリと同じ名前のファイルが、検索される別の場所に新しく現れた（下記）

**同じ名前のファイルの出現**: 検索の順で先に見つかる場所に同じ名前のファイルができると、次のコンパイルはそちらを読む。読んだファイルだけを記録していると、これを見逃して古いコードのまま成功と報告する。そこで、手順ごとに次を調べる。

**調べる場所**: コンパイルなら `include-dirs`、既定のインクルードパス（下記）、ソースと読んだヘッダのあるディレクトリ（`#include "..."` はインクルードした側のディレクトリから探すため）。ただし、コンパイラ自身のディレクトリ（`INCLUDE` と、Windows の Clang・clang-cl に付属するヘッダのディレクトリ `lib/clang/<メジャーバージョン>/include`）は含めない。リンクなら `lib-dirs`。

付属するヘッダのディレクトリは、コンパイラのある `bin` の隣の `lib/clang/<メジャーバージョン>/include` とし、そこになければ Clang に尋ねる（`-print-resource-dir`）。

- 理由: 尋ねると Windows では 1 回に数十ミリ秒かかり、ビルドのたびに払うことになる。cuno が対応する Clang（17 以降。[ツールチェーンの仕様](toolchain.md#コンパイラの最低バージョン)）の LLVM の配布物はこの配置で、外れたときだけ尋ねれば、場所を取り違えることはない。

**調べる名前**: 読んだファイルそれぞれの、次の名前。

- それを含む `include-dirs`、既定のインクルードパス、`INCLUDE` のディレクトリからの相対パス（`#include "sub/cfg.h"` なら `sub/cfg.h`）。
- GCC では、`INCLUDE` の代わりに GCC 自身のインクルードのディレクトリ（[ツールチェーンの仕様](toolchain.md#mingwgcc)）を使う。Linux の Clang でも、Clang 自身のインクルードのディレクトリ（GCC と同じく `-E -v -x c++` で Clang が示すもの）を使う。
- Windows の Clang・clang-cl に付属するヘッダのディレクトリにあるものは、そこからの相対パス。
- コンパイラのインストール先（コンパイラのある `bin` の親）にあって、これらのどれの下にもないもの（Linux の Clang に `-stdlib=libc++` を付けたときの libc++ のヘッダなど）は、ファイル名。インストール先は、調べる場所からは除かない。その下に置いた `include-dirs` も調べる。
- インクルードした側のディレクトリにしかないヘッダは調べない。`#include "..."` はそこを最初に探すため、先に見つかる場所がない。
- リンクなら、`links` のすべての名前の、上のライブラリのファイル名（`lib-dirs` で見つからず、システムから読んだものも含む）。

調べる場所と名前の組み合わせのうち、記録した時点でなかったものが現れていれば、その手順を実行する。記録した時点ですでにあったもの（検索の順で後ろにあり、読まれなかったもの）は変更とみなさない。ただし、手順を始めた時刻（下記）以降に更新されたものがあれば、入力と同じく手順を記録しない（コンパイラが見たのが作られる前か後か分からないため）。

- 理由: 検索の順はコンパイラごとに異なる。順を再現せずに、検索され得る場所をすべて調べ、記録した時点との違いだけを見れば、どのコンパイラでも見逃さず、関係のない同名ファイルで毎回実行し直すこともない。余分に実行するのは、読んだヘッダやライブラリと同じ名前のファイルが、検索の順で後ろの場所に新しく現れたときだけ。

更新時刻かサイズだけが違い、ハッシュが同じ入力は、変更なしとして記録を更新する。

失敗した手順は記録しない。次のビルドで必ず実行する。

手順の実行中に更新された入力がある場合も記録しない（コンパイラが読んだのが更新の前か後か分からないため）。次のビルドで実行する。

**手順を始めた時刻**は、ファイルシステムの時計で測る。手順を始める直前に、その手順の出力の隣に空のファイル（`<出力>.cuno-start`）を新しく作り、その更新時刻と、そのときの cuno のプロセスの時計の、早い方を手順を始めた時刻とする。この時刻以降に更新された入力は、実行中に更新されたものとして扱う。このファイルを作れないとき、またはその更新時刻がプロセスの時計より 2 秒以上前のときは、cuno のプロセスの時計で始めた時刻を測り、更新時刻の秒より下によらず、その 2 秒前以降に更新された入力を、実行中に更新されたものとして扱う。

- 理由: 入力の更新時刻を刻むのはファイルシステムの時計で、cuno のプロセスが読む時計とは刻みが違う。開始の直後に保存したファイルの更新時刻が、プロセスの時計で測った開始より前になることがある（Windows で数ミリ秒から十数ミリ秒）。同じファイルシステムの時計で刻んだ時刻どうしを比べれば、刻みの違いで取り違えない。プロセスの時計で比べて 2 秒の余裕を見る方法では、開始より 2 秒前以降に保存された入力があると手順を記録できず、編集の直後のビルドでコンパイルした手順が、次のビルドでもう一度コンパイルされる（#871）。
- 理由（早い方を取る）: 出力のディレクトリが、入力と時計の違うボリューム（ネットワーク共有など）にあり、その時計が進んでいると、ファイルの更新時刻だけでは、実行中の編集を開始より前のものと取り違え、古い内容のまま最新と判断する。プロセスの時計の方が早ければそちらで比べ、取り違えない。逆にその時計が大きく遅れていると、すべての入力が実行中に更新されたように見えて、毎回黙ってコンパイルし直すため、2 秒以上遅れていればファイルを使わない。

更新時刻の秒より下がちょうど 0 の入力は、時計の粗いファイルシステム（FAT 系は 2 秒単位）にあるものとして、手順を始めた時刻の 2 秒前以降に更新されていれば、実行中に更新されたものとして扱う。

- 理由: 入力が、開始の時刻を測ったファイルと別の、時計の粗いファイルシステムにあると、更新時刻が切り捨てられ、開始の直後に保存したものが開始より前に見えるため。秒より下がちょうど 0 になるのは、そうしたファイルシステムのほか、時刻を秒で付けるツールで書いた場合もある。後者に余裕を見るのは不要だが、その代償は次のビルドでもう一度コンパイルすることだけ。

同じビルドの中で cuno が手順の開始前に書き終えた入力（リンクが読むオブジェクトや、カスタムルールが生成したソースやヘッダなど）は、実行中に更新されたものとして扱わない。

- 理由: cuno 自身が書き終えてから手順を始めるので、利用者の編集と競合しない。

**ビルドの開始時の状態で判定する**: 手順を実行するかどうかの判定のため、入力の更新時刻とサイズは、ビルドの中で 1 つのファイルにつき 1 回だけ調べ、そのビルドの判定ではその値を使う。ビルドの途中で入力が編集されても、そのビルドの判定は開始時の状態で行い、編集は次のビルドで変更として見つかる（記録には開始時の状態を書くため）。同じビルドの中で cuno が書くファイル（オブジェクトや、カスタムルールが生成したヘッダなど）は、それを読む手順を判定する前に書き終わる。手順は、待つ手順が終わってから判定するためで、書いた後の値で判定される。

- 理由: 手順ごとにすべての入力の更新時刻を調べると、何も変えていないビルドでも、手順の数だけ同じヘッダを調べ、並列にするほど遅くなっていた（#868）。ビルドの途中の編集をそのビルドで拾わなくても、次のビルドで必ず拾うので、古いコードのまま成功と報告し続けることはない。

実行した手順を記録するときは、その入力の更新時刻とサイズをもう一度調べ、ビルドで最初に調べた値と違うものがあれば、その手順を記録しない。次のビルドで実行する。手順が待った手順の出力は調べ直さない（cuno が手順の開始前に書き終えたもので、利用者の編集と競合しないため）。

- 理由: 記録にはビルドの開始時の状態を書くので、ビルドの途中で入力が編集され、手順の実行中に元に戻されると、手順は編集後の内容を読んだのに、記録は元の内容のものになる。次のビルドでは、更新時刻は違っても中身のハッシュが記録と同じなので、古いオブジェクトのまま最新と判断していた（#1121）。調べ直すのは実行した手順の入力だけで、何も変えていないビルドの速さは変わらない。

更新時刻が、手順を終えて記録する時点より後（未来）の入力も、実行中に更新されたかどうかを時刻で判断できないため、記録しない。その入力の時刻を過ぎるまで、ビルドのたびにその手順を実行する。

このとき、ビルドごとにファイル 1 つにつき 1 回、次の警告を出す。`<path>` はプロジェクトのルートからの相対。ルートの外のものは絶対パス。

```text
warning: <path> is dated in the future, so what reads it is built again on every build until then
```

1 つの手順が未来のファイルを複数読んだ場合は、そのすべてを出す。検索され得る場所の同じ名前のファイル（上の「同じ名前のファイルの出現」）の更新時刻が未来の場合も、同じように扱い、同じ警告を出す。終了コードは変えない。

- 理由: 未来の時刻は、時計が進んでいた（後から直した）、時刻ごと展開したアーカイブや checkout、時計が進んだネットワーク共有などで付く。時刻が未来だと、手順の実行中に編集されたかどうかを時刻から判断できないため、記録すると古いコードのまま成功と報告し得る。記録せずに実行し直せば結果は正しく、警告で理由が分かる（`touch` などで時刻を直せば止まる）。

成功した手順の出力（コンパイラが表示した警告など）も記録とともに保存し、最新で実行しなかった手順は、それをそのまま表示する（[コマンドの仕様](commands.md#形式)）。出力のなかった手順は何も保存しない。

`cuno check` の手順（ソース 1 つの確認）も同じように判定する。確認は出力を作らないため、成功したときに cuno が中身のないファイルを出力の代わりに置く。このファイルは記録と同じく cuno 内部のもの。

理由:

- 「入力が出力より新しいか」だけで判定すると、更新時刻の古いファイルに戻した場合（バックアップからの復元など）を見逃し、古いコードのまま成功と報告する。記録した値と比べれば、時刻が戻っても違いとして分かる。
- 毎回すべてのハッシュを取ると、何も変えていないビルドでも、標準ヘッダや Windows のヘッダ（数千ファイル）を毎回読むことになる。更新時刻とサイズが同じものは読まない。
- 見逃すのは次の場合で、そのときは古いコードのまま成功と報告する。
  - 更新時刻もサイズも同じで中身だけが違う場合。更新時刻が同じになるのは、記録した後、更新時刻の刻み（上の、2 秒の余裕の理由を参照）の中で同じ大きさに書き直したときだけで、人が編集して起きることはない。ツールやテストがファイルを素早く書き直すと起き得る。
  - `__has_include` で見つからなかったヘッダを、後から作った場合。読んだファイルがないため、調べる名前がない。
  - `#include "../common/x.h"` のように、検索ディレクトリから `..` で外に出る名前で読んだヘッダについて、先に見つかる場所に同じ名前のヘッダを作った場合。調べる名前は検索ディレクトリの中からの相対パスで、`..` を含む名前は調べない。
  - コンパイラ自身のディレクトリ（`INCLUDE` や、Clang に付属するヘッダのディレクトリ）に、ファイルを後から足した場合。ここは調べる場所に含めない。ツールセットや SDK の更新は `INCLUDE` の値を、Clang の更新はコンパイラのバージョンを変えるため、どちらもコマンドラインの違いとして分かる。
  - インラインアセンブリの `.incbin` で読んだファイルを変えた場合。コンパイラの依存ファイルに現れないため、入力として記録されない。ファイルの中身をプログラムに埋め込むなら、`#embed`（MSVC の cl は対応していない）か、そのファイルからソースやヘッダを生成する[カスタムルール](#カスタムルール)を使えば、変更が拾われる。

記録は出力先の中（`target/<プロファイル名>/`）に置く。形式は cuno 内部のもので、利用者が読むものではない。cuno のバージョンが変わった、または読めない記録は、ないものとして扱う（その手順を実行する）。

**記録をまとめたファイル**: 手順ごとの記録に加えて、プロファイルのディレクトリ（`target/<プロファイル名>/`）に、記録をまとめたファイル `.cuno-records` を置く。ビルドの開始時に 1 回読み、終わりに、後のビルドが使える分が増えるときだけ書く（一時ファイルに書いてから置き換える）。正しいのは手順ごとの記録で、まとめたファイルは、それを読む手間を省くためだけに使う。読めない、または cuno のバージョンが違うまとめたファイルは、ないものとして扱う。

- 手順ごとに、その手順の記録の中身と、印（その中身を読む直前に調べた、記録のファイルの更新時刻とサイズ）と、読んだ時刻（それを読んだビルドの開始時刻）を持つ。ビルドの開始時刻は、ファイルシステムの時計で測る。ビルドの最初に `.cuno-records-start` を新しく作り、その更新時刻とする。作れないときは、まとめたファイルを使わない。
- 手順を判定するとき、その手順の記録のファイルの更新時刻とサイズが印と同じで、かつ印の時刻が読んだ時刻より 2 秒以上前のときだけ、まとめたファイルの中身を使う。そうでなければ、手順ごとの記録を読む。
- 書くときは、そのビルドで判定した手順の分に加えて、ほかのビルド（`test`、`-p` で選ばなかったメンバー、依存のレシピ）の分のうち、印が記録のファイルとまだ同じものを残す。
- 理由: 何もしないビルドの時間のうち、手順ごとの記録を 1 つずつ読んで解析する部分が大きい（1,000 ソースで 70〜100 ms）。記録の大部分は、同じパスと時刻の繰り返しなので、それぞれを 1 回だけ書くと、読む量が 30 分の 1 ほどになる。
- 理由（印）: 手順を実行するときは、まずその記録のファイルを消し、終わったら新しく書くので、その更新時刻が変わる。中断したビルドや、同時に動く別のビルドが記録を書き直していれば、まとめたファイルの古い中身は使われない。出力の更新時刻を印にすると、時刻を保ったまま書かれる出力（時刻ごと展開したアーカイブなど）で書き直しを見逃し、古いコードのまま成功と報告する。
- 理由（2 秒）: 時計の粗いファイルシステム（FAT32 は 2 秒刻み）では、同じ刻みの中で書き直した記録の更新時刻が変わらない。読んだ時点で印が 2 秒以上前なら、その後の書き直しは必ず別の刻みに入る。読んだ時刻を、書いた時刻ではなく読んだビルドの開始時刻で測るのは、同時に動く遅いビルドが、刻みの中で書き直される前に読んだ中身を、後から書くことがあるため。手順を実行したビルドから 2 秒たつまでは、何もしないビルドも手順ごとの記録を読み、まとめたファイルは書かない（使える分ができないため）。その後の最初のビルドが書き、それで落ち着く。
- 見逃すのは、ファイルの更新時刻の刻みが 2 秒より粗いファイルシステム、複数のマシンが共有フォルダ越しに同じツリーをビルドし、ファイルの状態のキャッシュが共有されない場合、時計を戻した場合。更新時刻がまったく動かないファイルシステムでは、印が読んだ時刻より前にならないので、まとめたファイルは使われない。

`-v` では、実行する手順ごとに、その `Running` の行の前に、記録と比べて最初に違った点を状態行 `Dirty <出力>: <理由>` で出す（`<出力>` は手順の出力のパスで、ビルドを実行する場所からの相対。パスは手順が読んだ形で示し、リンクの先には置き換えない）。最新と判定した手順には出さない。理由は、判定がその手順を最新でないとした分かれ目そのもので、次のどれか 1 つ。

| 理由 | 表示 |
|---|---|
| 読める記録がない（初めてのビルド、前回の失敗、手順の実行中に入力が書き換えられた、未来の時刻のファイルで記録しなかった） | `no record of an earlier build` |
| コマンドライン（コンパイラの場所とバージョンを含む）、またはコンパイラに効く環境が違う | `the command changed (the compiler, its arguments or its environment)` |
| 出力、または一緒に作るファイルがない | `` `<パス>` is missing `` |
| 読んだ入力の中身が違う | `` `<パス>` changed `` |
| 前に読んだ入力が読めない | `` `<パス>` cannot be read `` |
| 読んだファイルを探す場所に、同じ名前のファイルが現れた（探す順で前でも後でも。「同じ名前のファイルの出現」） | `` `<パス>` appeared where a file the step read is searched for `` |

- 理由: 思ったより多く、または少なく作り直されたとき、利用者が `target/` を消す以外に原因を知る方法がないため。判定と別に理由を計算すると、判定とずれることがあるので、判定が返す値をそのまま出す。

## 既定のインクルードパス

`Cuno.toml` の `include-dirs` とは別に、cuno が常に追加するインクルードパス。

| パス | 理由 |
|---|---|
| `src/` | パッケージ本体のヘッダを `#include "calc.h"` のように参照できるように |
| ルールの生成先のディレクトリ（パッケージにルールがあるときだけ） | ルールが作ったヘッダを参照できるように（[カスタムルール](#カスタムルール)）。`src/` の後なので、同じ名前があれば `src/` のものが見つかる |
| `include/` | `[lib]` のパッケージの公開ヘッダ（`[lib] public-headers`。[プロジェクト構成の仕様](project-layout.md#ライブラリ)） |
| ルールを実行した依存の生成先のディレクトリ | 依存のルールが作ったヘッダを参照できるように（[カスタムルール](#カスタムルール)の「依存のルール」）。依存ごとに、その依存の公開ヘッダのディレクトリの直前に置く。依存自身のコンパイル（`src/`、生成先、公開ヘッダの順）と同じ順なので、同じ名前のヘッダが両方にあっても、依存とそれを使う側が同じものを見つける |
| 依存の公開ヘッダのディレクトリ | 依存（依存の依存を含む）のヘッダを参照できるように（[依存ライブラリの仕様](dependencies.md#依存とともにビルドする)） |
| 同梱ヘッダの場所（`<管理ディレクトリ>/include/<cuno のバージョン>/`） | **通常ビルドでも常に追加**する。`#include <cuno/test.h>` を `#ifdef CUNO_TEST` で囲まずに書いても、通常ビルドがエラーにならないように |

## 設定とフラグの対応

`Cuno.toml` の設定と、cuno が常に付けるフラグを、各コンパイラの引数にどう変換するかの一覧。フラグの対応はここだけに書き、他の文書はここを参照する。

`clang` は GNU 形式の Clang（対象は、Windows では `x86_64-pc-windows-msvc`。Linux ではコンパイラの既定で、cuno は `--target` を渡さない。[ツールチェーンの仕様](toolchain.md#linux)）。`GCC` は、Windows では MinGW-w64 の GCC（対象は `x86_64-w64-mingw32`。[ツールチェーンの仕様](toolchain.md#mingwgcc)）。

どの対応も、実際の cl・clang-cl・clang・GCC で確かめたもの。

### 常に付けるフラグ

| 対象 | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| 常に | `/nologo` `/utf-8` | `/nologo` `/utf-8` `--target=x86_64-pc-windows-msvc` | `--target=x86_64-pc-windows-msvc` | `-pipe`（[ツールチェーンの仕様](toolchain.md#mingwgcc)） |
| C++ のとき | `/Zc:__cplusplus` | `/Zc:__cplusplus` | — | — |
| ビルド / `check` | `/c` / `/c`（ビルドと同じ。下記） | `/c` / `/Zs` | `-c` / `-fsyntax-only` | `-c` / `-c`（ビルドと同じ。下記） |
| 言語（ソースごと） | `/TC` / `/TP` | `/TC` / `/TP` | `-x c` / `-x c++` | `-x c` / `-x c++` |
| オブジェクトファイル（ビルドのとき） | `/Fo<obj>` | `/Fo<obj>` | `-o <obj>` | `-o <obj>` |
| ヘッダ依存（ビルドと `check` のとき） | `/sourceDependencies <file>` | `/clang:-MD /clang:-MF<file>` | `-MD -MF <file>` | `-MD -MF <file>` |

`--target=x86_64-pc-windows-msvc` は Windows だけで付ける。Linux では `--target` を付けず、コンパイラの既定の対象でビルドする（[ツールチェーンの仕様](toolchain.md#linux)）。

ヘッダ依存のファイル `<file>` は、オブジェクトファイルの拡張子を `.json`（MSVC）または `.d`（clang-cl、clang、GCC）に替えたもの。`check` でも同じ名前を使う。

- 理由: オブジェクトを作らない `check` も、同じ仕組みで変更のないソースを確認し直さないため。

MSVC と GCC の `check` は、ビルドと同じコンパイル（同じコマンド、同じオブジェクトファイル）をリンクなしで行う。作ったオブジェクトと記録はビルドのものそのものなので、続くビルドはリンクだけを行う。

- 理由: MSVC の `/Zs` は、コード生成の段階で出る診断を出さない。たとえば、値を返さない関数（C4716）は既定の設定で、未初期化の変数（C4700・C4701）と、値を返さない経路のある関数（C4715）は `warnings-as-errors` のときに、ビルドでは失敗になるが `/Zs` では出ない。`/Zs` のままでは、`check` が成功と報告したのにビルドが失敗する。clang-cl と clang の `/Zs`・`-fsyntax-only` はこれらを出すので、`check` はコード生成をせず速いままにする。
  - GCC も同じ理由による。配列の範囲外の参照（`-Warray-bounds`）やバッファのあふれ（`-Wstringop-overflow`）などは最適化の段階で出るため `-fsyntax-only` では出ず、`-O2` で `-Wall` と `warnings-as-errors` のビルドだけが失敗する。
- 代償: MSVC と GCC の `check` はコード生成をするぶん、`/Zs`・`-fsyntax-only` より遅い。ただし作ったオブジェクトは捨てずにビルドが使うので、`check` の後のビルドで同じ作業を繰り返さない。

この表のフラグ（言語、ソース、オブジェクトファイル、ヘッダ依存）は、`[build.<compiler>] flags` の後に付ける。依存ファイルを cuno が読むため、利用者の `-MF` 等より cuno のものを優先する。依存ファイルに複数の規則がある場合（利用者の `-MP` など）は最初の規則だけを読む。

### コンパイル

| 設定 | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| `cxx-std` `c++17` / `c++20` / `c++23` | `/std:c++17` / `/std:c++20` / `/std:c++23`（cl 19.52 以上） | `/std:c++17` / `/std:c++20` / `/clang:-std=c++23` | `-std=c++17` / `-std=c++20` / `-std=c++23` | `-std=c++17` / `-std=c++20` / `-std=c++23`（GCC 11 以上） |
| `c-std` `c11` / `c17` / `c23` | `/std:c11` / `/std:c17` / `/std:clatest`（cl 19.37 以上） | `/std:c11` / `/std:c17` / `/clang:-std=c2x` | `-std=c11` / `-std=c17` / `-std=c2x` | `-std=c11` / `-std=c17` / `-std=c2x` |
| `warnings` `default` / `all` / `pedantic` | なし / `/W4` / `/W4 /permissive-` | なし / `/W4` / `/W4 -Wpedantic` | なし / `-Wall -Wextra` / `-Wall -Wextra -Wpedantic` | なし / `-Wall -Wextra` / `-Wall -Wextra -Wpedantic` |
| `warnings-as-errors = true` | `/WX` | `/WX` | `-Werror` | `-Werror` |
| `defines`、テストのビルド（`CUNO_TEST`） | `/D<define>` | `/D<define>` | `-D<define>` | `-D<define>` |
| テストのビルドの C のファイル（ファイルごとの値。[テストの仕様](testing.md#共通ルール)） | `/DCUNO_TEST_UNIT=<値>`（ソースの直前） | — | — | — |
| インクルードパス（`src/`、ルールの生成先のディレクトリ、`[lib]` の公開ヘッダのディレクトリ、依存ごとに、ルールを実行した依存の生成先のディレクトリとその依存の公開ヘッダのディレクトリ（[依存ライブラリの仕様](dependencies.md#依存とともにビルドする)）、同梱ヘッダの場所、`include-dirs` の順） | `/I<dir>` | `/I<dir>` | `-I<dir>` | `-I<dir>` |
| レシピインデックスのライブラリの公開ヘッダのディレクトリ（システムヘッダとして。上のインクルードパスの後。`exceptions` か `rtti` が `false` なら、上のインクルードパスに加える。[依存ライブラリの仕様](dependencies.md#依存とともにビルドする)） | `/external:I<dir>`（1 つ以上あれば `/external:W0` を 1 回） | `/external:I<dir>`（同じ） | `-isystem<dir>` | `-isystem<dir>` |
| `runtime` `dynamic` / `static`（Windows だけ。下記） | `/MD` / `/MT` | `/MD` / `/MT` | `-fms-runtime-lib=dll` / `-fms-runtime-lib=static` | なし（リンクで指定。下記） |
| `[lib] kind = "shared"` のパッケージのソース（Linux だけ。[プロジェクト構成の仕様](project-layout.md#ライブラリ)） | — | — | `-fPIC -fvisibility=hidden` | `-fPIC -fvisibility=hidden` |
| `[lib] kind = "static"` のパッケージのソース（Linux だけ） | — | — | `-fPIC` | `-fPIC` |
| `exceptions`（C++）`true` / `false` | `/EHsc` / `/we4530 /D_HAS_EXCEPTIONS=0` | `/EHsc` / `/D_HAS_EXCEPTIONS=0` | なし / `-fno-exceptions -D_HAS_EXCEPTIONS=0` | なし / `-fno-exceptions` |
| `rtti = false`（C++） | `/GR- /we4541` | `/GR- -Werror=rtti` | `-fno-rtti` | `-fno-rtti` |
| `opt-level` `0` / `1` / `2` / `3` / `"s"` | `/Od` / `/O2` / `/O2` / `/O2` / `/O1` | MSVC と同じ | `-O0` / `-O1` / `-O2` / `-O3` / `-Os` | `-O0` / `-O1` / `-O2` / `-O3` / `-Os` |
| `debug-info = true` | `/Z7` | `/Z7` | `-g` | `-g` |
| `debug-assertions = false` | `/DNDEBUG` | `/DNDEBUG` | `-DNDEBUG` | `-DNDEBUG` |
| `lto = true` | `/GL` | `-flto` | `-flto` | `-flto -ffat-lto-objects` |
| `[build.<compiler>] flags` | 設定から作るフラグの後にそのまま | 設定から作るフラグの後にそのまま | 設定から作るフラグの後にそのまま | 設定から作るフラグの後にそのまま |

Linux では、コンパイルには `runtime` の行の引数をどのコンパイラにも付けない。`runtime = "static"` は、リンクで GCC のランタイムと C++ の標準ライブラリを取り込む（下の「リンク」）。

- 理由: `-fms-runtime-lib` は MSVC の C ランタイムを選ぶ引数で、Linux の Clang には意味がない。付けると Clang は `argument unused during compilation` と警告し、`warnings-as-errors` ではすべてのコンパイルが失敗する（Ubuntu 24.04 の Clang 18 で確認）。Linux でランタイムを取り込むかどうかは、コンパイルではなくリンクで決まる（下の「リンク」）。

`[lib] kind = "shared"` のパッケージのソース（本体、エントリファイル、テスト。本体は実行ファイルとテストにも使う）は、Linux では `-fPIC -fvisibility=hidden` でコンパイルする。`runtime` の行の直後に置く。

- 理由: `-fPIC` は `.so` に入れるオブジェクトに要る。`-fvisibility=hidden` は、`<NAME>_API` を付けたものだけを公開するため（[プロジェクト構成の仕様](project-layout.md#ライブラリ)）。

`[lib] kind = "static"` のパッケージのソースも、Linux では `-fPIC` でコンパイルする（同じ位置。`-fvisibility=hidden` は付けない）。

- 理由: static のライブラリは、それに依存する shared のライブラリの `.so` に取り込まれることがある。位置独立でないオブジェクト（Ubuntu の GCC・Clang の既定の `-fPIE` を含む）がグローバルなデータを使うと、`.so` のリンクが `relocation R_X86_64_PC32 against symbol ... can not be used when making a shared object; recompile with -fPIC` で失敗する（Ubuntu 24.04 の GCC 13 で確認）。どこに取り込まれるかはライブラリのビルドでは決まらないので、いつも付ける。`-fvisibility=hidden` を付けないのは、static のライブラリは `<NAME>_API` で公開を示さず（空）、隠すと、それを取り込んだ `.so` を通して使う側から見えなくなるため。

### ハードニング

`hardening = "standard"`（[設定ファイルの仕様](manifest.md#build)）は、ルートのパッケージと、cuno がそれと一緒にビルドする依存（パス依存、ワークスペースのメンバー）のソースのコンパイルに次を渡す。リンクと、レシピのビルドは変えない。

| 検査 | MSVC・clang-cl・Windows の clang（MSVC STL） | GCC・Linux の clang（libstdc++）| Apple Clang・macOS の clang（libc++） |
|---|---|---|---|
| 標準ライブラリの範囲の検査（C++） | `_MSVC_STL_HARDENING=1` | `_GLIBCXX_ASSERTIONS` | `_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_FAST` |
| `_FORTIFY_SOURCE` | なし | `-U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=3` | 同左 |
| スタックの保護 | cl と clang-cl はなし（`/GS` が既定で有効）。Windows の clang は `-fstack-protector-strong` | `-fstack-protector-strong` | 同左 |

- 標準ライブラリの列は、ターゲットで使う標準ライブラリで選ぶ。Windows の clang（MSVC のターゲット）は MSVC STL、MinGW の GCC は libstdc++ を使う。C のソースには標準ライブラリの定義を渡さない。
- MSVC STL の強化は、Visual Studio 2022 17.14（MSVC のツールセット 14.44、cl 19.44）からある。それより古いツールセットでは、`hardening = "standard"` はエラー（終了コード 3）。`compile_commands.json` を書くときも同じ。

  ```text
  error: `hardening = "standard"` needs the MSVC STL of Visual Studio 2022 17.14 or later (cl 19.44); this toolset's cl is <バージョン>
  help: use Visual Studio 2022 17.14 or later, or set hardening = "none"
  ```

  - 理由: 古い STL はこの定義を黙って無視し、検査のないビルドが成功する。
- 依存の `hardening` ではなく、ルートの値を使う。
  - 理由: 標準ライブラリのインライン関数は、プログラムの中で 1 つのコピーだけがリンクされる。依存だけを強化すると、最適化しないビルドでは、リンカーがルートの検査のないコピーを残し、依存の中の範囲外のアクセスでも止まらない（MSVC、clang-cl、clang で確認）。
- パッケージが、その標準ライブラリのマクロ（`_MSVC_STL_HARDENING` など）を `defines` か `flags` で自分で定義したときは、cuno は付けず、その値のままにする。
- `_FORTIFY_SOURCE` は、最適化したビルド（`opt-level` が `0` でない）にだけ付ける。
  - 理由: 最適化しないビルドでは働かず、glibc は `_FORTIFY_SOURCE requires compiling with optimization (-O)` と警告するので、`warnings-as-errors` ではビルドが失敗する。
  - `-U` を先に付けるのは、ディストリビューションの GCC が既定で定義していることがあり、定義し直すと警告になり、`warnings-as-errors` ではビルドが失敗するため。
  - 水準は最も高い `3`。Ubuntu 24.04 の GCC は、最適化したビルドで既定で `3` を定義するので、それより低い水準を付けると、検査を弱めることになる。
  - パッケージが `_FORTIFY_SOURCE` を `defines` か `flags` で自分で定義したとき（`-U` も含む）は、cuno は付けず、その値のままにする。
  - MinGW の GCC 12 より前は水準 `3` に対応しない。MinGW のヘッダは「水準 `2` を使う」と警告するので、`warnings-as-errors` ではビルドが失敗すると思われる（ヘッダで読んだだけで、動かしては確かめていない）。
- Windows の clang（GNU 形式のドライバー）は、cl や clang-cl と違い、既定ではスタックを保護しない（clang 22 で確認）。
- `sanitize` が `"address"` を含むプロファイルでは、`_FORTIFY_SOURCE` を付けない。
  - 理由: AddressSanitizer が同じ関数を自分で調べる。両方を付けると、どちらの報告になるかがコンパイラごとに変わる。
- MSVC の `/sdl` は付けない。
  - 理由: `/sdl` は非推奨の関数（`strcpy` など）の警告をエラーにするので、MSVC でだけコンパイルが止まる。実行時の検査だけを足し、コンパイルの結果は変えない。安全でない関数を使わないことは、lint の `no-unsafe-functions` ルール（[開発ツールの仕様](dev-tools.md#rules)）で確かめる。
- 検査に引っかかったプログラムの止まり方は、コンパイラごとに違う。テストでは、どれもほかのクラッシュと同じく失敗になる。
  - MSVC STL の範囲の検査: cl では `__fastfail`（終了コード `0xC0000409`）、clang-cl と clang では `__builtin_verbose_trap`（`0xC000001D`、illegal instruction）。
  - libstdc++ の範囲の検査、`_FORTIFY_SOURCE`、スタックの保護: `abort`（Windows の MinGW では `0xC0000409`）。
- libc++ の `_LIBCPP_HARDENING_MODE` は libc++ 18 からで、それより古い libc++ は黙って無視する。macOS では確かめていない。

### サニタイザ

プロファイルの `sanitize`（[設定ファイルの仕様](manifest.md#profilename)）を、次の引数にする。コンパイルとリンクの両方に付ける（MSVC はコンパイルだけ。`link.exe` はオブジェクトから AddressSanitizer のライブラリを選ぶ。リンクの違いは表の下）。

| コンパイラ | `"address"` | `"undefined"` | `"thread"` |
|---|---|---|---|
| MSVC | `/fsanitize=address /Oi /wd5072` | エラー（終了コード 3） | エラー（終了コード 3） |
| clang-cl | `-fsanitize=address` | `-fsanitize=undefined` | エラー（終了コード 3） |
| clang（Windows） | `-fsanitize=address` | `-fsanitize=undefined` | エラー（終了コード 3） |
| GCC（Windows、MinGW） | エラー（終了コード 3） | エラー（終了コード 3） | エラー（終了コード 3） |
| GCC・Clang（Linux）、Apple Clang | `-fsanitize=address` | `-fsanitize=undefined` | `-fsanitize=thread` |

- 並べたときは、1 つの引数にまとめる（`-fsanitize=address,undefined`、`-fsanitize=undefined,thread`）。
- `"undefined"` を含むときは、`-fno-sanitize-recover=undefined` も付ける（コンパイルと、ドライバーを通すリンクの両方。レシピの CMake にも）。UndefinedBehaviorSanitizer は、最初に報告したところでプログラムを止める。
  - 理由: 既定の UndefinedBehaviorSanitizer は報告してもプログラムを続けるので、未定義動作を起こしたテストが成功と報告され、通ったテストの出力は表示されないので報告も見えなかった（#1162）。AddressSanitizer と同じく止めれば、テストはほかのクラッシュと同じく失敗し、報告はその出力に出る。実行時の環境変数（`UBSAN_OPTIONS=halt_on_error=1`）にしないのは、cuno の外で動かしたときも同じに止めるため。
  - 理由（リンクにも付ける）: GCC は LTO のとき、検査の多く（符号付き整数のあふれなど）をリンクの段階で作り、リンクの設定に従う。リンクに付けないと、それらの検査は報告して続ける（Ubuntu 24.04 の GCC 13 で確認）。clang はコンパイルで決まるが、付けても変わらない。
- `"address"` と `"thread"` は並べられない。どのコンパイラでも、ビルドする前にエラー（終了コード 3）にする。

  ```text
  error: `sanitize` in profile `tsan` cannot hold both "address" and "thread"
  help: use one of them in this profile, and the other in a profile of its own
  ```

  - 理由: どのコンパイラも、この 2 つを 1 つのプログラムに入れられない（clang は `invalid argument '-fsanitize=address' not allowed with '-fsanitize=thread'`、GCC は `-fsanitize=thread is incompatible with -fsanitize=address` で止まる）。コンパイラのエラーより先に、どの設定かを示す。
- Windows の clang と clang-cl では、`"undefined"` だけを C の実行時ライブラリの DLL（`runtime = "dynamic"`、既定）で使い、パッケージか依存に C++ のコードがあるときは、エラー（終了コード 3）にする。LLVM の UndefinedBehaviorSanitizer の C++ の実行時ライブラリは静的な C の実行時ライブラリ用しかなく、リンクできないため（`/failifmismatch`）。`runtime = "static"` にするか、`"address"` も並べれば使える（AddressSanitizer の DLL が UndefinedBehaviorSanitizer も含む）。
- MSVC の `/Oi`: cl の AddressSanitizer は、重なる範囲への `memcpy`（`memcpy-param-overlap`）を、`memcpy` を組み込みで扱うときにだけ確かめる。`/Od`（`opt-level = 0`）はそれをしないので、加える。正しいプログラムの動きは変わらない。
- MSVC の `/wd5072`: デバッグ情報なし（`debug-info = false`）で AddressSanitizer を使うと、cl は警告 C5072 を出し、`warnings-as-errors` ではビルドが失敗する。設定どおりのビルドが通るように止める。報告には行が出ず、実行ファイルの中の位置だけになる。
- リンクの違い:
  - clang-cl は、リンクにもコンパイルと同じ `/MD`・`/MT`（`runtime`）を加える。ドライバは、指定された C ランタイムに合う AddressSanitizer のライブラリを選び、指定がなければ静的なもの用を選ぶため。
  - Windows の clang は、`runtime = "dynamic"` で `"address"` のとき、リンクに `-fsanitize=address` を付けず、AddressSanitizer のライブラリを名前で渡す（`clang_rt.asan_dynamic-x86_64.lib` と `-Wl,-wholearchive:clang_rt.asan_dynamic_runtime_thunk-x86_64.lib`。下記の実行時ライブラリと同じディレクトリのもの）。ドライバは `-fms-runtime-lib` を無視して静的な C ランタイム用のものを選び、DLL の C ランタイムでコンパイルしたオブジェクトとリンクが重なる（`duplicate symbol: malloc` など）ため。
- エラーの文はコンパイラと値を示す。

  ```text
  error: msvc does not support `sanitize = ["undefined"]` in profile `asan`
  help: use clang or clang-cl for "undefined", or remove it from the profile
  ```

  - 理由: MSVC には UndefinedBehaviorSanitizer がない。MinGW の GCC は、AddressSanitizer・UndefinedBehaviorSanitizer の実行時ライブラリを同梱していない（GCC 16.2 で、リンクが `__asan_*` の未定義で失敗することを確認）。Windows のどのコンパイラにも ThreadSanitizer はない（clang 22 と clang-cl 22 は `unsupported option '-fsanitize=thread' for target 'x86_64-pc-windows-msvc'` で止まる）。黙って付けずにビルドすると、サニタイザなしの結果を、確かめたものと取り違える。
- `"thread"` を拒むときのヘルプは、Linux の clang か GCC、macOS の Apple Clang を使うよう案内する（`help: use clang or gcc on Linux, or Apple Clang on macOS, for "thread", or remove it from the profile`）。
- Linux の GCC の ThreadSanitizer は、カーネルによっては、プログラムの起動時に `FATAL: ThreadSanitizer: unexpected memory mapping` で止まる（Ubuntu 24.04 の GCC 13 を、WSL のカーネルで確認。clang 18 は動いた）。cuno は起動の環境を変えず、そのプログラムやテストは失敗として報告される。clang か GCC 15 以降を使うか、`setarch -R` で起動する（GCC 15 の ThreadSanitizer は、この場合に配置をずらさずに起動し直す。GCC 14 以前にはない）。
- Windows では、AddressSanitizer の実行時ライブラリ（DLL）を、`cuno run`・`cuno test` で起動するプログラムの `PATH` の先頭に置く。MSVC では `cl.exe` と同じディレクトリ、clang-cl・clang では LLVM の `lib/clang/<バージョン>/lib/windows`（`clang_rt.asan_dynamic-x86_64.dll` を持つもの）。
  - 理由: これがないと、プログラムは起動時に DLL がないと終わる（`0xC0000135`）。手で `PATH` を設定させない。
  - 見つからないときは、`warning:` で知らせる（そのままでは、そのプログラムは起動しない）。コンパイラがサニタイザの指定を拒否する組み合わせ（MinGW の GCC の `"address"` など）では探さず、拒否のエラーだけを出す。
  - `runtime = "static"` でも、AddressSanitizer を付けたプログラムはこの DLL を使う（どのコンパイラでも）。
- Linux の clang では、サニタイザ（AddressSanitizer・UndefinedBehaviorSanitizer・ThreadSanitizer）の実行時ライブラリを、使えるときは共有ライブラリで使う。cuno のプログラム・テスト・`shared` のライブラリのリンクと、CMake で作るレシピのリンクのすべてに `-shared-libsan` を付け、実行時ライブラリのディレクトリを RUNPATH に書く（`-Xlinker -rpath -Xlinker <ディレクトリ>`。カンマを含むパスも分割されない形。レシピには CMake の `SHELL:` の 1 項目で渡す）。
  - 使えるとき: clang に `-print-runtime-dir` で尋ねたディレクトリに、プロファイルが使う実行時ライブラリの共有ライブラリがあり、`readelf -rW` がそのファイルに、そのサニタイザの既定の設定を読む関数の再配置を示すとき。AddressSanitizer と UndefinedBehaviorSanitizer は `libclang_rt.asan-x86_64.so`（または `libclang_rt.asan.so`）と `__asan_default_options`、ThreadSanitizer は `libclang_rt.tsan-x86_64.so`（または `libclang_rt.tsan.so`）と `__tsan_default_options`。UndefinedBehaviorSanitizer だけのときにリンクされるのは `libclang_rt.ubsan_standalone` だが、AddressSanitizer のものの答えで代える（共有の実行時ライブラリを使い始めたときからの扱い）。どれかが欠けるとき（`readelf` がないときを含む）は、これまでどおり静的な実行時ライブラリを使う。
  - ThreadSanitizer は、`runtime = "static"` では共有にせず、静的な実行時ライブラリを使う。共有の ThreadSanitizer はアンワインダー（`_Unwind_Backtrace`）を C の実行時ライブラリの共有ライブラリに頼るが、静的な C の実行時ライブラリはそれを隠すので、リンクが失敗する（clang 18 で確認）。
  - 理由（共有にする理由）: clang は既定では実行時ライブラリを実行ファイルにだけ静的に入れ、共有ライブラリのリンクには入れない。そのため、自分のリンクで未定義のシンボルを拒む共有ライブラリ（`-Wl,--no-undefined` を付ける SDL3 など）はリンクできない。共有の実行時ライブラリなら、ライブラリもプログラムも同じものを使い、リンクできる（GCC は初めからこの形）。ライブラリだけを共有にすると `Your application is linked against incompatible ASan runtimes.` で止まるので、すべてのリンクに付ける。RUNPATH に書くので、`cuno run` を通さずに起動しても、デバッガからでも動く。レシピがビルドの途中で動かす補助のプログラムにも同じ RUNPATH を付ける。
  - 理由（確かめる理由）: `-Wl,-Bsymbolic-functions` 付きでリンクされた実行時ライブラリ（Ubuntu の LLVM 19.1.6 より前のパッケージ。Ubuntu 24.04 の clang 18 を含む）は、プログラムが定める `__asan_default_options`・`__ubsan_default_options` を無視する。共有にすると、最初の誤りで止まるよう定めたプログラムが続けて動き、終了コード 0 で終わる（成功と報告して誤る）。その再配置がない実行時ライブラリは、これを無視するものなので使わない。場所を clang に尋ねるのは、ラッパー（ccache など）やシンボリックリンクを通しても、ドライバがリンクするものと同じ実行時ライブラリを指すため。
  - 費用: LLVM をメジャーバージョンで上げて古いディレクトリが消えると、前のビルドは起動時に実行時ライブラリが見つからずに止まる（ビルドし直せば直る）。`LD_PRELOAD` を使うと、AddressSanitizer は `ASan runtime does not come first in initial library list` で止まる（GCC で作ったものと同じ）。静的な実行時ライブラリで作ったホスト（clang の既定のサニタイザで作ったゲームエンジンなど）に読み込ませる共有ライブラリは、`Your application is linked against incompatible ASan runtimes.` で止まる。
- 依存にも同じサニタイザを付ける。パス依存とワークスペースのメンバーはルートのプロファイルで、レシピで CMake を使ってビルドするものはルートのプロファイルの `sanitize` でビルドする（[依存ライブラリの仕様](dependencies.md#ビルド)）。
- サニタイザが有効かは、コードから分かる: AddressSanitizer は `__has_feature(address_sanitizer)`（Clang）と `__SANITIZE_ADDRESS__`（MSVC・GCC）、ThreadSanitizer は `__has_feature(thread_sanitizer)`（Clang）と `__SANITIZE_THREAD__`（GCC）。独自のメモリ割り当てを持つコードは、これで `ASAN_POISON_MEMORY_REGION` などを使い分けられる。
- どの行も、実際の cl 19.52・clang-cl 22・clang 22・MinGW GCC 16.2 で確かめた（Linux は Ubuntu 24.04 の GCC 13・Clang 18）。

### ライブラリの作成

`[lib]` のパッケージ（[プロジェクト構成の仕様](project-layout.md#ライブラリ)）は、本体のオブジェクトから次のものを作る。`header-only` は何も作らない。

| 設定 | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| `static` を作るツール | cl と同じディレクトリの `lib.exe`（`/NOLOGO /OUT:<ファイル>`） | clang-cl と同じディレクトリの `llvm-lib`（`/OUT:<ファイル>`） | clang と同じディレクトリの `llvm-lib`（`/OUT:<ファイル>`。Linux では clang と同じディレクトリの `llvm-ar`（`rcs <ファイル>`。下記）） | GCC と同じディレクトリの `ar`（`rcs <ファイル>`） |
| `static` のファイル | `<名前>.lib` | `<名前>.lib` | `<名前>.lib`（Linux では `lib<名前>.a`） | `lib<名前>.a` |
| `shared` のリンク | リンクと同じドライバに `/LD`、`/Fe:<dll>`、`/link /IMPLIB:<import>`（`debug-info` では `/PDB:<pdb>` も） | リンクと同じドライバに `/LD`、`/Fe:<dll>`、`/link /IMPLIB:<import>`（`debug-info` では `/PDB:<pdb>` も） | `-shared`、`-o <dll>`、`-Xlinker /implib:<import>`（`debug-info` では `-Xlinker /pdb:<pdb>` も） | `-shared`、`-o <dll>`、`-Xlinker --out-implib -Xlinker <import>` |
| `shared` のファイル | `<名前>.dll` と import `<名前>.lib`、`<名前>.pdb` | `<名前>.dll` と import `<名前>.lib`、`<名前>.pdb` | `<名前>.dll` と import `<名前>.lib`、`<名前>.pdb` | `<名前>.dll` と import `lib<名前>.dll.a` |
| `<NAME>_API`（`shared` の公開） | `/D<NAME>_API=__declspec(dllexport)` | `/D<NAME>_API=__declspec(dllexport)` | `-D<NAME>_API=__declspec(dllexport)` | `-D<NAME>_API=__declspec(dllexport)` |
| `<NAME>_API`（`static`、`header-only`） | `/D<NAME>_API=` | `/D<NAME>_API=` | `-D<NAME>_API=` | `-D<NAME>_API=` |

理由: `clang` は MSVC と同じ ABI（`--target=x86_64-pc-windows-msvc`）で作るので、ライブラリの形式も MSVC と同じにする。`llvm-lib` は LLVM に同梱されているので、ほかの道具を求めない。

Linux では、`shared` は clang と GCC とも、`-shared`、`-o <so>`、`-Wl,-soname,lib<名前>.so`、`-Wl,-rpath,$ORIGIN` でリンクする（下の「リンク」の `subsystem` の行の位置）。import ライブラリと PDB はない。`<NAME>_API` は、公開する印・取り込む印とも `-D<NAME>_API=__attribute__((visibility("default")))`（`static`・`header-only` は Windows と同じく空）。

- 理由: `-soname` が要るのは、依存する側が `.so` をパスで渡してリンクするため（import ライブラリがないため）。SONAME がないと、GNU の `ld` はそのパス（`target/debug/libm.so`）を実行ファイルの `DT_NEEDED` に書き、ローダはそれをカレントディレクトリから読んで `$ORIGIN` を見ない。プロジェクトのルートからなら起動する（`cuno run` と `cuno test` はそこから起動する）が、ほかのディレクトリからは起動しないか、そのパスにある古い `.so` を読む。SONAME があれば `DT_NEEDED` は `libm.so` だけになり、`$ORIGIN` で見つかる（Ubuntu 24.04 の GCC 13 で確認）。
- 理由: `.so` に `-rpath` を付けるのは、`.so` が別の `.so` を使うとき、ローダはそれを、使う側の `.so` の RUNPATH で探すため（実行ファイルの RUNPATH は、実行ファイル自身が直接使うものにしか効かない）。shared の依存はすべて同じディレクトリにあるので、`$ORIGIN` で見つかる。

Linux の `clang` は GCC と同じ形式（`lib<名前>.a`）を作り、clang と同じディレクトリの `llvm-ar` を使う。名前には clang のバージョンの付け方を引き継ぐ（`clang-22` なら `llvm-ar-22`、`/usr/lib/llvm-22/bin/clang` なら同じディレクトリの `llvm-ar`）。その `llvm-ar` がないときだけ、clang と同じディレクトリの `ar`、それもなければ `PATH` の `ar` を使う。

- 理由: binutils の `ar` は、LTO のオブジェクトの索引を、システムの `/usr/lib/bfd-plugins` にある LLVM のプラグインで作る。そのプラグインが選んだ Clang より古いバージョンのものだと、索引からシンボルが落ち、リンクが `undefined reference` で失敗する（Ubuntu 24.04 で、Clang 22 の LTO のオブジェクトを Clang 18 のプラグインの `ar` で束ねて確認）。`llvm-ar` はその Clang 自身の LLVM で読む。Linux の LLVM は `llvm-ar` をバージョンの付いた名前（`llvm-ar-18`）でしか入れないことがあり、`/usr/lib/llvm-22/bin` には `ar` がないため、名前を clang から作り、なければ `ar` に戻る。

macOS では、`static` は `lib<名前>.a` を `rcs <ファイル>` で作る。Apple Clang では clang と同じディレクトリの `ar`、LLVM の Clang では Linux と同じ順（clang と同じディレクトリの `llvm-ar`、なければ同じディレクトリの `ar`、それもなければ `PATH` の `ar`。macOS ではバージョン付きの名前を探さないので、名前は `llvm-ar` のまま）。`shared` は `lib<名前>.dylib` で、`-shared`、`-o <dylib>`、`-Wl,-install_name,@rpath/lib<名前>.dylib`、`-Wl,-rpath,@loader_path` でリンクする（下の「リンク」の `subsystem` の行の位置）。`<NAME>_API` は Linux と同じ。

- 理由: install name を `@rpath/` にすると、依存する側は自分の rpath でライブラリを探す。ライブラリを作るときに、使う側の場所を決めずに済む（テストの実行ファイルのように、置き場所の違う使う側からも読める）。

`shared` のリンクには、実行ファイルのリンクと同じ設定（`links`・`lib-dirs`・`debug-info`・`lto` など）を使う。`subsystem` と、下の「リンク」の import ライブラリの行は使わない。

ライブラリを作る手順も、ほかの手順と同じく記録し、入力のオブジェクトとコマンドラインが変わらなければ作り直さない（[差分ビルド・並列ビルド](#差分ビルド並列ビルド)）。作り直すときは、前の `static` のファイルと、`shared` の import ライブラリを消してから作る。`shared` は、DLL と import ライブラリのどちらかがなければ作り直す。

- 理由: `ar` は既にあるファイルに書き足すので、消したソースのオブジェクトがライブラリに残る。cl は何も公開しない DLL には import ライブラリを作らないので、前のものが残ると、それを今の DLL のものと取り違える。

パスを含む引数は、GNU 形式のドライバには `-Wl,` ではなく `-Xlinker` で渡す（`-Wl,` はコンマで分ける）。

`kind = "shared"` のパッケージの実行ファイルは、公開を持つ本体をリンクするので、そのままでは実行ファイルと同じ名前の import ライブラリ（link.exe では `.exp` も）を作り、link.exe はそれを毎回表示する。そのため、下の「リンク」の表の import ライブラリの行で作らせない。ほかのパッケージには付けない。

- 理由: lld（clang・clang-cl）は、`/NOIMPLIB` を後の `/IMPLIB:` より優先し、何も言わない。いつも付けると、プラグイン用に API を公開する実行ファイルが `link-flags` に書いた `/IMPLIB` が、clang 系だけ黙って効かなくなる。`shared` のパッケージの実行ファイルでは、clang 系でこれが起きる。

link.exe は DLL をリンクするたびに、import ライブラリと `.exp` を作ったことを、コンソールの言語で 1 行表示する。リンクが成功したときは、この行を表示しない（両方のファイル名を含む行として見分ける）。

- 理由: cuno の作業の記録で、利用者のコードのことではないため。

ツールは、選ばれたコンパイラのドライバと同じディレクトリのものを使う（Linux と macOS の LLVM の clang で `llvm-ar` がない場合だけ上の順に探す）。ない場合は、その手順が失敗し、動かせなかったプログラムを示す（ほかの手順と同じ）。

`lto = true` でも、同じツールと引数で作る（MSVC・clang-cl・clang・GCC で、LTO のオブジェクトからライブラリを作り、それをリンクした実行ファイルが動くことを確認した）。

- 理由: GCC で `gcc-ar` でなく `ar` で足りるのは、LTO のオブジェクトに `-ffat-lto-objects` で通常のコードも入れているため（上の「コンパイル」の `lto`）。

オブジェクトは、パッケージ本体のソースのパスの順に渡す。

`<NAME>_API` の定義は、`defines` の後に置く。

### リンク

リンクはコンパイラのドライバ経由で行う（各ドライバが C ランタイム等のライブラリを自分で加えるため）。

GCC のドライバは、C++ のソースを含むパッケージ、または C++ を含む依存のライブラリ（static でも shared でも）をリンクするパッケージでは `g++`（`runtime` の行も C++ のもの）、それ以外の C だけのパッケージでは `gcc`（C++ の標準ライブラリを加えるのは `g++` だけのため）。C++ を含む依存のライブラリとは、C++ のソースを持つ cuno のパッケージの `[lib]` と、CMake で作るレシピのライブラリ（レシピは言語を宣言しないので、すべて C++ を含みうるとみなす）。`g++` は、`gcc` と同じディレクトリの、名前の `gcc` を `g++` にしたもの（`gcc-13` なら `g++-13`、`gcc.exe` なら `g++.exe`。名前が `gcc` で始まらなければ `g++`）。

- 理由: shared の依存も数えるのは、ライブラリが自分でリンクする C++ の標準ライブラリだけでは足りないため。Linux の clang の sanitizer の runtime は、プログラムのリンクにだけ静的に入り、その C++ の部分（`operator new` と `delete` の置き換え、UndefinedBehaviorSanitizer の C++ の検査）は C++ のドライバでなければ入らない。C のドライバでは、ライブラリの中の `new[]` と `delete` の取り違えが報告されないまま成功し、`cuno test` もテストを通す（GCC は報告する）。UndefinedBehaviorSanitizer では、ライブラリの C++ の検査が使う runtime の記号が見つからず、プログラムのリンクが失敗する。コンパイラと profile によらず同じ規則にするのは、確かめていない組み合わせでも同じ見逃しを起こさないため。C だけのプログラムにも C++ の標準ライブラリが加わるが、それを使うのは依存のライブラリだけで、動作は変わらない。
- 理由: バージョンの付いた名前を引き継ぐのは、バージョンのない `g++` が別のバージョンの GCC で、コンパイルに使ったものと違う C++ の標準ライブラリをリンクしうるため。

Linux の clang も同じく、C++ では clang と同じディレクトリの `clang++`（名前の `clang` を `clang++` にしたもの。`clang-18` なら `clang++-18`）でリンクする。Windows の clang は、オブジェクトが MSVC の標準ライブラリを自分で指定するので、`clang` のまま。

| 設定 | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| 常に | `/nologo` | `/nologo` | `--target=x86_64-pc-windows-msvc` | — |
| リンカ | `link.exe`（`/link` の後に引数） | `-fuse-ld=lld`、`lld-link`（`/link` の後に引数） | Windows では `-fuse-ld=lld`（Linux では [Linux のリンカ](#linux-のリンカ)） | GCC の `ld`（指定しない。Linux では [Linux のリンカ](#linux-のリンカ)） |
| 出力 | `/Fe:<exe>` | `/Fe:<exe>` | `-o <exe>` | `-o <exe>` |
| `links` | `<lib>.lib` | `<lib>.lib` | `-l<lib>` | `-l<lib>` |
| `lib-dirs` | `/LIBPATH:<dir>` | `/LIBPATH:<dir>` | `-L<dir>` | `-L<dir>` |
| `subsystem = "console"`（Windows だけ） | `/SUBSYSTEM:CONSOLE` | `/SUBSYSTEM:CONSOLE` | `-Wl,/subsystem:console` | `-mconsole` |
| `kind = "shared"` のパッケージの実行ファイルの import ライブラリ（`subsystem` の引数の直後。Windows だけ） | `/NOIMPLIB /NOEXP` | `/NOIMPLIB` | `-Wl,/noimplib` | なし（`ld` は求められなければ作らない） |
| `subsystem = "windows"`（Windows だけ） | `/SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup` | `/SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup` | `-Wl,/subsystem:windows -Wl,/entry:mainCRTStartup` | `-mwindows` |
| `runtime` `dynamic` / `static` | なし（コンパイルで指定） | なし（コンパイルで指定） | なし（コンパイルで指定） | どちらも C では `-static-libgcc -Wl,-Bstatic -lwinpthread -Wl,-Bdynamic`、C++ では `-static-libgcc -static-libstdc++ -Wl,-Bstatic -lstdc++ -lwinpthread -Wl,-Bdynamic`（GCC 14 以上は `-lstdc++` の前に `-lstdc++exp`） |
| `debug-info = true` | `/DEBUG /INCREMENTAL:NO`（`opt-level = 0` では `/DEBUG /INCREMENTAL`。[インクリメンタルリンク](#インクリメンタルリンク)） | `/DEBUG` | `-g` | `-g` |
| `lto = true` | `/LTCG` | `-flto`、`/opt:lldlto=<n>` | `-flto -Wl,/opt:lldlto=<n>`（Linux では `-flto -O<n>`） | `-flto=auto` |
| `link-flags` | `/link` の後に最後にそのまま | `/link` の後に最後にそのまま | ひとつずつ `-Xlinker <flag>` として最後に | ひとつずつ `-Xlinker <flag>` として最後に |

`<n>` は `opt-level`（`0` / `1` / `2` / `3`、`"s"` は `2`）。

`--target=x86_64-pc-windows-msvc` は、コンパイルと同じく Windows だけで付ける。

Linux では、`runtime = "static"` のとき GCC・Clang とも `-static-libgcc` を付け、C++ のときは `-static-libstdc++` も付けて、GCC のランタイムと C++ の標準ライブラリを実行ファイルと `shared` の `.so` に取り込む。glibc は共有のまま。`dynamic` では何も付けない（ドライバの既定のまま）。

- 理由: Windows の `static` と同じく、配った先に同じバージョンのランタイムがなくても動くように。glibc を取り込む完全な静的リンクは、ホスト名の解決などが動かなくなるため、しない。

Linux では、Windows だけの行（`subsystem`、import ライブラリ、`/opt:lldlto`）の引数を付けない。リンカは [Linux のリンカ](#linux-のリンカ) で決める。`subsystem` は Linux では意味がなく、どちらの値でも何もしない。

代わりに、実行ファイルには `-Wl,-rpath,$ORIGIN`、テストの実行ファイルには `-Wl,-rpath,$ORIGIN/../../..` を、`subsystem` の行の位置に 1 つの引数として付ける（シェルを通さないので、`$ORIGIN` はそのまま `ld` に届く）。どちらも、そのプロファイルのディレクトリ（`shared` の `.so` を置く場所。[出力](#出力)）を指す。

- 理由: テストの実行ファイルは `test/<パッケージ名>/bin/` にあり、`.so` の隣にない。`$ORIGIN` からの相対パスで同じディレクトリを指せば、`cuno test` は環境変数を足さずにテストを起動でき、cuno の外で起動しても同じ `.so` を読む。

Linux のリンク（実行ファイルと `shared` の `.so`）には、`-Wl,--enable-new-dtags` も付け、rpath を RUNPATH として書かせる。

- 理由: GNU の `ld` の既定は古い形の RPATH で、ディストリビューションが変えていることがある（Ubuntu は RUNPATH）。RPATH は `LD_LIBRARY_PATH` より先に探されるので、利用者が実行時に別のライブラリへ差し替えられず、読んだライブラリがさらにほかのライブラリを読むときにも効く。ディストリビューションによらず同じ探し方にする。

macOS では、Linux と同じく Windows だけの行の引数を付けない。リンカはドライバの既定（Apple の `ld`）で、`-fuse-ld` は指定しない。実行ファイルには `-Wl,-rpath,@executable_path`、テストの実行ファイルには `-Wl,-rpath,@executable_path/../../..` を、`subsystem` の行の位置に 1 つの引数として付ける。Linux の `$ORIGIN` と同じく、そのプロファイルのディレクトリを指す。

macOS で `runtime = "static"` はエラー（終了コード 3）。C ランタイムも C++ の標準ライブラリ（libc++）も OS の共有ライブラリで、取り込む手段がない。OS ごとに分けるなら `[platform.<OS>.build]` に書く。

```text
error: `runtime = "static"` is not available on macOS
help: set runtime = "dynamic" for macOS, in [platform.macos.build] to keep "static" elsewhere
```

- 理由: 書いたとおりにできない設定を、黙って共有のリンクに変えない。
- `compile_commands.json` を書くとき（`cuno lint`、ビルドが書くとき）も同じエラーにする。`cuno ide` は `compile_commands.json` を書かず、この確認もしない（作ったプロジェクトからビルドすると、`cuno build` がこのエラーにする）。
  - 理由: ビルドできない設定を説明するファイルを書かない。サニタイザ（上の「サニタイザ」）やプリコンパイル済みヘッダと同じく、パッケージの設定から決まるビルド前の確認は、ビルドと `compile_commands.json` で同じにする。

macOS の Clang の LTO では、`<n>` を `-Wl,-mllvm,-O<n>` として渡す。

- 理由: macOS のドライバは `-O<n>` をそのまま Apple の `ld` に渡すが、`ld` はそれを LTO（libLTO）に伝えず、リンク時の最適化は `2` になる。`-mllvm` の引数は `ld` が libLTO に渡す。

macOS の Clang で `debug-info = true` かつ `lto = true` なら、リンクに `-Xlinker -object_path_lto -Xlinker <中間ファイルのディレクトリ>/<出力のファイル名>.lto.o` を渡す（パッケージ `hello` の実行ファイルの `dev` のビルドなら `target/debug/obj/hello/hello.lto.o`。パスを含むほかの引数と同じく `-Wl,` は使わない。`-Wl,` はカンマで区切るので、カンマを含むパスが分かれる）。LTO が作るオブジェクトを `target/` に残し、実行ファイルのデバッグ情報はそれを指す。

- 理由: 渡さないと、Apple の `ld` は LTO のオブジェクトを一時ファイル（`/tmp/lto.o`）に書き、リンクの後に消す。デバッグ情報は消えたファイルを指し、`lldb` はソースの行で止まれない（Apple Clang 21 と LLVM の Clang 23 で確認）。ドライバは、入力にソースがあるときだけ自分でこれを付けるが、cuno のリンクの入力はオブジェクトだけ。
- `dsymutil` で `.dSYM` は作らない。LTO なしのとき（デバッグ情報は `target/` の `.o` を指す）と同じく、デバッグ情報は `target/` に置く。`target/` を消すとデバッグ情報も消えるのも同じ。

Linux の Clang の LTO では、`<n>` を `-O<n>` としてリンクのドライバに渡す。ドライバはそれを LTO のプラグインに渡し（`-plugin-opt=O<n>`）、リンク時の最適化の段階にする。指定しないと `2` で最適化する。lld ではなくシステムの `ld` と、Clang の LTO のプラグイン（`LLVMgold.so`）でリンクする（Ubuntu 24.04 の Clang 18 で確認）。

#### インクリメンタルリンク

MSVC では、`debug-info = true` かつ `opt-level = 0` の実行ファイル（テストの実行ファイルを含む）のリンクに `/INCREMENTAL` を付け、前回の実行ファイルを書き換えてリンクさせる。リンカは、変わったオブジェクトだけを入れ替えるための `.ilk` を、実行ファイルの隣に作る。

- 理由: ソースを 1 つ直したビルドでは、リンクが時間の大半を占める。5,000 ソースのパッケージでは、ビルドの 7.54 秒のうちリンクが 6.41 秒で、`/INCREMENTAL` では 1.29 秒になった（cl 19.52。#875）。
- clang-cl と Windows の clang は lld でリンクする。lld にはインクリメンタルリンクがないので、変わらない。

次のどれかのときは `/INCREMENTAL:NO` のまま。

- `kind = "shared"` の DLL のリンク。cuno がリンクの前に毎回 import ライブラリを消す（[ライブラリの作成](#ライブラリの作成)）ので、リンカはエクスポートが変わったと判断してふつうのリンクに戻る。DLL のリンクには、PDB の隣（`lib/<名前>.ilk`）を指す `/ILK:` も付ける。`/INCREMENTAL:NO` のリンカは出力と同じ名前の `.ilk` を消すので、指定しないと、同じパッケージの同じ名前の実行ファイルの `.ilk` が DLL のリンクのたびに消える。
- `/PROFILE` を付けるリンク（`coverage = true` のテストの実行ファイル）、`lto = true`（`/LTCG`）。リンカは `/INCREMENTAL` を無視し、リンクのたびに警告（LNK4075）を出す。
- `sanitize` に `"address"` がある。リンカは `/INCREMENTAL` を無視し、リンクのたびに警告（LNK4300 か LNK4075）を出す。
- `opt-level` が `0` でない。最適化したプログラムでは、すべての関数の呼び出しがジャンプ表を通るようになり、`cuno bench` やプロファイラの数字が変わる。
- `link-flags` が空でない。`link-flags` は、リンカにインクリメンタルリンクをやめさせるオプション（`/OPT:REF`、`/FORCE`、`/RELEASE` など。`-` でも書ける）、別の `.ilk`（`/ILK:`）、cuno が比べられないライブラリを、さまざまな書き方で加えられる。見分けるのではなく、何かあれば使わない。

リンクが読む `.lib`（依存のパッケージとワークスペースのメンバーとレシピのライブラリ、`lib-dirs` で見つかった `links` のライブラリ。DLL の import ライブラリも含む）のどれかの中身が、前回のリンクから変わっていたら、cuno は `.ilk` を消してからリンクする。リンクの記録が読めないときも消す。リンカはふつうのリンクに戻る。

- 理由: リンカは、静的ライブラリの中のオブジェクトが変わったかを、オブジェクトに入ったコンパイルの時刻（秒単位）で判断する。同じ秒のうちに作り直したライブラリの変更は見落とされ、古いコードのプログラムができる（#1117）。`.ilk` を消さずに `/INCREMENTAL` でリンクしたとき、依存のライブラリを直してすぐビルドする操作を 8 回続けると 6 回、cuno の外で作り直した `lib-dirs` のライブラリでは 10 回中 8 回、古いままだった。cuno はライブラリの中身を記録して比べるので、どこで作ったライブラリでも変わったことが分かる。リンクに直接渡すオブジェクトでは、同じ操作で見落としはなかった。
- 理由: 記録が読めないときも消すのは、リンクの前に記録を消すため。失敗したリンクや中断したリンクの後には、前のリンクの `.ilk` が残り、どのライブラリが変わったかを示すものがない。
- `.ilk` を消せないとき（ほかのプログラムが開いている、など）は、その手順を失敗にする。古い `.ilk` のままリンクしない。
- `.ilk` は手順の出力として記録しない。消えても、リンカがふつうのリンクに戻るだけで、できる実行ファイルは同じ。
- オブジェクトの時刻を内容から決まる値にする `/Brepro` は使わない。`__DATE__`、`__TIME__`、`__TIMESTAMP__` が `"1"` になり、cuno がコンパイルしないライブラリには効かない。
- 限界: ソースの `#pragma comment(lib, "...")` でリンクするライブラリは、cuno には分からないので比べない。そのライブラリを cuno の外で、前のリンクと同じ秒のうちに作り直すと、古いコードのままになりうる。

#### Linux のリンカ

Linux の GCC と Clang では、`[build] linker`（[設定ファイルの仕様](manifest.md#build)）で選んだリンカでリンクする。`"mold"` なら `-fuse-ld=mold`、`"lld"` なら `-fuse-ld=lld` を、そのパッケージのすべてのリンク（実行ファイル、`shared` のライブラリ、テストの実行ファイル）に付ける。cuno 形式の依存の `shared` のライブラリも、ルートの `linker` でリンクする（[依存ライブラリの仕様](dependencies.md#依存とともにビルドする)）。既定の `"default"` では何も付けず、ドライバの既定のリンカ（Linux では、ふつうシステムの `ld`）でリンクする。

- LTO とサニタイザのプロファイルでも、選んだリンカを使う。プロファイルごとに変えるときは `[profile.<名前>.build] linker` に書く。
- リンカは、ドライバと同じ順で探す。まずドライバ自身のディレクトリ（ドライバに `-print-prog-name=ld.mold` / `-print-prog-name=ld.lld` で聞く）、なければ `PATH`。見つからなければ、ビルドの前にエラー（終了コード 3）。

```text
error: linker = "mold" was chosen, but gcc cannot find ld.mold
help: install mold, or set linker = "default"
```

- GCC 12.1 より前で `"mold"` はエラー（終了コード 3）。その GCC は `-fuse-ld=mold` を受け付けない。

```text
error: linker = "mold" needs GCC 12.1 or later; gcc is 11.4.0
help: set linker = "lld", or use a newer GCC
```

- GCC で `lto = true` と `"lld"` が同じリンクに効くとエラー（終了コード 3）。lld は GCC の LTO のプラグインを使えない。cuno は GCC の LTO のオブジェクトに通常の機械語も入れる（`-ffat-lto-objects`）ので、lld はその機械語でリンクを通し、LTO のないプログラムが黙ってできる（GCC 13.3、lld 18.1.3 で確認）。

```text
error: linker = "lld" cannot link GCC's LTO objects (lto = true in profile `release`)
help: set linker = "mold" or "default" for this profile, in [profile.release.build]
```

- Linux 以外に向けたビルドで `"default"` 以外が効いているとエラー（終了コード 3）。

```text
error: linker = "mold" is only for GCC and Clang on Linux
help: write it in [platform.linux.build]
```

- 選んだリンカは `cuno doctor` が示す（[`cuno doctor` の出力](commands.md#cuno-doctor-の出力)）。
- `-fuse-ld` はリンクのコマンドラインに入るので、設定を変えると次のビルドでリンクし直す。
- レシピ（CMake でビルドする依存）のリンクは変えない。レシピは、自分の CMake の既定のリンカでリンクする。
- 理由: ソースを 1 つ直したビルドでは、システムの `ld` のリンクが時間の大半を占める。5,000 ソースのパッケージでは、GCC でビルドの 19.22 秒のうち 17.02 秒、Clang で 14.65 秒のうち 12.91 秒がリンクで、mold では 2.58 秒と 1.74 秒、lld では 2.98 秒と 1.74 秒になった（Ubuntu 24.04、GCC 13.3、Clang 18.1.3、mold 2.30.0、lld 18.1.3。#875）。
- 理由: 入っているリンカを自動では使わない。mold と lld は、GNU の `ld` と同じプログラムを作るとは限らないため（mold 2.30、lld 18.1.3 で確認）。
  - 同じ関数を持つ静的ライブラリが 2 つあると、GNU の `ld` と mold・lld で、選ばれる定義が変わる。どれも警告しない。
  - 解決できない関数を持つ共有ライブラリにリンクすると、GNU の `ld` と lld はリンクで失敗するが、mold はリンクを通し、プログラムは実行中に止まる。
  - 自動で選ぶと、mold を入れたマシンと入れていないマシン（CI など）で、同じ `Cuno.toml` から別のプログラムができる。`Cuno.toml` に書けば、プロジェクトをビルドする全員が同じリンカでリンクし、ないときはエラーになる。
- 理由: LTO とサニタイザでも同じリンカを使うのは、プロファイルによって黙ってリンカが変わり、上の違いが dev と release で出ないようにするため。Clang の AddressSanitizer で、sanitize した共有ライブラリを読むプログラムを mold でリンクすると、起動に失敗することがある（`__start_asan_globals` が定義されない。mold 2.30 で、CMake でビルドした `shared` のレシピを読むプログラムで確認）。そうなったプロファイルでは `linker = "default"` か `"lld"` を書く。
- 理由: ドライバと同じ順で探すのは、ドライバが `PATH` より先に自分のディレクトリを探すため。cuno が `PATH` だけで探すと、示したものと違うリンカでリンクすることがある。`PATH` も探すのは、GCC が自分のディレクトリにないリンカを `-print-prog-name` で示さず、リンクのときに `PATH` から使うため（GCC 13 で確認）。

#### レスポンスファイル

Windows では、リンクとアーカイブ（[ライブラリの作成](#ライブラリの作成)）の引数を、コマンドラインではなくレスポンスファイルに書き、`@<ファイル>` だけを渡す。長さにかかわらず常にそうする。ファイルは出力の隣に `<出力のファイル名>.rsp` として書き、手順を実行するたびに書き直す。色の指定（[`--color`](commands.md#共通オプション)）はコマンドラインに残す。

- 理由: リンクとアーカイブの引数はオブジェクトの数だけ増え、Windows がプロセスに渡せるコマンドラインの長さ（32,767 文字）を、数百のソースで超える。常に使うのは、この経路をどのビルドでも通し、引用の誤りを大きなプロジェクトで初めて見つけることがないようにするため。
- 引数はすべて 1 行に並べる。cl と clang-cl は、ファイルの中の `/link` に、その行の残りだけを渡すため。
- ファイルの中の引用は、読むツールの規則に合わせる。MSVC（`cl`・`lib`）、clang-cl、`llvm-lib` は Windows のコマンドラインの規則、clang と GCC（ドライバと `ar`）は GNU の規則（`\` と `"` を `\` でエスケープし、引数を `"` で囲む）。clang は Windows でも GNU の規則で読む（`\` 1 つは区切りではなくエスケープとして読まれる。LLVM 22 で確認）。
- `-v` の `Running` の行は、ファイルの中身を展開したコマンドを示す。`compile_commands.json` はコンパイルだけを載せるので変わらない。
- Linux と macOS では使わない。コマンドラインの長さの上限が、オブジェクトの数で超えるほど小さくないため。

### 理由

- `/utf-8`: 日本語版 Windows で UTF-8 のソースが CP932 として読まれるのを防ぐ。
- `/Zc:__cplusplus`: これがないと cl は `/std:c++20` でも `__cplusplus` を `199711` にする。
- `--target=x86_64-pc-windows-msvc`（Windows）: MSVC と同じ ABI でビルドし、MSVC でビルドしたライブラリと混ぜてリンクできるようにする（[ツールチェーンの仕様](toolchain.md)）。Linux では、コンパイラの既定の対象（ホストの `x86_64-unknown-linux-gnu`）が cuno のビルドする対象なので、渡さない（[ツールチェーンの仕様](toolchain.md#linux)）。
- `/TC` / `/TP`、`-x c` / `-x c++`: 各ソースを、拡張子で決まる言語（[プロジェクト構成の仕様](project-layout.md#対象ファイル)）として明示してコンパイルする。パッケージの言語と違うファイルには、その言語の既定の規格を使い、C++ だけの設定（例外・RTTI）は付けない。
  - それ以外の設定（`defines`、警告、`[build]` と `[build.<compiler>]` の `flags` など）は、言語に関係なくすべてのソースに渡す。C++ だけのフラグを `flags` に書くと、C のソースではコンパイラが無視するか、警告やエラーを出す。
- `c++23` と `c23` は、どのコンパイラでも規格を名前で指定する。「最新」（`/std:c++latest`、`/std:clatest` を C++ に使うこと）は使わない。
  - 理由: cl 19.52 と clang-cl 22 の `/std:c++latest` はすでに C++26 の作業草案（`__cplusplus` が `202400`）で、同じ `Cuno.toml` でも clang とは違う規格になり、通るプログラムも変わるため。
  - cl は知らない `/std` を警告だけ出して無視し、古い規格のままコンパイルする。そのため、規格を受け付けるかは cl のバージョンで判定し、足りなければエラーにする（[ツールチェーンの仕様](toolchain.md)）。
  - `/std:c++23` は確かめた最も古い cl 19.52 以上（受け付けるバージョンが公式の文書にないため。より古いバージョンで確かめられれば下げる）、`/std:clatest`（C の最新、C23 を含む）は Visual Studio 2022 17.7（cl 19.37）以上。
  - clang-cl は `/std:c++23` と `/std:c23` を無視するため、`/clang:` で clang の指定を渡す。C23 は Clang 17 でも通る `c2x` と書く（`c23` は Clang 18 から）。
- `-fms-runtime-lib`（Windows）: GNU 形式の `clang` は、指定しないと静的な C ランタイムを使い、`runtime = "dynamic"` の既定と食い違う。効くのはコンパイル時だけ（どの C ランタイムを使うかはオブジェクトに記録され、リンカはそれに従う）なので、リンクには付けない。
- `/SUBSYSTEM:CONSOLE`: 指定しないと、リンカは `main` がなく `WinMain` があるプログラムを GUI として黙ってリンクし、コンソールのないプログラムができる。明示すると `main` がないことがリンクエラーとして分かる。
- `-Xlinker`: `-Wl,` は値をカンマで分けるため、`/OPT:REF,ICF` のようなカンマを含むリンカのフラグが壊れる。
- `/opt:lldlto=<n>`: LTO ではリンク時に最適化し直す。lld はこれを指定しないと `opt-level` によらず `2` で最適化する。
- `/INCREMENTAL:NO`: MSVC のリンカは `/DEBUG` で既定でインクリメンタルリンクになる。使う場合を [インクリメンタルリンク](#インクリメンタルリンク) に限り、それ以外では明示して止める。
- `_HAS_EXCEPTIONS=0`: 例外を無効にしたとき、コンパイラによらず標準ライブラリが例外を投げない実装を使うようにする。
- `/we4530`、`/we4541`、`-Werror=rtti`: 例外や RTTI を無効にしたとき、clang は `try` / `throw` や `typeid` / `dynamic_cast` をエラーにするが、cl と clang-cl は警告だけ出して、デストラクタが実行されない・実行時に落ちるプログラムを作る。どのコンパイラでもビルドの段階で止めるため。ただし cl は、`try` のない `throw` だけはどのフラグでも検出できない。
- `pedantic` は規格への厳密な準拠を求めるため、clang・clang-cl は Windows SDK の `IID_PPV_ARGS` 等が使う `__uuidof` を拡張として指摘する（`warnings-as-errors` と合わせるとエラー）。cl は指摘しない。cl では `/std:c++20` 以降と C の規格指定がすでに `/permissive-` を含むため、`pedantic` と `all` の違いは小さい。
- `-fuse-ld=lld`: clang-cl は指定しないと `link.exe` を使い、LTO を受け付けない。
  - Linux では、`linker = "lld"` を選んだときだけ付ける（[Linux のリンカ](#linux-のリンカ)）。`/opt:lldlto` は lld-link の書き方で、Linux では付けない。GNU の `ld` は入力ファイルの名前として読み、リンクが失敗する。
- `debug-info` に `/Zi` を使わないのは、並列ビルドで PDB への書き込みが競合し、sccache でキャッシュできないため。`clang -g` は CodeView を出し、`/DEBUG` 相当でリンクする。
- `opt-level = 1` は MSVC に同等の段階がないため `/O2`。
- デバッグ版の C ランタイム（`/MDd`）は既定にしない。ビルド済みの依存と混ぜるとリンクエラーになるため（Rust と同じ方針）。
- MinGW の GCC では、`runtime` によらず、GCC のランタイム（`libgcc`、`libstdc++`）とスレッドのライブラリ（`winpthread`）を静的にリンクし、C のランタイム（UCRT）は動的のままにする。`runtime = "static"` は `dynamic` と同じ。
  - 理由: GCC のランタイムと `winpthread` の DLL（`libstdc++-6.dll`、`libwinpthread-1.dll` など）は Windows に入っておらず、動的にリンクすると、作った実行ファイルが cuno の外では起動しない。MSVC の `dynamic` と同じく、配っても動く実行ファイルにする。
  - `-static-libgcc -static-libstdc++` だけでは、`libstdc++` が `libwinpthread-1.dll` を読む。そのため `winpthread` も名前を挙げて静的にする。`-lstdc++` を先に挙げるのは、`winpthread` が、`libstdc++` の使う関数を解決するため。
  - GCC 14 以上の C++ では、`-lstdc++exp` も静的にリンクする。MinGW の libstdc++ は、C++23 の `std::print` / `std::println` が端末に書く部分を `libstdc++exp` に置いており、ないとリンクで失敗する（GCC 16.2.0 で確認）。
    - 静的ライブラリなので、使ったときだけ取り込まれる。`libstdc++exp` は `std::stacktrace` などの実験的な機能も持つので、GCC 14 以上ではそれらもリンクできるようになる。GCC 13 以前は `<print>` がないため付けない（13.3 にはライブラリがあるが、付けても得るものがない）。
  - 理由: `static` を `dynamic` と同じにするのは、MinGW では UCRT を静的にリンクできない（`-static` でも UCRT の DLL を読む）ため。そのうえ `-static` は、`links` の DLL のインポートライブラリ（`libfoo.dll.a`）をリンクできなくする。
  - `links` に書いたライブラリは、静的にする対象に含めない。`ld` が上の順で見つけたものをリンクする。たとえば `links = ["pthread"]` は `libpthread.dll.a` を見つけ、作った実行ファイルは `libwinpthread-1.dll` を読む。
- GCC の `subsystem = "windows"` は `-mwindows`。MinGW の起動コードは GUI のプログラムでも `main` を呼ぶため、入口の指定は要らない。
- GCC では `_HAS_EXCEPTIONS=0` を定義しない。これは MSVC の標準ライブラリのマクロで、GCC の標準ライブラリ（`libstdc++`）は `-fno-exceptions` だけで例外を投げない実装を使う。Linux の Clang も、MSVC の標準ライブラリではなくコンパイラの既定の標準ライブラリを使うので、定義しない。
- GCC の LTO は、リンク時にコンパイル時の最適化の段階を使うため、`<n>` を渡さない。
  - コンパイルの `-ffat-lto-objects`: 付けないと、オブジェクトは中間表現だけを持ち、最適化の段階で出る診断（`-Warray-bounds` など）がコンパイルでもリンクでも出ない。`warnings-as-errors` を付けたのに、エラーになるはずのビルドが成功する。代償は、LTO のビルドでコンパイルが遅くなること。
  - リンクの `-flto=auto` は、最適化を並列に行う。`-flto` だけでは、並列にしないことを毎回警告する。

## カスタムビルド処理（3 層構造）

C/C++ のコンパイル以外の処理（シェーダのコンパイル、コード生成、アセット変換など）は次の 3 層で扱う。上の層で書けるものは上の層で書く。

今の cuno が実装しているのは 1 層目と 2 層目（[カスタムルール](#カスタムルール)）で、3 層目（ビルドスクリプト）は未実装。

1. **`Cuno.toml`（宣言的な設定）**: ソース、define、フラグ等。大半のプロジェクトはここだけで済む。
2. **カスタムルール（`Cuno.toml`）**: 「このファイル群を、このコマンドで、この出力に変換する」を宣言的に書く。依存追跡（depfile 対応）・実行順序・差分判定は cuno のビルドエンジンが担う（[カスタムルール](#カスタムルール)）。
3. **ビルドスクリプト（逃げ道。未実装）**: 1・2 で書けない処理のみ。**Lua** で書く（例: `build.lua`）。次の形にすると考えている。
   - cuno 本体に Lua を組み込み、cuno が提供する API を通じてビルドに介入する。
   - スクリプトから実行できる操作は cuno が制限できる（サンドボックス）。
   - 依存パッケージのビルドスクリプトは、利用者が `Cuno.toml` で許可したものだけ実行する。

### 採用理由

- 宣言的な設定だけでは複雑なケースに対応できないため、逃げ道が必要だと考えている。
- CMake のカスタム処理のペイン（依存追跡、実行順序、「黙って何もしない」）は、2 層目で cuno が吸収する。
- 3 層目は「まれに使う逃げ道」なので、「新しい言語を覚えなくてよい」という C/C++ で書く利点は効きにくいと考えている。一方、Lua の次の利点は、スクリプトを書かない利用者にも毎回効くと考えている。
  - **安全性**: 他人が作った依存パッケージのスクリプトを、操作を制限して安全に実行できる。
  - **待ち時間なし**: コンパイル不要ですぐ実行できる。
  - **クロスコンパイルが楽**: ビルドするマシン用のコンパイラを別途用意する必要がない。
  - **簡潔**: 文字列・ファイル操作を短く書ける。
  - **馴染み**: ゲーム開発で広く使われている言語。
  - **実装が単純**: Rust への組み込みが容易。

### 既知の代償と対策

| 代償 | 対策（3 層目を作るときの方針） |
|---|---|
| C/C++ とは別の言語を書く必要がある | 1・2 層で大半を済ませ、スクリプトを書く場面自体を減らす |
| 型チェック・補完が弱い | 型付きの Lua（Luau など）を採用するか、API の型定義ファイルを提供することを考えている |
| C/C++ ライブラリをビルド処理で直接使えない | 外部ツールの実行は 2 層目のカスタムルール、またはスクリプトからのコマンド実行で行う |
| 言語を組み込むことによる将来のバージョン管理 | 採用する Lua のバージョンを固定し、cuno の API はバージョン付きで提供する |

### 経緯

当初は、プロジェクトと同じ言語（`build.cpp` / `build.c`）で書く案だった。C/C++ で書く利点は「新しい言語を覚えなくてよい」「型チェック・補完・デバッガが効く」こと。

しかし 3 層構造では 3 層目は「まれに使う逃げ道」であり、書く機会が少ないためこの利点は効きにくい。一方 Lua の利点（安全性・待ち時間なし・クロスコンパイルが楽）は、スクリプトを書かない利用者にも毎回効く。この再評価により Lua に変更した。

## カスタムルール

2 層目。「このファイル群の 1 つずつを、このコマンドで、これらの出力に変換する」を `Cuno.toml` に書く。

```toml
[[build.rule]]
inputs  = ["shaders/**/*.glsl"]                          # 変換するファイル（glob）
command = ["glslc", "{in}", "-o", "{out}", "-MD", "-MF", "{depfile}"]
outputs = ["shaders/{stem}.spv"]                         # 入力 1 つごとに作るファイル

[[build.rule]]
inputs  = ["proto/*.proto"]
command = ["protoc", "--cpp_out={gendir}", "-Iproto", "{in}"]
outputs = ["{stem}.pb.h", "{stem}.pb.cc"]                # C++ のソースはパッケージと一緒にコンパイルされる
```

| 項目 | 説明 |
|---|---|
| `inputs` | 変換するファイルの glob の配列。プロジェクトのルートからのパスに当て、書き方は `[fmt] exclude` と同じ（[開発ツールの仕様](dev-tools.md#対象ファイル)）。出力先（`target-dir`）の中のファイルには一致しない |
| `command` | 実行するコマンドの配列。シェルを通さず、要素の 1 つが引数の 1 つになる。最初の要素がプログラムで、`/` か `\` を含まない名前なら `PATH` から探し（下記の順。[ツールチェーンの仕様](toolchain.md#検出) の規則による。Windows では、拡張子が `.exe` でなければ、名前に `.exe` を足したものを先に探す）、含むならプロジェクトのルートからのパス。プログラムにはプレースホルダを書けない |
| `outputs` | 入力 1 つごとに作るファイルの配列。ルールの生成先のディレクトリ（下記）からのパスで、`..` を含まず、絶対パスでもない |
| `commands` | `command` の代わりに、実行するコマンドを順に並べた配列（下記「複数のコマンド」）。`command` と `commands` は、どちらか一方だけを書く |
| `allow-empty` | `true` なら、`inputs` のパターンが 1 つのファイルにも一致しなくてよい（下記「エラー」）。既定は `false` |
| `beside-executables` | `true` なら、作ったファイルを実行ファイルの隣にコピーする（下記「実行ファイルの隣にコピーする」）。既定は `false` |

**入力 1 つごとに 1 回**、プロジェクトのルートで `command` を実行する。環境はビルドと同じ（MSVC なら `vcvars64.bat` の環境）。ただし `PATH` は、cuno を起動したときの `PATH` を先に、コンパイラの環境が足したディレクトリをその後に並べ、空と相対の項目は除く（プロジェクトの中を先に探さないため）。名前だけのプログラムも、この順で探す。

- 理由: コンパイラの環境は、Windows SDK の `bin` などを `PATH` の先頭に足す。そのままだと、利用者が自分の `PATH` で選んだプログラム（Vulkan SDK の `dxc` など）でなく、同じ名前の SDK のものが選ばれる。後ろに残すので、SDK にしかないプログラム（`rc`・`fxc` など）は今までどおり見つかる。ルールから呼ばれたプログラムも同じ順で探すよう、ルールの環境の `PATH` も同じ順にする。

**複数のコマンド**: `commands` に並べたコマンドを、入力 1 つごとに、書いた順に実行する。どれかが失敗したら、残りは実行せず、そのルールは失敗（下記「エラー」）。各コマンドの書き方とプログラムの探し方は `command` と同じで、プレースホルダはどのコマンドにも書ける。

```toml
[[build.rule]]
inputs   = ["shaders/**/*.hlsl"]
commands = [
    ["dxc", "-T", "ps_6_0", "{in}", "-Fo", "{out}"],
    ["dxc", "-T", "ps_6_0", "{in}", "-MD", "-MF", "{depfile}"],  # 依存ファイルだけを書く実行
]
outputs  = ["shaders/{stem}.cso"]
```

- 理由: dxc は、依存ファイルを書く実行（`-MD -MF`）ではコードを作らない。依存ファイルで include を追うには 2 回の実行が要り、包むスクリプトを書かせない。

**プレースホルダ**（`{` と `}` で囲んだもの）を、入力ごとに置き換える。`command` で使えるのは `{in}`・`{stem}`・`{dir}`・`{out}`・`{gendir}`・`{depfile}`、`outputs` で使えるのは `{stem}` と `{dir}`。

パスになるもの（`{in}`・`{out}`・`{gendir}`・`{depfile}`）は、プロジェクトのルートからの相対パスで、区切りは `/`（`data/logo.png`、`target/debug/gen/app/logo.h`）。出力先がプロジェクトの外にあるときだけ、絶対パス（区切りは `/`）。

- 理由: コマンドはプロジェクトのルートで実行するので、相対パスのまま使える。絶対パスにすると、パスから名前を作るツール（`xxd -i` のシンボル名など）の結果が、プロジェクトを置いた場所によって変わる。

| プレースホルダ | 置き換えるもの |
|---|---|
| `{in}` | 入力のパス |
| `{stem}` | 入力のファイル名から、最後の拡張子を除いたもの（`a.vert.glsl` なら `a.vert`） |
| `{dir}` | 入力のディレクトリの、プロジェクトのルートからのパス（`shaders/ui/a.glsl` なら `shaders/ui`）。ルート直下なら空で、そのとき `outputs` の `{dir}/` は消える |
| `{out}` | 出力のパス。`outputs` が 1 つのときだけ使える |
| `{gendir}` | ルールの生成先のディレクトリ（下記） |
| `{depfile}` | cuno が用意する依存ファイルのパス（下記） |
| `{{` と `}}` | `{` と `}` そのもの |

`{depfile}` は、コマンドがここに Makefile 形式で読んだファイルを書けば、cuno はそれも入力として差分を判定する。使わなければ、入力のファイルだけで判定する。使うのにコマンドが書かなければ、そのルールは毎回実行する（何を読んだか分からないため）。

**生成先のディレクトリ**: `<target-dir>/<プロファイル>/gen/<パッケージ名>/`。`cuno clean` で消える。ルールを実行する前に、ここにある、今のどのルールも作らないファイル（入力を消したり、ルールを変えたりして作らなくなったもの）を消す。

- 理由: 残すと、もう作られないヘッダが include で見つかり続け、手元のビルドは通るのに、新しく取り出した環境では通らなくなる。

**作ったファイルの扱い**（拡張子で決まる）:

- C/C++ のソース（`.c`・`.cpp`・`.cc`・`.cxx`。[プロジェクト構成の仕様](project-layout.md#対象ファイル)）は、そのパッケージの本体のソースとしてコンパイルする。`compile_commands.json` にも入る。`cuno fmt` と `cuno lint` の対象にはしない。
  - ライブラリの本体の検査（[プロジェクト構成の仕様](project-layout.md#ライブラリ)）でも本体のソースに数える。生成したソースだけの `static` / `shared` のライブラリはビルドでき、`header-only` のライブラリのルールが C/C++ のソースを作ればエラーになる。
- 生成先のディレクトリを、そのパッケージのコンパイルの include パスに足す。ライブラリなら、それを使うパッケージの include パスにも足す。
- それ以外（`.spv` など）は作るだけ。

**実行ファイルの隣にコピーする**: `beside-executables = true` のルールの出力を、ビルドの後に、cuno が作る実行ファイルの隣に、生成先のディレクトリからの相対パスのままコピーする。プログラムは、自分の実行ファイルの場所から読めば、`cuno run` でも直接の起動でも、出力先を丸ごとコピーした先でも見つかる（cuno の出力先の構成をソースに書かずに済む）。

| ビルド | コピー先 |
|---|---|
| プログラム（`build`・`run`） | 実行ファイルのディレクトリ（`target/<プロファイル名>/`。`shaders/a.spv` なら `target/release/shaders/a.spv`） |
| テスト（`test`） | `target/<プロファイル名>/test/<パッケージ名>/bin/` |
| ベンチマーク（`bench`） | `target/<プロファイル名>/bench/<パッケージ名>/bin/` |

- DLL と同じく、コピー先に大きさと更新時刻が同じファイルがあればコピーしない。
- 許可した依存のルール（下記「依存のルール」）の出力も、使う側の実行ファイルの隣にコピーする。
- 前のビルドでコピーし、今は作らないファイルは消す。コピーしたファイルの一覧を、コピー先のディレクトリの `.cuno-beside-<パッケージ名>` に書き、次のビルドで、一覧にあって今はどのパッケージもコピーしないものを、コピーする前に消す。
  - プロジェクトにもういないパッケージ（名前を変えた、依存から外した）の一覧も、同じように従って消す。ワークスペースで今回ビルドしなかったメンバーの一覧には触れない。
  - 一覧の行は、コピー先のディレクトリの下を指す相対パス（`..` や絶対パスでない）で、ファイルであるものだけを消す。手で書き換えた一覧でも、ディレクトリの外は消さない。
  - 理由: 残すと、もう作られないシェーダーをプログラムが読み続け、手元では動くのに新しく取り出した環境では動かなくなる（生成先のディレクトリの古いファイルを消すのと同じ理由）。
- `check` と `lint` は、実行ファイルを作らないのでコピーしない。
- コピー先のパスが、ビルドがそこに作るファイル（実行ファイル、DLL など）か、cuno が自分のために置くもの（`.cuno` で始まる名前、`obj/`・`gen/`・`lib/`・`test/`・`bench/`・`coverage/` の下）になるときは、ビルドの計画を立てるときにエラー（終了コード 3）。

  ```text
  error: `app.exe` from the rules of `app` would replace a file cuno makes beside the executables
  help: give the rule's output another path
  ```

- 2 つのパッケージ（ワークスペースのメンバー同士、パッケージと依存）の出力が、同じコピー先の同じパスになるときは、ビルドの計画を立てるときにエラー（終了コード 3）。

  ```text
  error: `shaders/a.spv` would be placed beside the executables by both `game` and `editor`
  help: give the outputs of one of their rules another path
  ```

- 理由（実行ファイルの隣）: 生成先のディレクトリの絶対パスを定義でプログラムに渡すと、その機械では動くが、パスが実行ファイルに埋め込まれ、移したり配布したりすると見つからない。実行ファイルの隣なら、DLL と同じく、出力先ごとコピーしても動く。

**順序**: そのパッケージのルールの手順は、そのパッケージのどのコンパイルよりも先に終わる。ルール同士の順序は決めない（あるルールの出力を別のルールの入力にはできない。`inputs` は出力先に一致しない）。

**差分判定**: ほかの手順と同じ（[変更の判定](#変更の判定)）。置き換えたあとのコマンド（`commands` ではすべて）、入力、`{depfile}` に書かれたファイルが前回と同じで、出力がすべてあれば実行しない。コマンドのプログラム自体の更新（`glslc` の入れ替え）は見ない。

ルールの出力が変わって再コンパイルするのは、それを読んだ（include した）ソースだけ。コンパイルがルールの後に走ることは、それ自体では入力にならない。

**実行するコマンド**: `build` / `run` / `test` / `check` / `lint` は、自分の仕事の前に、最新でないルールを実行する。`fmt` は実行しない。

**重ね合わせ**: `[platform.<OS>.build]` / `[profile.<name>.build]` の `[[build.rule]]` は、`[build]` のルールに足される（置き換えない）。

**依存のルール**: 依存のパッケージのルールは、利用者のプロジェクトの `Cuno.toml` の `[dependencies]` で、その依存に `allow-build = true` を書いたときだけ実行する（[設定ファイルの仕様](manifest.md#dependencies)）。

- 理由: ルールは任意のプログラムを実行できる。取得したパッケージが、ビルドのたびに利用者の知らないプログラムを実行しないようにする。ビルドスクリプト（3 層目）にも同じ許可を使う。

数えるのは利用者のプロジェクトに書いた許可だけ。依存の `Cuno.toml` に書かれた `allow-build` は、その依存の依存の許可にならない。依存の依存のルールを実行するには、利用者がそれを自分の `[dependencies]` に同じ取得元で書き、`allow-build = true` を付ける（同じ名前の依存は 1 つにまとまる。[依存ライブラリの仕様](dependencies.md)）。

- 理由: 許可は、利用者が知らないプログラムを実行しないためのもの。依存の作者が書いた許可を数えると、利用者が許可していないパッケージの作者が、利用者の同意なしにプログラムを実行させられる。

ルールのある依存が許可されていなければ、何も実行せずにエラー（終了コード 3）にする。`check` のように依存をビルドしないコマンドでも同じ。

利用者の `[dependencies]` にある依存では、次のエラーにする。

```text
error: the dependency `<名前>` has custom rules, which run only with `allow-build = true`
help: add `allow-build = true` to `<名前>` in [dependencies] if you trust what its rules run
```

依存の依存では、次のエラーにする。

```text
error: the dependency `<名前>` (used by `<使う側の名前>`) has custom rules, which run only when this project allows them
help: add `<名前>` to [dependencies] from the same source, with `allow-build = true`
```

許可した依存のルールは、その依存のルートで実行する。プレースホルダのパスは、上の規則を、プロジェクトのルートの代わりにその依存のルートに当てはめたもの。`{in}` と `{dir}` はその依存のルートからの相対パスになり、生成先は依存のルートの外（利用者のプロジェクトの出力先）にあるので、`{out}`・`{gendir}`・`{depfile}` は絶対パスになる。

許可した依存のルールの生成先は `<target-dir>/<プロファイル>/gen/<依存の名前>/`（出力先は利用者のプロジェクトのもの）。作ったファイルの扱い（上記）は同じで、C/C++ のソースはその依存の本体としてコンパイルし、生成先のディレクトリはその依存と、それに直接または間接に依存するパッケージの include パスに足す。

`check` と `lint` も、依存のコンパイルはしないが、許可した依存のルールは実行する。利用者のソースが、依存のルールが作ったヘッダを include することがあるため。

**エラー**（[設計原則 9](../concept.md#9-複雑な設定も書けて黙って間違えない)。黙って何もしない、を作らない）:

- 設定を読むとき（終了コード 3、`Cuno.toml` のどのルールかを示す）:
  - `inputs`・`outputs` のどれかがない、または空。`command` と `commands` の両方がある、どちらもない、または空（`commands` の中の空のコマンドも）。
  - プログラムが空か、プレースホルダを含む。
  - 知らないプレースホルダ、使えない場所のプレースホルダ、`outputs` が 2 つ以上なのに `{out}`。
  - `outputs` に `..` や絶対パス、空の出力。
  - 読めない glob（ドライブ文字（`C:`）や `/` で始まるものを含む）。
- ビルドの計画を立てるとき（終了コード 3、何も実行しない）:
  - `inputs` のどれかのパターンが 1 つのファイルにも一致しない（`allow-empty = true` のルールを除く。そのルールは、一致するファイルがなければ何も実行しない）。
    - 理由（既定でエラー）: パターンの打ち間違いを見つけるため。まだソースのない段階（最初のコンピュートシェーダーを書く前の `shaders/cs/*.hlsl`）のルールを先に書くときだけ、`allow-empty` で許す。
  - 2 つの出力（同じ入力のものでも、別の入力や別のルールのものでも）が同じファイルになる。
  - ある出力が、別の出力のディレクトリと重なる（`out` と `out/x.h`）。
  - 出力が生成先のディレクトリそのものになる（ルート直下の入力に `{dir}` だけの出力）。
  - コマンドのプログラムが見つからない（名前は `PATH` の絶対パスのディレクトリだけで探し、プロジェクトのディレクトリでは探さない）。
- 実行したとき（終了コード 1、コンパイルの失敗と同じ扱い）:
  - コマンドが失敗した（`commands` では、最初に失敗したもの。残りは実行しない）。
  - 成功したのに宣言した出力のどれかがない（`the rule for <入力> did not write <出力>`）。出力と依存ファイルは実行の前に消すので、前の実行の残りを今回の出力とはみなさない。

コマンドの出力は、コンパイラの出力と同じように表示する（[コマンドの仕様](commands.md#形式)）。`-v` では、実行するコマンドを表示する。`commands` では、ルールの手順を始めるときに、すべてのコマンドを順に示す（前のコマンドが失敗すると、後のものは示しても実行しない）。出力は、標準出力・標準エラー出力それぞれ、コマンドの順につなげて示す。

## 出力

**Linux でのファイル名**: オブジェクトは `.o`（ヘッダ依存のファイルは `.d`）、実行ファイルとテストの実行ファイルは拡張子なし、`static` は `lib<名前>.a`（`ar rcs`）、`shared` は `lib<名前>.so`。import ライブラリはない。

`shared` の `.so` は、Windows の DLL と同じく実行ファイルの隣に置く。実行ファイルは `-Wl,-rpath,$ORIGIN` を付けてリンクし、`.so` を自分の隣から探させる。テストの実行ファイルは、同じディレクトリを自分の場所からの相対パス（`-Wl,-rpath,$ORIGIN/../../..`）で探させる（[リンク](#リンク)）。レシピの `.so` も実行ファイルの隣にコピーする（レシピの `install/lib/` の `*.so` と `*.so.*`）。

- 理由: `LD_LIBRARY_PATH` を設定しなくても、cuno の外（手で実行する、デバッガ、`target/` ごとコピーする）で起動できる。Windows と同じ置き方なので、出力の場所を決める規則が OS で分かれない。

Linux では、`shared` のパッケージのソースは `-fPIC -fvisibility=hidden`、`static` のパッケージのソースは `-fPIC` でコンパイルする（本体は実行ファイルとテストにも使うので、それらにも同じオブジェクトをリンクする。[コンパイル](#コンパイル)）。

**compile_commands.json を常に出力する**（clang-tidy とエディタ補完のため）。

置き場所は**プロジェクト直下**（`<プロジェクト>/compile_commands.json`）。`cuno new` が `.gitignore` に追加する。ワークスペースでは、ルートに 1 つ置き、全メンバーのソースを載せる（[設定ファイルの仕様](manifest.md#共有するもの)）。

- 理由: clangd が自動で探すのは「ソースの親ディレクトリ」とその `build/` サブディレクトリだけで、`target/` 内は探さない。直下に置けば、設定なしで clangd が動く。利用者が書く設定ファイルではなく生成物なので、「設定ファイルを増やさない」方針には触れない。
- 検討した他の方式: `target/` 内に置き cuno が `.clangd` を生成する（設定ファイルが増える）、利用者がエディタで場所を設定する（手間が利用者に移る）。

**生成はコンパイルと独立**: cuno がビルドグラフ（実行予定のコンパイルコマンド）から生成する。コンパイルの成否に関係なく、`build` / `run` / `check` / `test` / `bench` / `lint` のいずれを実行しても最新の内容に更新される。使うコンパイラが決まった後なら、ビルドの計画が失敗したとき（ルールのプログラムが見つからない、パスが長すぎるなど）も、エラーを報告する前に書く。エディタはビルドできない状態でもソースを開くため。`benches/` のソースも、`dev` の設定で載せる。`fmt` では生成しない（コンパイラなしで動くため。[開発ツールの仕様](dev-tools.md#対象ファイル)）。まだ一度もビルドしていなくても `cuno lint` が動く。

**単体で解決できる内容にする**: MSVC / Windows SDK のインクルードパスと、使う MSVC のバージョン（`-fms-compatibility-version=<cl のバージョン>`）を明示的に書く。

- 理由: Developer Command Prompt の外で動く clangd でも、標準ヘッダや Windows のヘッダを見つけ、ビルドと同じ `_MSC_VER` で解析できるようにするため。

書き方は次のとおり。

- インクルードパスは、ツール自身の組み込みヘッダより後に探される形で書く（cl 形式は `/imsvc`、clang は `-idirafter`）。
  - 理由: ビルドでも `INCLUDE` は組み込みヘッダの後に探されるため。`-isystem` では Windows SDK の `stddef.h` などが clang 自身のものより先に見つかり、ビルドと違うプログラムを解析してしまう。
- インクルードパスは、コンパイルの引数より前に書く。
  - 理由: ビルドでは `INCLUDE` が利用者の `flags` の `-idirafter` より先に探されるので、後に書くと利用者のディレクトリが先に探され、ビルドと違うヘッダを解析しうる。
- clang の形式には `-nostdlibinc` も付ける。`-nostdlibinc` は clang 自身の組み込みヘッダを残し、それ以外の標準の場所だけを外す。cl 形式の `/imsvc` は `INCLUDE` より先に探されるので要らない。
  - 理由: clang は、環境変数の `INCLUDE`（ないときは自分で見つけた Visual Studio）のヘッダを `-idirafter` より先に探すため、付けないと、ツールを動かす環境によって別のツールセットの標準ヘッダを解析してしまう。
- Windows の GCC では、MSVC と Windows SDK のインクルードパスの代わりに GCC 自身のインクルードのディレクトリ（[ツールチェーンの仕様](toolchain.md#mingwgcc)）を同じ形（`-nostdlibinc` と `-idirafter`）で書き、ターゲット `--target=x86_64-w64-mingw32` と GCC のバージョン（`-fgnuc-version=<GCC のバージョン>`）も書く。
  - 理由: clang 系のツールは、プログラム名の `gcc` からはターゲットを知らず、既定の `x86_64-pc-windows-msvc` として MinGW のヘッダを読むため、`stdio.h` などでエラーになる。ターゲットを書けば、GCC のヘッダをそのまま読める（clang-tidy 22 と GCC 16 で確かめた）。バージョンを書くのは、MSVC の `-fms-compatibility-version` と同じく、ビルドと同じ `__GNUC__` で解析するため。書かないと clang は GCC 4.2.1 を名乗り、`#if __GNUC__ >= 10` の中を、ビルドとは違う形で解析する。
- Linux では、clang も GCC も、ビルドのコマンドをそのまま書く。インクルードのディレクトリの一覧（`-nostdlibinc` と `-idirafter`）も、ターゲットも、`-fgnuc-version` も書かない。clang 系のツールは、Linux の Clang と同じく GCC のヘッダを自分で見つける。
  - 理由: Linux の標準ヘッダは環境変数ではなくシステムの決まった場所にあり、ツールが自分で見つけられる。GCC のバージョンを名乗らせると、glibc と libstdc++ のヘッダが、clang の対応しない GCC 向けの書き方を使い、解析が失敗する（clang 18 と GCC 13 で、glibc の `<stdio.h>` が引数つきの `__malloc__` 属性でエラーになることを確かめた）。clang 系のツールの既定の対象は GCC と同じなので、ターゲットも要らない。
  - 代償: GCC のコマンドの解析は、GCC ではなく clang の `__GNUC__`（4.2.1）で行う。`#if __GNUC__ >= 10` の中は、ビルドとは違う形で解析される。

**clang 系のツールが読む形で書く**: このファイルを読むのは clangd・clang-tidy で、cl のコマンドも clang-cl として読む。そのため、ビルドと同じ意味になるよう次の 3 点だけ書き換える。

- `/c` は `-c` と書く（cl も受け付ける）。clang-cl は解析だけのとき `/c` を「使われない引数」と警告し、`warnings-as-errors` ではそれがエラーになるため。
- MSVC の規格指定のうち clang-cl が知らないもの（`/std:c++23`、`/std:clatest`）は、同じ規格の clang-cl の指定（[コンパイル](#コンパイル)の表の clang-cl の列）に書き換える。そのままでは clang-cl が無視し、古い規格で解析するため。
- MSVC の `/GL`（`lto` の指定）は書かない。リンク時の最適化の指定で解析には関係がなく、clang-cl は解析だけのときこれを「使われない引数」と警告し、`warnings-as-errors` ではそれがエラーになるため。

内容が前回と同じときは書き直さない。エディタがファイルの更新を見て、ビルドのたびに解析し直すことがないように。

**内容は常に固定**: 「`dev` プロファイル + `CUNO_TEST` を定義した状態」のコマンドを書く。どのプロファイルでビルドしても内容は変わらない。

- 理由: エディタの補完・clang-tidy がソース内テストのコードも解析できる（rust-analyzer がテストコードも解析するのと同じ）。ビルドのたびに内容が変わると、エディタの解析結果が揺れるため。

各コンパイルの出力（`output`）は、そのテストビルドのオブジェクトの場所（[出力先ディレクトリ](#出力先ディレクトリ)）を書く。通常ビルドのオブジェクトは `CUNO_TEST` なしでコンパイルしたものなので、名前を書くと別のものを指すことになる。

エントリファイルはテストビルドに含まれない（[プロジェクト構成の仕様](project-layout.md)）が、エディタと clang-tidy が解析できるよう載せ、その `output` には、テストビルドの配置で置かれるはずの場所を書く（どのビルドもそこには作らない）。`tests/` のファイルも載せる。同梱のランタイム（`cuno/test_main.c`）は利用者のソースではないため載せない。

ルールが作るソースと生成先のディレクトリ（[カスタムルール](#カスタムルール)）も、`dev` のビルドが作る場所で書く。そこにファイルがあるのは、`dev` プロファイルで `build` / `run` / `test` / `check` のどれかを実行した後か、`cuno lint` の後。`--release` などほかのプロファイルでしかビルドしていなければ、エディタは生成したヘッダを見つけられない。

- 理由: 内容をプロファイルによらず固定するため。ほかのプロファイルのビルドのたびに `dev` のルールも実行すれば見つかるが、ビルドしないプロファイルのためにプログラムを実行することになる。

各コンパイルのコマンドから、ヘッダ依存の引数（[常に付けるフラグ](#常に付けるフラグ)）は除く。cuno が差分判定のために書かせるファイルで、ソースの意味には関わらないため。

隣に、cuno のプロセスごとの名前（`compile_commands.json.<プロセス ID>.partial`）で新しく作って書き、名前を変える。同時に走る 2 つのビルドが同じものを使うことはない。その名前にすでにあるもの（プロジェクトが置いたリンクなど）は先に消し、消せなければ書かずに下の警告にする。どちらでも、その先には書き込まない。

書き込めなかった場合は警告を出す。書き込めないことを理由にビルドを止めることはない。

```text
warning: could not write compile_commands.json: <理由>
```

### 出力先ディレクトリ

既定は `target/`。中身はターゲットごとに整理する。

- 通常: `target/<プロファイル名>/`。ただし `dev` プロファイルは cargo と同じく `debug/` とする（`target/debug/`、`target/release/`、独自プロファイルは `target/profiling/` など名前のまま）。
- クロスコンパイル時: `target/cross/<ターゲット>/<プロファイル名>/`
  - 理由: `cross` の下にまとめると、ターゲットの名前（`aarch64-linux-android` など）と同じ名前の独自プロファイルが、同じディレクトリを指さない。
- テストビルド: `target/<プロファイル名>/test/<パッケージ名>/`（下記）。
- 中間ファイル（オブジェクト等）: `target/<プロファイル名>/obj/<パッケージ名>/`。出力先を複数プロジェクトで共有しても衝突しないようにする。
- ライブラリ（`[lib]`）: `target/<プロファイル名>/lib/`。DLL だけは `target/<プロファイル名>/`（[プロジェクト構成の仕様](project-layout.md#ライブラリ)。名前は上の「ライブラリの作成」）。

プロファイルのディレクトリに cuno が作るディレクトリは、`bench`（ベンチマーク）、`coverage`（[カバレッジ](testing.md#カバレッジ)）、`gen`（ルールの出力）、`lib`、`obj`、`test` の 6 つ。実行ファイルとパッケージには、これらと同じ名前を付けられない（[プロジェクト構成の仕様](project-layout.md#エントリファイルとパッケージ本体)）。

理由: 拡張子のない OS では、実行ファイルとディレクトリが同じパスになる。どの OS でも拒むのは、ある OS で通るプロジェクトが、ほかの OS で止まらないようにするため。

ベンチマークの実行ファイルは `target/<プロファイル名>/bench/<パッケージ名>/bin/`。`benches/` のソースのオブジェクトは、パッケージ本体と同じ中間ファイルのディレクトリ（`target/<プロファイル名>/obj/<パッケージ名>/benches/...`）に置き、本体はプログラムのビルドのオブジェクトをそのままリンクする。

テストビルドの出力先は `target/<プロファイル名>/test/<パッケージ名>/`。`CUNO_TEST` を定義したオブジェクトが通常ビルドのものと混ざらないように分ける。パッケージ名を入れるのは中間ファイルと同じ理由。オブジェクトは、中間ファイルと同じく、プロジェクト内でのソースの位置に置く（`target/debug/test/<パッケージ名>/src/calc.cpp.obj`）。

- テスト実行ファイルは `test/<パッケージ名>/bin/` に置く。ソース内テストは `<パッケージ名>`、`tests/foo.cpp` は `tests-foo`（それぞれに実行ファイルの拡張子が付く。Windows では `.exe`）。
- 同梱のランタイム（[テストの仕様](testing.md)）のオブジェクトは `test/<パッケージ名>/cuno/` に置く。
- `cuno test` がテストの結果を受け取るファイルは、`test/` の下に実行ごとに作るディレクトリに置き、終わったら消す。同時に動く 2 つの `cuno test` が互いの結果を読まないようにするため。

理由: 実行ファイルが、オブジェクトの置き場（`src/`・`tests/`）と重ならないようにするため。

2 つのテスト実行ファイルが同じ名前になる場合（`tests/foo.c` と `tests/foo.cpp`、パッケージ名 `tests-foo` と `tests/foo.cpp` など）はエラー（終了コード 3）にして、両方のファイルを示す。ソース内テストは `src/` と示す。比べ方は実行ファイル名の重複（[プロジェクト構成の仕様](project-layout.md)）と同じく、Windows では大文字と小文字を区別しない。

```text
error: two test executables are named `tests-foo`: src/ and tests/foo.cpp
```

- 理由: 同じ名前のまま作ると、一方のリンクがもう一方を上書きし、そのテストが実行されないまま成功と報告されるため。

出力先の中で、ソースやテストの名前から cuno が作るファイルとディレクトリの名前（オブジェクト、テスト実行ファイルなど）は、ASCII でない文字を、UTF-8 のバイトごとに `%` と 16 進の大文字 2 桁で書く（`日本語.c` は `%E6%97%A5%E6%9C%AC%E8%AA%9E.c.obj`）。`%` 自身も `%25` と書く。Unicode として読めない名前（対にならないサロゲートを含む名前）は、ASCII でない UTF-16 の単位と `%` を、`%u` と 16 進の大文字 4 桁で書く。どのコンパイラでも同じ。

- 理由: MinGW の GCC のアセンブラとリンカは、ASCII でないパスを開けない（[ツールチェーンの仕様](toolchain.md#mingwgcc)）。`%` も書き換えるので、2 つの名前が同じ名前になることはない。

`cuno clean`（指定なし）は、cargo と同じく出力先全体を削除する。

ビルド（`build` / `run` / `check`）は、出力先を作ったとき、または空の出力先を使い始めたときに、その直下に印のファイル `.cuno-target` を置く。中身のある既存のディレクトリには置かない。`cuno clean` は、この印のない出力先を削除しない。

- 理由: 出力先がプロジェクトの中を指していても、`src` や `.git` のように cuno が作ったのではないディレクトリかもしれない。名前の決まりでは防ぎきれないため、cuno が自分で作ったと分かるものだけを削除する。

Windows では、ビルドは出力先の直下に、cl.exe の表示を覚えておく `.cuno-msvc` も置く（[ツールチェーンの仕様](toolchain.md#visual-studio--build-tools)）。

出力先は利用者が変更できる。優先順位:

1. コマンド引数 `--target-dir`
2. 環境変数 `CUNO_TARGET_DIR`
3. プロジェクト単位の `.cuno/config.toml`
4. `Cuno.toml` の `[build] target-dir`
5. ユーザー単位の `<管理ディレクトリ>/config.toml`
6. 既定値 `target/`

出力先が空、またはプロジェクトのルートかその上のディレクトリ（プロジェクトの外では、カレントディレクトリかその上。ビルド系コマンドと `cuno clean` は、プロジェクトの外ではプロジェクトがないことを先に示すので、これを示すのは `cuno doctor`。[コマンドの仕様](commands.md#cuno-build--cuno-check)）を指す場合はエラー（終了コード 3）。

どの層で指定しても同じで（環境変数 `CUNO_TARGET_DIR` は、値が空なら設定されていないものとして扱う。[設定ファイルの仕様](manifest.md#2-階層の設定)）、優先順位で採用されない層の値も確かめる（`--target-dir` があっても、`Cuno.toml` の `target-dir = "."` はエラー）。

- 理由: 書き方（`""`、`"."`、`"a/.."`）や、どの層が採用されるかで結果が変わると、ほかの層の指定を外したときに初めてエラーになる。
- 理由: `cuno clean` は出力先全体を削除するため。`target-dir = "."` のような指定を許すと、プロジェクトのソースごと消えてしまう。

出力先は、Windows の `\\?\` を付けた書き方（`\\?\C:\…`、`\\?\UNC\<server>\<share>\…`）でも書ける。cuno は、どの層の値も普通の書き方（`C:\…`、`\\<server>\<share>\…`）に直して使う。

- 理由: MSVC の cl.exe は、リンクのとき `\\?\` を付けたオブジェクトのパスを壊して link.exe に渡し、リンクに失敗する（cl 19.52 で確認。clang・clang-cl・GCC は通る）。どのコンパイラにも同じ書き方のパスを渡す。`\\?\` を付けたパスは、パスを正規化するツール（Rust の `canonicalize` など）が作るので、そこから渡された値でもビルドできるようにする。

普通の書き方に直すと別の場所を指すものは、エラー（終了コード 3）にする。`\\?\` の下では、`.` と `..`、名前の末尾の `.` と空白、`/`、`CON` などの装置名も、そのままの名前として扱われるため。対象は次のもの。

- `.` か `..` の部分
- 末尾が `.` か空白の名前
- `/` を含む名前
- 装置名（`CON`、`PRN`、`AUX`、`NUL`、`COM1`〜`COM9`、`LPT1`〜`LPT9`。大文字と小文字を区別せず、最初の `.` より前の部分で比べるので、拡張子が付いていても同じ）
- ルートのないドライブ（`\\?\C:`。普通の書き方の `C:` はそのドライブの現在のディレクトリ）
- サーバー名か共有名のない共有（`\\?\UNC\<server>`。普通の書き方では今のドライブのパスになる）
- ドライブでも共有でもない `\\?\` のパス（`\\?\GLOBALROOT\…` など）

エラーは次のとおり。`<どの値か>` は `--target-dir`、`CUNO_TARGET_DIR`、またはファイルの値なら ``` `build.target-dir` in <ファイル> ```（ほかの `target-dir` のエラーと同じく、書いた行も示す）。

```text
error: <どの値か> is `<パス>`, which cannot be written without \\?\
help: write the output directory without \\?\
```

ほかの `target-dir` の確かめと同じく、優先順位で採用されない層の値も確かめる。直せた値は、空やプロジェクトのルートかその上を指さないか、プロジェクトに置かれた層ならプロジェクトの中を指すかを、直した後の書き方で確かめる。

- 理由: 黙って直すと、利用者が指したのとは別のディレクトリに出力し、`cuno clean` がそこを削除する。

ビルドするマシンが Windows のとき、ビルド系コマンド（`build` / `run` / `check` / `test`）は、計画したすべての手順（最新で実行しないものも含む）の出力と、その横に置くファイル（記録の `<出力>.cuno-state`・`<出力>.cuno-output` と、手順を始めた時刻を測る `<出力>.cuno-start`）について、絶対パスの長さを確かめる。パスが 259 文字を超えるものがあれば、何もコンパイルする前にエラー（終了コード 3）にする。

ディレクトリを作れる長さ（247 文字）は別に確かめない。記録の名前は出力の名前に 12 文字（`.cuno-output`）を足したものなので、記録のパスが 259 文字以内なら、そのディレクトリは必ず 247 文字以内になる。

長さは UTF-16 の単位で数える。Windows の長いパスの設定（`LongPathsEnabled`）によらない。

`cuno test` では、実行するときに作る一時ファイルも、名前が取りうる最も長い形（`test/cuno-test-4294967295-99/result-99999-99999.txt`、プロセス ID と番号が最大の桁）で確かめる。

出力の横に置く記録（`<出力>.cuno-state`、`<出力>.cuno-output`）は、記録と同じディレクトリに、cuno のプロセスごと・記録ごとの名前（`.cuno-partial-<プロセス ID>-<番号>`）で新しく作って書き、記録の名前に変える。同時に走るビルドや手順が同じものを使うことはなく、その名前にすでにあるもの（プロジェクトが置いたリンクなど）は先に消し、消せなければ書かない（`.cuno-state` ならその手順は次も実行し、`.cuno-output` なら次に最新のとき何も表示しない）。この `.partial` も、各出力のディレクトリで最も長い形（`.cuno-partial-4294967295-18446744073709551615`）で確かめる。

ヘッダ依存のファイルと PDB は、同じオブジェクトや実行ファイルの記録より短いので、記録を確かめれば足りる。

エラーは次のとおり。`<パス>` は、制限を超えたもののうち最も長いファイルの絶対パス。

```text
error: the build would write <パス>, which is <数> characters, longer than Windows allows
help: build into a directory with a shorter path (--target-dir, CUNO_TARGET_DIR or [build] target-dir)
```

- 理由: Windows の MAX_PATH（終端を含めて 260。ディレクトリを作れるのは、終端を含めて 248 まで）を超えると、MSVC と GCC はコンパイルで失敗し、clang と clang-cl はビルドは通るが作った実行ファイルを起動できない（`LongPathsEnabled` が既定の 0 の Windows で確認）。コンパイラごとに違う形で、途中まで進んでから失敗するので、ビルドの前に同じ形で止める。`LongPathsEnabled` を有効にしても、コンパイラが長いパスに対応するとは限らないので、設定によって変えない。

プロジェクトに置かれた層（`Cuno.toml`、`.cuno/config.toml`）の `target-dir` は、プロジェクトの中を指さなければならない。外を指す場合はエラー（終了コード 3）。採用されない層でも同じ。エラーは書いたファイルと行を示す。

```text
error: `build.target-dir` in .cuno/config.toml points outside the project: <パス>
help: set it in the user-level config, CUNO_TARGET_DIR or --target-dir to put the output outside the project
```

プロジェクトの外に置きたい場合は、ユーザー単位の config、環境変数 `CUNO_TARGET_DIR`、`--target-dir` で指定する。

- 理由: これらのファイルはリポジトリと一緒に配られうる。`cuno clean` は何も実行せずに出力先を削除するため、クローンしたプロジェクトがプロジェクトの外のディレクトリを消させることを防ぐ。ビルドがプロジェクトの設定を信用することについては [設定ファイルの仕様](manifest.md#プロジェクトの設定と信用) を参照。

既定の出力先（コマンドライン・環境変数・設定ファイルのどれにも `target-dir` がないときの、プロジェクトの `target`）がリンク（ジャンクション、シンボリックリンク）なら、そのまま使い、リンクの先に出力する。プロジェクトの外を指していてもエラーにしない。リンクの先は確かめない（先がなければ、出力先を作るところで失敗する）。

パスの長さ（上記）は、リンクを通った書き方のパスで測る。`cuno clean` は、印のファイルの有無によらず、リンクだけを消し、リンクの先の中身は消さない。書いた `target-dir` の扱いは、上のとおりで変わらない。

- 理由: 出力を別のディスクに置くために、利用者が自分で作るリンクだから。`cuno clean` がリンクの先を消さないので、クローンしたプロジェクトにコミットされたリンクでも、外のディレクトリを消させることはできない。

`cuno new` は出力先を `.gitignore` に追加する。

## プロファイル

標準で `dev`（既定）と `release` を持つ。`--release` で切り替える。

独自プロファイルを、既存のものを継承して作れる。`--profile <名前>` で使う。

```toml
[profile.profiling]
inherits = "release"   # 継承元のプロファイル（dev / release / 他の独自プロファイル）
debug-info = true

[profile.profiling.build]
defines = ["PROFILING"]
```

- 独自プロファイルは `inherits` が必須。ないとエラー（終了コード 3）。`inherits` は `dev` と `release` には書けない。継承の連鎖は `dev` か `release` で終わる。循環や、ないプロファイルを指せばエラー（終了コード 3）。
- 値は、継承元から順に重ねる。`opt-level`・`debug-info`・`debug-assertions`・`lto` は継承元の値を、書いたものが上書きする。`[profile.<名前>.build]` も、継承元の `[profile.<継承元>.build]` の上に重ねる（ほかの層と同じ重ね方。[設定ファイルの仕様](manifest.md#設定の重ね合わせ)）。
  - 理由: `release` に書いた定義が、それを継承したプロファイルで黙って落ちると、`Cuno.toml` の意図と違うフラグでビルドされる。
- 出力先は `target/<名前>/`（`dev` は `debug`、`release` は `release`）。名前は ASCII の英数字・`-`・`_` で、英字で始まる。次の名前は使えない（大文字と小文字は区別しない）。これらに合わない名前はエラー（終了コード 3）。
  - cuno が出力先の直下に書くディレクトリの名前: `debug`・`release`・`recipes`・`ide`・`cross`
  - Windows がファイルの名前に使わせない名前: `con`・`prn`・`aux`・`nul`・`com1`〜`com9`・`lpt1`〜`lpt9`
- 1 つの `Cuno.toml` の中で、大文字と小文字だけが違う 2 つのプロファイル（`Fast` と `fast`）は定義できない。定義すればエラー（終了コード 3）。
  - 理由（この項と上の項）: 設定の違う 2 つのビルドが同じ場所で互いを上書きすると、切り替えるたびにすべてビルドし直しになり、古い成果物を使う恐れもある。Windows と macOS の既定のファイルシステムは大文字と小文字を区別しないので、`Fast` と `fast` は同じディレクトリになる。どの OS でも同じ `Cuno.toml` が同じに読めるよう、OS によらず断る。
- ワークスペースでは、`[workspace.profile.<名前>]` に書いた独自プロファイルを全メンバーが持つ（[設定ファイルの仕様](manifest.md#受け継ぐ設定)）。メンバーが自分の `Cuno.toml` で定義することもできる。ビルドするメンバーのどれかがそのプロファイルを持たなければ、そのメンバーを示してエラー（終了コード 3）。
  - 理由: `dev` / `release` の設定がメンバーごとなのと同じにする。持たないメンバーを別のプロファイルで黙ってビルドすると、`Cuno.toml` の意図と違うフラグになる。
- 依存も、ルートのプロファイル（継承を解いたもの）でビルドする（[依存ライブラリの仕様](dependencies.md#依存とともにビルドする)）。レシピの CMake のビルドは、これまでどおりプロファイルによらない（`sanitize` を除く。[依存ライブラリの仕様](dependencies.md#ビルド)）。
- `--profile` にないプロファイルを書けばエラー（終了コード 3）で、あるものを示す（`help: use dev, release or profiling`）。

各項目と値の説明は [設定ファイルの仕様](manifest.md) の `[profile.<name>]` を参照。

## ビルド設定

**define / include パス**: `Cuno.toml` に書く。

```toml
[build]
defines = ["GAME_DEBUG"]
include-dirs = ["third_party/include"]
```

**生フラグの逃げ道**: 抽象化された設定で足りない場合、コンパイラ系統ごとに生のフラグを書ける。

```toml
[build.msvc]
flags = ["/Zc:preprocessor"]
```

**プリコンパイルヘッダ**: opt-in。コンパイラごとの違いは cuno が吸収する。

```toml
[build]
precompiled-header = "src/pch.h"   # パッケージのルートからのパス
```

- cuno は、このヘッダをパッケージの各ソースの先頭に強制で含める（MSVC・clang-cl は `/FI`、clang・GCC は `-include`）。ソースに `#include "pch.h"` を書く必要はない。
  - 理由: PCH を使えるかどうかにかかわらず、どのコンパイラでも同じ意味でコンパイルする。ソースが先頭で `#include` する方式では、書き忘れたときに MSVC はエラーにし、clang と GCC は PCH を黙って使わずに通す。
- PCH はパッケージの言語（`c-std` だけを書けば C、それ以外は C++。[設定ファイルの仕様](manifest.md#package)）で 1 つ作り、その言語のソースにだけ使う。C++ のパッケージの C のソースには含めない。C のソースがヘッダの中身に頼っていれば、コンパイルエラーになる。
- 作り方: MSVC・clang-cl は宣言 1 つだけのソースから `/Yc` で作り、各ソースを `/Yu` と `/Fp` でコンパイルする。clang は `-x c++-header`（C は `-x c-header`）で `.pch` を作り、`-include-pch` で使う。GCC は、ヘッダを `#include` するだけのファイルから `.gch` を作り、そのファイルを `-include` して使う。PCH は、プログラムのビルドでは `target/<プロファイル名>/obj/<パッケージ名>/pch/` に、テストビルドではテストのオブジェクトのディレクトリに、別々に作る。
  - 理由: GCC は、ヘッダそのものをコンパイルすると、その `#pragma once` を警告する。テストビルドは `CUNO_TEST` を定義してコンパイルするので、PCH の中身がプログラムのものと違う。
- PCH がビルドし直されると、それを使うソースはすべてビルドし直す（ヘッダの依存の記録にかかわらず）。
  - 理由: PCH の中のヘッダの変更が、ソースの依存の記録に表れないコンパイラがあっても、古い PCH でコンパイルしたオブジェクトを残さない。
- `compile_commands.json` と `cuno check` は、ヘッダを強制で含めるだけで、PCH を使わない（コンパイルして確かめるコンパイラの `cuno check` を除く）。`compile_commands.json` には、強制で含めるヘッダ（`-include` / `/FI`）だけを書き、PCH を使うフラグは書かない。
  - 理由: エディタ（clangd）はコンパイラの PCH を読めない。ヘッダを含めれば、同じ意味で解析できる。
- `tests/` の統合テストとテストビルドにも使う。依存のパッケージには使わない（依存の `precompiled-header` は、その依存のビルドで使う）。
- パスは、パッケージのルートから読む（`[workspace.build]` に書けば、ほかのパスと同じくワークスペースのルートから）。そこにヘッダのファイルがなければエラー（終了コード 3）。`compile_commands.json` を書くとき（`cuno lint` など）も同じ。
- 後の層で `precompiled-header = ""` と書けば、前の層のヘッダを使わない（`[profile.release.build]` で release だけ切るなど）。
- ヘッダだけのライブラリなど、ヘッダの言語のソースを持たないパッケージは、PCH を作らない。cuno のテストの実行時ライブラリ（`test_main.c`、`test_registry.c`）と、cuno がコンパイルするフレームワークのソース（doctest の `doctest_impl.cpp`・`doctest_main.cpp`）にはヘッダを含めない（パッケージのソースではないため）。MSVC の C のテストビルドは、ソースごとに違う `CUNO_TEST_UNIT` を定義するので、ヘッダを強制で含めるだけで PCH を使わない。

**ユニティビルド**: opt-in。大規模プロジェクトのフルビルド高速化用。

```toml
[build]
unity = true
unity-exclude = ["src/legacy/*.cpp"]   # まとめないソース（任意）
```

- `cuno build`・`cuno run` のビルド（テストビルドでないもの）で、パッケージの本体のソース（`src/` のうち、実行ファイルの入口を除くもの）を、パスの順に並べ、言語ごとに 8 個ずつ 1 つのファイルにまとめてコンパイルする。まとめたファイルは `target/<プロファイル名>/obj/<パッケージ名>/unity/` に置き、各ソースをそのパスのまま `#include` する。ファイルの名前は中身から決めるので、まとめたファイルに入るソースが変われば、別のファイルとしてコンパイルし直す。使わなくなったまとめたファイルは消す。
  - 理由: 8 個ずつなら、並列にコンパイルでき、1 つのソースを変えたときにビルドし直すのもそのまとめたファイルだけで済む。まとめる数は cuno が決め、設定は増やさない。ソースを足すと、それより後ろのまとめたファイルはまとめ直しになりビルドし直す。
- 実行ファイルの入口（`main` を持つソース）、`tests/` のテスト、カスタムルールが生成したソースは、まとめない。
- `cuno test` のテストビルドと `cuno check` は、まとめずに各ソースをコンパイルする。
  - 理由: テストは、まとめたことで意味が変わったコードでなく、書いたとおりのコードを確かめる。テストの書き方（[テストの仕様](testing.md)）も、利用者が各ソースに同じ名前で置く補助（`static` 関数など）が、まとめると重なる。`cuno check` は、各ソースの診断を出す。そのため、まとめたビルドだけが通す警告（下記）を `cuno check` が報告することがある。
- `unity-exclude` のパターン（パッケージのルートからのパス。`[workspace.build]` に書いたものは、ほかのパスと同じくワークスペースのルートからのパス。[設定ファイルの仕様](manifest.md)）に合うソースは、まとめず単独でコンパイルする。同じ名前の `static` 関数を持つなど、まとめるとコンパイルできないソースに使う。
- `unity-exclude` のパターンが、まとめるソースのどれにも合わなければ、ビルドを続けたうえで警告する。`[workspace.build]` のパターンは、すべてのメンバーをビルドするとき（`-p` でメンバーを選ばないとき）に、どのメンバーのソースにも合わなければ警告する。

  ```text
  warning: `<パターン>` in unity-exclude of <ファイル> matches no source that is batched
  ```

  - 理由: 書き間違えたパターンは、除くつもりのソースを黙ってまとめるファイルに入れる。まとめると意味が変わるだけでコンパイルは通るソース（上記）では、成功と報告して誤ったプログラムを作る。
- まとめると、1 つのソースの `using namespace`、マクロ、`#pragma`（警告の抑止など）が、同じまとめたファイルの後ろのソースにも効く。前のソースが先に読んだヘッダ（`#pragma once` やインクルードガード付き）は、後ろのソースがその前に `#define` した設定（`NOMINMAX` など）では読み直されない。どれもコンパイルエラーにならず、呼ばれる関数や値が変わったり、`warnings-as-errors` で止まるはずの警告が通ったりする。ユニティビルドは、これを承知で使う opt-in。
- `compile_commands.json` には、まとめる前の各ソースを書く。
  - 理由: エディタは、開いたソースのコマンドを探す。

**ビルドキャッシュ**: cuno はビルドキャッシュ（sccache / ccache）を使わず、既定で有効にすることもしない（[設定ファイルの仕様](manifest.md) の config の `[build] cache`、[ロードマップ](../roadmap.md#将来の検討事項)）。

## 未決

どれも、未実装の 3 層目（ビルドスクリプト）についてのもの。

- ビルドスクリプトが、[設計原則 9](../concept.md#9-複雑な設定も書けて黙って間違えない) に従ってエラーにする場合（一致するファイルが 0 件、宣言した出力が作られない、宣言の上書き、差分判定から漏れた入力）と、評価の順序（[設定ファイルの仕様「設定の重ね合わせ」](manifest.md#設定の重ね合わせ) と同じページに書く）
- ビルドスクリプトのファイル名・Lua のバージョン（Lua 5.4 / LuaJIT / Luau 等）・API
