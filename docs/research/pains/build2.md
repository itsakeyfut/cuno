# build2 の不満と問題

build2（[build2.org](https://build2.org/)。ビルドシステム `b`、パッケージマネージャ `bpkg`、プロジェクトマネージャ `bdep`、公開レジストリ [cppget.org](https://cppget.org/)）について、利用者が挙げる技術的な不満と問題を、根拠つきで記録する。ここでは痛みだけを書き、どう応えるかは書かない。

- 調査日: 2026-12-20。
- 調査バージョン: build2 0.18.1（2026-04-16 公開。0.18.0 は退行のため公開されなかった。[announce](https://lists.build2.org/archives/announce/2026/000035.html)）。読んだ文書は「Revision 0.18, April 2026」のもの。build2 を動かしてはいない。
- 証拠の書き方は [README.md](README.md#証拠の書き方) のとおり。

## 概念が多く、最初から難しい

**何が痛いか。** build2 はビルドの概念モデルを作り直しており、hello world の段階から CMake などと違う考え方を覚える必要がある。保守者もこれを認めている。

**根拠。**

- 保守者の Boris Kolpackov は、build2 は「build2 is (unfortunately) complex」で、既存のビルドシステムに比べて多くの基本を「reimagines」しており、「So many people find it too "alien" at first.」と書いた。「I wish it could be done in a simpler way.」とも書いている ([Boost list 2024-04-10](https://listarchives.boost.org/Archives/boost/2024/04/256520.php))。
- 公式 FAQ は、ビルドには「an elaborate and flexible conceptual model of build」が要り、「You may not get far without reading the documentation.」と書く。さらに「you will need to read a substantial amount of documentation, at least eventually」とも書く。同じ FAQ は、単純な単一プラットフォームのプロジェクトには「May be an overkill」だとしている ([FAQ](https://build2.org/faq.xhtml))。
- 複数のターゲットを export する仕組みについて、常連の貢献者が 2021 年に「requires understanding the inner working of `build2`」であり、新しく来た人には「very obtuse」だと書いた。この issue は 2026-12 時点で開いたままである ([build2#132](https://github.com/build2/build2/issues/132))。
- 「I found it to be much more complex than I expected.」(dev.to、約 4 年前)【逸話・集約サイト経由】、「Its configuration is in an ugly DSL and is imperative.」(r/cpp、約 5 年前)【逸話・集約サイト経由】([saashub](https://www.saashub.com/build2))。元の投稿は未確認。

**今も残るか。** 残っている（確認済み）。FAQ の記述は現行であり、#132 も開いている。

## 上流のビルドを包めず、依存はすべて移植が要る

**何が痛いか。** build2 の依存として使うには、パッケージを build2 の buildfile で作り直す必要がある。CMake などの上流のビルドを呼んで包む手段はない。そのため、使いたいライブラリが cppget.org に無ければ、利用者が移植するしかない。

**根拠。**

- Packaging Guide は、「there is no support for "wrapping" or otherwise adapting third-party projects' existing build systems」と明言する。手順には「Tweak the generated buildfiles to match upstream build」が含まれる。「While replacing the build system unquestionably requires more work upfront」と、先払いの手間も認めている ([Packaging Guide](https://build2.org/build2-toolchain/doc/build2-toolchain-packaging.xhtml) 1 章)。
- 同じガイドは、難しいライブラリについても書いている。「sooner or later you will run into a more complex library」(2.4.13)、上流のテストは「unfortunately little common ground in how they are arranged, built, and executed」(2.6.1)。
- vcpkg のパッケージを build2 パッケージとして作り直す案は、2019 年に起票された ([build2#35](https://github.com/build2/build2/issues/35))。CMake File API を使った試作については、貢献者が「painful, good enough to consume packages, and rather flaky」という評価に同意している (2022-06)。保守者は 2023-01 に、作り直しは「they will always be second-class citizens」なので良い考えだと思わなくなったと書いた。代わりに、vcpkg をシステムパッケージマネージャとして扱う統合を検討するという。
- cppget.org の表示は「656 Packages」である ([cppget.org](https://cppget.org/), 2026-12-20)。「not that many packages compared to Vcpkg」【逸話・集約サイト経由】、「it doesn't have as many packages as I'd like」【逸話・集約サイト経由】([saashub](https://www.saashub.com/build2))。vcpkg の同日の件数は未確認。
- 一方で、Boost は 2021 年に build2 向けにパッケージ化された ([blog 2021-11-02](https://build2.org/blog.xhtml))。

**今も残るか。** 残っている（確認済み）。Packaging Guide の記述は現行バージョンのものである。#35 は開いたままで、vcpkg 統合が実装されたかは未確認。

## 文書は多いが、急ぐ人には届かない

**何が痛いか。** 文書の量は十分にある（ビルドシステムのマニュアル、PDF のもの、モジュールごとの文書。[build2 Documentation](https://build2.org/doc.xhtml)）。しかし、よくある作業のやり方をすぐに見つけられないという評価がある。

**根拠。**

- Roseman Labs は 2021 年の移行で build2 を候補から外した。理由は「I was unable to quickly figure out from its documentation how I could accomplish common tasks」で、例として cppget.org に無い Boost のリンク方法を挙げている。改善点として「improving documentation-for-the-impatient is something where Build2 could improve.」と書いた ([Roseman Labs 2021-02-22](https://techblog.rosemanlabs.com/c++/build-systems/2021/02/22/c++-build-systems-our-transition-from-cmake-to-meson.html))。
- 社内のパッケージリポジトリを立てる方法の文書を求める issue が、2025-12 から開いている ([build2#501](https://github.com/build2/build2/issues/501))。`build.*` 変数を独立した節にする要望も開いている ([build2#444](https://github.com/build2/build2/issues/444))。
- コンパイルデータベースの節を読んでも生成できなかったという報告がある (2025-12-08)。これは手元のバージョンが 0.17.0 で、機能が無かったためだった ([build2#96](https://github.com/build2/build2/issues/96))【逸話】。

**今も残るか。** 一部残る。Roseman Labs の評価は 2021 年のもので、現行の文書でも当てはまるかは未確認。#501 と #444 は開いている。

## 構成とディレクトリのモデルが独特

**何が痛いか。** `bdep init` で作る「構成」（configuration）はソースの外に置かれ、default と forward の属性を持つ。これを切り替えたり、ブランチをまたいで使い回したりするのが手間である。

**根拠。**

- Rainer Deyke は 2024-04 に build2 を見直した際、次の点を挙げた ([Boost list 2024-04-10](https://lists.boost.org/archives/list/boost@lists.boost.org/message/YJ6TRQ7FBIWJYL7QOTHUZRCSEE3GLZHU))【逸話】。
  - `bdep` が `<project_name>/<project_name>` の入れ子を作り、「I can't put my build directories in the inner /or/ the outer <project_name>」。
  - 構成の名前を「once for the @name and once for the directory」と 2 回書く。
  - 「It wants me to use git.」
  - 構成が「appear to be stored in a sqlite database, not in a readable and editable text file」。
  - ただし本人は「haven't delved deep into Build2 yet」と断っている。同じ日に「I'm already starting to hate it」とも書いた ([Kolpackov の返信](https://lists.boost.org/archives/list/boost@lists.boost.org/message/UKL5ESNYFGFUQTOQNXLPRXTSVSATAU6M))。保守者は、レイアウトは変えられ、git なしでも使えると答えたとされる。ただしこの返信の本文は読めておらず、未確認である。
- default／forward の構成を切り替えるには、`bdep config set --no-default --no-forward @a` と `bdep config set --default --forward @b` の 2 コマンドが要る。これを 1 つにする要望が 2021 年から開いている ([build2#131](https://github.com/build2/build2/issues/131))。
- ブランチを切り替えると、構成に残ったパッケージのせいで `bdep deinit` が「package liba is not listed in <project>」で失敗する。この issue は 2023 年から開いている ([build2#257](https://github.com/build2/build2/issues/257))。複数の構成を名前のパターンで指定する要望 ([build2#367](https://github.com/build2/build2/issues/367)) と、プロジェクトのディレクトリ名を変える要望 ([build2#137](https://github.com/build2/build2/issues/137)) も開いている。

**今も残るか。** 残っている（#131・#257・#367・#137 は 2026-12 時点で開いている）。SQLite に保存するという点は、bpkg の SQLite を WAL にする issue があることから実際にそうだと読める ([build2#476](https://github.com/build2/build2/issues/476))。

## Windows は後回しになりやすい

**何が痛いか。** 保守者自身が、Windows の問題は直さずに置くことがあると書いている。MSVC の検出や選択にも、利用者が手を当てる場面が残る。

**根拠。**

- メタ issue で保守者は「Windows causes more drag on the development of `build2` than all other supported platforms combined」と書いた。そのため「the `build2` core development team often has no choice but to let things stay broken」とも書いている。挙げられた中には、MSVC の診断の色を出力のバッファリングと両立できない問題が含まれる ([build2#385](https://github.com/build2/build2/issues/385), 2024-05)。
- `cl` を指定すると、インストールされた中で最新のバージョンを選ぶ。そのため Preview バージョンの MSVC が入っていると、安定バージョンより Preview が選ばれる。この issue は 2021 年から開いている ([build2#130](https://github.com/build2/build2/issues/130))。
- 韓国語の Windows では、MSVC のバージョンの抽出が「unable to extract MSVC version」で失敗した。2026-01 に閉じられている ([build2#505](https://github.com/build2/build2/issues/505))。
- そのほか次の issue がある。MSVC で不正な `#include` を書くと `b` が「terminated abnormally: aborted」で落ちる ([build2#462](https://github.com/build2/build2/issues/462), 開)。Windows で Emscripten 向けのビルドが失敗する ([build2#577](https://github.com/build2/build2/issues/577), 開)。`build-msvc.bat` が MinGW の `install` を要求する ([build2#489](https://github.com/build2/build2/issues/489), 開)。
- FAQ は、システムのパッケージマネージャとの連携が「work well (unless you are on Windows)」と書く ([FAQ](https://build2.org/faq.xhtml))。

**今も残るか。** 残っている（確認済み）。#385・#130・#462 は開いている。0.18 から Windows 向けの公式バイナリパッケージが出ている ([0.18.0 release notes](https://build2.org/release/0.18.0.xhtml))。

## エラーメッセージが分かりにくい、落ちる

**何が痛いか。** 設定の誤りが、原因と離れた場所のエラーとして出ることがある。また、ビルドシステム自体が異常終了することがある。

**根拠。**

- サブプロジェクトが直下のディレクトリにないと、`subprojects` と `amalgamation` を明示する必要がある。これを忘れると「error: unable to import target libhello%lib{hello}」のような「very cryptic」なエラーになる ([build2#579](https://github.com/build2/build2/issues/579), 2026-10, 開)。
- 動的に抽出したヘッダが関わると、「error: multiple targets share path」が出る。しかも `bdep update` では出て `bdep test` では出ず、一貫しない ([build2#461](https://github.com/build2/build2/issues/461), 開)。
- `b` が「process b terminated abnormally: aborted」で落ち、追加情報が出ない例がある ([build2#446](https://github.com/build2/build2/issues/446) MinGW, 開; [build2#462](https://github.com/build2/build2/issues/462) MSVC, 開)。
- 保守者自身が、bpkg の計画の表示が予想外だという issue を立てている ([build2#471](https://github.com/build2/build2/issues/471), 開)。パイプラインの stderr が終了時の診断より後に出る問題も開いている ([build2#560](https://github.com/build2/build2/issues/560))。

**今も残るか。** 残っている（上の issue はいずれも開いている）。

## 依存のバージョンの制約が守られない場合がある

**何が痛いか。** 標準的でない構成（amalgamation の中でバージョンがそろっていないパッケージ）では、制約の範囲外のバージョンが選ばれる。エラーにはならない。

**根拠。** 「`build2` resolves versions incorrectly (essentially allowing versions outside of the constrained range)」。報告者は Windows と Linux の両方で再現している ([build2#457](https://github.com/build2/build2/issues/457), 2025-01, 開)。報告者自身が「admittedly non-default」な構成だと断っている。

**今も残るか。** 残っている（開）。標準の構成で起きるかは未確認。

## ロックファイルの状態が文書の間で食い違う

**何が痛いか。** 依存のバージョンを正確に固定して再現できるかが、文書からは判断できない。

**根拠。** 0.18 の入門ガイドは、`bdep sync` が実際のバージョンをロックファイルに記録すると書いたうえで、「The lockfile functionality is not yet implemented.」と書く ([Toolchain Introduction](https://build2.org/build2-toolchain/doc/build2-toolchain-intro.xhtml))。一方で `bdep-sync(1)`（bdep 0.18.0）は、同期が「updates the lockfile」と書いている ([bdep-sync](https://build2.org/bdep/doc/bdep-sync.xhtml))。FAQ と 0.18.0 のリリースノートにはロックファイルの記述がない。

**今も残るか。** 食い違いは残っている（確認済み）。実際にロックファイルが作られるかは、動かしていないので未確認である。

## IDE とエディタの連携が遅れていた

**何が痛いか。** IDE のプロジェクトは生成しない。clangd などが使う `compile_commands.json` は、要望から出荷まで約 6 年かかった。

**根拠。**

- FAQ は、build2 は「is not a meta-build system and will unlikely ever support IDE project generation」と書く ([FAQ](https://build2.org/faq.xhtml))。
- `compile_commands.json` を求める issue は 2020-08 に立った。staged バージョンで使えるようになったのが 2024-10 で、閉じられたのは 2025-09 である ([build2#96](https://github.com/build2/build2/issues/96))。リリースに入ったのは 0.18（2026-04）で、ソースの増減やオプションの変更に合わせて自動で更新される ([0.18.0 release notes](https://build2.org/release/0.18.0.xhtml)、[manual 14.7](https://build2.org/build2/doc/build2-build-system-manual.xhtml))。ただし、古い項目が消えるのは update のときだけで、それも更新したサブディレクトリの中に限られる（同節）。
- buildfile 向けの言語サーバーは、Visual Studio 向けのコミュニティ製拡張の中で作業中である ([build2-vs](https://www.github.com/build2/build2-vs))。VS Code 向けの buildfile 拡張は見つからなかった（未確認）。

**今も残るか。** 一部解決した。コンパイルデータベースは 0.18 で解決している。IDE プロジェクトの生成はしない方針のままである。

## C++20 モジュールは有効化が要り、「実験的」とされる

**何が痛いか。** モジュールはプロジェクトごとに明示的に有効にする必要がある。新規プロジェクトの雛形も、モジュールにはまだ対応していない。

**根拠。** マニュアル 16.3.2 は「Compiler support for C++ modules is still experimental, incomplete, and often buggy.」と書く。このため `cxx.features.modules = true` が必要で、`std` を import するだけでも有効化が要るという ([manual](https://build2.org/build2/doc/build2-build-system-manual.xhtml))。FAQ は GCC・Clang・MSVC で「Complete C++20 named modules, import std; support」と書いている ([FAQ](https://build2.org/faq.xhtml))。`bdep new` でモジュールのプロジェクトを作る要望は 2023 年から開いている ([build2#344](https://github.com/build2/build2/issues/344))。

**今も残るか。** 残っている（確認済み）。「実験的」とされているのは build2 ではなく、コンパイラの側である。

## fmt と lint が無く、道具が 3 つに分かれる

**何が痛いか。** `b`・`bpkg`・`bdep` は別のコマンドで、どれをいつ使うかを覚える必要がある。整形と静的解析は道具に含まれない。

**根拠。** 0.18 の入門ガイドとビルドシステムマニュアルには、clang-format と clang-tidy の記述がない（2026-12-20 に全文を検索した）。3 つのツールの分担は [Toolchain Introduction](https://build2.org/build2-toolchain/doc/build2-toolchain-intro.xhtml) が説明している。`b` という名前を変えたいという要望もある。FAQ は名前の変更を「maybe in version 2」としている ([build2#125](https://github.com/build2/build2/issues/125), [FAQ](https://build2.org/faq.xhtml))。分かれていることを利用者が不満として挙げた一次資料は見つからなかった（未確認）。

**今も残るか。** 残っている。

## 速度（既定の設定では Ninja よりやや遅い）

**何が痛いか。** 大きな痛みではない。ただし既定の設定では、フルビルドが Ninja より遅い。

**根拠。** 公式ブログが Xerces-C++ 3.3.0（299 翻訳単位）で比べている。既定の build2 は 3.808 s で、Ninja の 3.429 s より約 11% 遅い。プロジェクトを read-only にすると同等になり、さらにキャッシュの圧縮を切ると約 2% 速い ([Faster Than Ninja, 2026-08-05](https://build2.org/blog/faster-than-ninja.xhtml))。ただし、Ninja 側には CMake の生成時間 15.6 s が含まれていない。buildfile の読み込みは直列だとも書いている。変更が無いときのビルドは測っていない。

**今も残るか。** 既定の設定では残る。第三者による測定は未確認。

## 評価されている点

- **設計の評価は高い。** Roseman Labs は採用しなかったものの、「this system seems to be well-designed, more advanced than most other build systems, and to have a lot of potential」と書いた。また、C++20 モジュールに最も早く対応した 1 つだとも書いている ([Roseman Labs 2021](https://techblog.rosemanlabs.com/c++/build-systems/2021/02/22/c++-build-systems-our-transition-from-cmake-to-meson.html))。
- **モジュールの対応が進んでいる。** GCC・Clang・MSVC で named modules と `import std` に対応している ([FAQ](https://build2.org/faq.xhtml)、[blog 2021-02-16](https://build2.org/blog.xhtml))。
- **道具が一式そろっている。** 「It is nice to have all the tools needed for development neatly and well integrated with each other」【逸話】([build2#96](https://github.com/build2/build2/issues/96), 2020)。CI について「build2, which is incredible in this regard」【逸話・集約サイト経由】([saashub](https://www.saashub.com/build2))。
- **プラットフォームとコンパイラを問わず同じ操作で使える。** FAQ は「Uniform interface across platforms and compilers (including Windows)」を掲げる ([FAQ](https://build2.org/faq.xhtml))。
- **速度は詰められる。** 設定次第で Ninja と同等以上になる (上記ブログ)。0.18 では fetch キャッシュ、オフラインモード、間接的な依存の制約（`constrains`）が入った ([0.18.0 release notes](https://build2.org/release/0.18.0.xhtml))。

## まとめ

| テーマ | 痛みの種類 | 根拠の強さ | 今も残るか |
|---|---|---|---|
| 概念が多く最初から難しい | 学ぶことが多い | 強い（保守者と FAQ が認める） | 残る |
| 上流のビルドを包めず移植が要る | 書けない／手間 | 強い（公式ガイドが明言、656 パッケージ） | 残る |
| 文書が急ぐ人に届かない | 学ぶことが多い | 中（2021 年の 1 社と開いた issue） | 一部残る（現行バージョンでの評価は未確認） |
| 構成とディレクトリのモデル | 手間 | 中（逸話 1 件と開いた issue 4 件） | 残る |
| Windows が後回し | 手間 | 強い（保守者が明言、開いた issue） | 残る |
| エラーが分かりにくい／異常終了 | 手間 | 中（開いた issue 複数） | 残る |
| バージョンの制約が守られない場合 | 黙って間違える | 弱〜中（issue 1 件、標準でない構成） | 残る |
| ロックファイルの記述が食い違う | 黙って間違える（再現性を誤解しうる） | 中（文書 2 つで確認） | 残る（実際の挙動は未確認） |
| IDE 連携の遅れ | 書けない → 手間 | 強い（issue の経緯） | compiledb は解決、IDE 生成はしない |
| モジュールの有効化が要る | 手間 | 中（マニュアル） | 残る |
| fmt／lint が無く、道具が 3 つ | 手間／学ぶことが多い | 弱（利用者の不満としては未確認） | 残る |
| 既定で Ninja よりやや遅い | 遅い | 中（公式の自己測定のみ） | 既定では残る |
