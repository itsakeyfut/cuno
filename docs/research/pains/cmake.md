# CMake の不満と問題

C/C++ の開発者が CMake に対して挙げている技術的な不満と痛みを、出典つきで記録する。ここに書くのは痛みだけで、cuno がそれぞれにどう答えるかは別の文書で決める。

- 調査日: 2026-12-20。
- 調査バージョン: CMake 4.5.2（取得した公式文書のページの見出し）。
- 証拠の書き方は [README.md](README.md#証拠の書き方) のとおり。
- Reddit（r/cpp）は直接取得できなかった。Kitware の GitLab の issue も 403 で取得できなかった。そのため Kitware 側の声は CMake Discourse と公式文書で代えている。

## 依存の管理が CMake の外にあり、継ぎ目で痛む

ライブラリの取得・ビルド・リンクは CMake の言語の外の問題として残り、`find_package`・FetchContent・vcpkg・Conan のどれを使うかで書き方が変わる。証拠が最も厚いテーマである。

- ISO C++ 2024 調査で、「Managing libraries my application depends on」を大きな痛みとした回答は **45.43%** で、全項目の 1 位だった。「Managing CMake projects」は **30.38%**（小さな痛み 38.20%、回答 1,254）だった ([CppDevSurvey 2024](https://isocpp.org/files/papers/CppDevSurvey-2024-summary.pdf))。表は PDF のテキストを並べ直して読んだもので、加重平均（2.27・1.99）と照合して列の対応を確かめた。
- 2025 年の自由記述の要約（調査側が AI で作ったもの）は、最大の要望を「Standardized Package Management and Build System」とし、「unify CMake and Conan」を例に挙げる ([CppDevSurvey 2025](https://isocpp.org/files/papers/CppDevSurvey-2025-summary.pdf))。2026 年の要約も 1 位は同じで、問題を「CMake/vcpkg/Conan/Bazel fragmentation, and cross-platform setup」と書く ([CppDevSurvey 2026](https://isocpp.org/files/papers/CppDevSurvey-2026-summary.pdf))。2025 年と 2026 年の公開された要約には、2024 年のような痛みの百分率の表は無かった。
- JetBrains の State of C++ 2025 では、ライブラリの管理に最も多い答えは「System package manager」36%、「Library source code is part of my build」35% で、vcpkg は 11%、Conan は 6% だった ([JetBrains](https://lp.jetbrains.com/the-state-of-cpp-2025/))。CMake 用のパッケージ管理を使う人は少数である。
- FetchContent は「first to record, wins」で、最初に宣言した詳細が勝つ。公式文書は、すべての依存を `FetchContent_MakeAvailable()` の前に宣言するよう求めている。さもないと下位の依存が先に宣言して詳細を握る ([FetchContent](https://cmake.org/cmake/help/latest/module/FetchContent.html))。取得は configure の時に行われる。`FETCHCONTENT_FULLY_DISCONNECTED` で初回のネットワークを止めると、「can break projects, lead to misleading error messages」と同じ文書が書いている。`find_package` を先に試す `FIND_PACKAGE_ARGS` は 3.24 で加わった。
- 「Even CMake struggles to use other CMake projects.」（kornel, 2024-02-14, [Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021)）【逸話】。依存の名前の大文字小文字や接頭辞は「better read the sources」（viraptor, 同）【逸話】。
- Conan と CMake の継ぎ目（CMakeDeps・CMakeToolchain の使い分け）の痛みは [conan.md](conan.md#cmake-との継ぎ目で痛む) にある。

今も残るか: **残る**。CMake 4.5 にもパッケージの取得とバージョンの解決を一本にまとめる仕組みは無く、FetchContent の規則も上のとおり。

## 言語そのもの

すべてが文字列で、リストはセミコロン区切りの文字列である。関数は値を返せず、スコープと変数の出どころが追いにくい。

- 公式チュートリアルが、型は文字列とリストだけで、リストはセミコロン区切りの文字列だと説明している（検索結果の抜粋で確認。ページ本文は未取得、[Step 2](https://cmake.org/cmake/help/latest/guide/tutorial/CMake%20Language%20Fundamentals.html)）。
- LLVM の CMake Primer は「it is strongly advised that you avoid using semicolons in lists; it doesn’t go smoothly.」と書く。リストのリストは作れず、変数名のリストで代える。「Variables set inside conditional blocks persist after the `endif()`.」([LLVM CMake Primer](https://llvm.org/docs/CMakePrimer.html))
- Qt の wiki は、空の変数の初期化（`set(foo "")` と書き、`set(foo)` と書かない）、リストの中の角括弧、`if` での未定義変数の展開と引用符の有無を落とし穴として挙げる ([Qt wiki: CMake Language Pitfalls](https://wiki.qt.io/CMake_Language_Pitfalls))。
- 関数は値を返さない。呼び出し側の変数名を受け取り、`PARENT_SCOPE` で書き込む。David Chisnall は「This composes incredibly badly with variable scoping」と書き、anordal は「Essentially unreadable in terms of where a variable comes from」と書いた（2024-02-13, [Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021)）。保守者の Brad King は 2020-08-18 に「I don't think return values should be added at this time.」と答えている ([CMake Discourse](https://discourse.cmake.org/t/why-cmake-functions-cant-return-value/1710))。
- generator expression は生成時に評価されるため `message()` では中身を見られないと、公式文書が自ら書く。空白やセミコロンを含むときは引用しないと分割されて認識されなくなり、使えるプロパティも「many properties, but not all」である ([cmake-generator-expressions(7)](https://cmake.org/cmake/help/latest/manual/cmake-generator-expressions.7.html))。
- HN の 2018 年のスレッドでは、「the lack of a clear distinction between lists and strings」（DoofusOfDeath）、「one of the worse DSL syntax I've had to grapple with」（ur-whale）などが並ぶ ([HN 17897685](https://news.ycombinator.com/item?id=17897685))【逸話】。

今も残るか: **大部分は残る**。`return(PROPAGATE ...)` が 3.25 で加わり、呼び出し元へ変数を渡す書き方は 1 つ増えた ([return](https://cmake.org/cmake/help/latest/command/return.html))。値を返す関数は無い。CMake の言語のデバッガ（`--debugger`）がある ([cmake(1)](https://cmake.org/cmake/help/latest/manual/cmake.1.html))。追加されたバージョンは取得したページの記述からは確定できなかった（3.27 と読める記述はあるが未確認）。

## 黙って間違える

打ち間違いや古い値が、エラーにならずに別の意味で通る。

- 未定義の変数は空に展開される。「Dereferencing an unset variable results in an empty expansion.」([LLVM CMake Primer](https://llvm.org/docs/CMakePrimer.html))。「Happily expands a nonexisting variable to the empty string.」（anordal, [Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021)）、「reading from a nonsense variable never fails」（zeotroph, [HN 17897685](https://news.ycombinator.com/item?id=17897685)）。警告する `-Wuninitialized`（旧 `--warn-uninitialized`、4.4 で改名）はある ([cmake(1)](https://cmake.org/cmake/help/latest/manual/cmake.1.html))。それが既定で有効かは、取得した [cmake-diagnostics(7)](https://cmake.org/cmake/help/latest/manual/cmake-diagnostics.7.html) に書かれておらず**未確認**（同ページは「Most categories will warn by default.」とだけ書く）。
- `target_link_libraries` に渡した名前がターゲットでなければ、「treated as a command-line string fragment」としてリンカに渡る ([target_link_libraries](https://cmake.org/cmake/help/latest/command/target_link_libraries.html))。`::` を含む名前だけは、ターゲットが無いとエラーになる（CMP0028、4.0 で NEW が必須, [CMP0028](https://cmake.org/cmake/help/latest/policy/CMP0028.html)）。`::` の無いターゲット名の打ち間違いは、リンクエラーになるまで気づかれないと読める（文書は明言していない）。anordal は「using a dependency before it is defined silently turns it into a mere linker flag」と書いた（[Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021)）。
- `file(GLOB)` は configure の時にしか評価されない。公式文書が「We do not recommend using GLOB to collect a list of source files from your source tree.」と書き、ソースを足しても再生成の契機が無いと説明する。`CONFIGURE_DEPENDS` は「may not work reliably on all generators」で、毎回の確認にも費用がかかる ([file](https://cmake.org/cmake/help/latest/command/file.html))。グロブを使うと、新しいファイルが黙ってビルドから漏れる。
- `set(... CACHE ...)` は既存のキャッシュを上書きしない（「this does not overwrite existing cache entries by default」, [set](https://cmake.org/cmake/help/latest/command/set.html)）。既定値を変えても、既存のビルドディレクトリでは古い値が残る（この帰結は文書からの推論）。「Whenever you change a default, everyone gets to delete their build directory.」（anordal, [Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021)）。

今も残るか: **残る**（CMake 4.5.2 の文書で確認）。`::` つきの名前だけは 4.0 からエラーが必須になった。

## configure と build の分離、キャッシュの扱い

CMake は build system の生成器で、configure・generate・build の段階があり、ビルドディレクトリに状態（`CMakeCache.txt`）が残る。

- 最初の実行の後はジェネレータを変えられず、「the build directory must be deleted and the build must be started from scratch」と公式ガイドが書く ([User Interaction Guide](https://cmake.org/cmake/help/latest/guide/user-interaction/index.html))。
- キャッシュを消して作り直す `--fresh` は 3.24 で加わった ([cmake(1)](https://cmake.org/cmake/help/latest/manual/cmake.1.html))。Kitware の Ben Boeckel は、これが速くするためのものではないと答えている（「No, it's not expected to make things faster.」, 2023-10-31, [CMake Discourse](https://discourse.cmake.org/t/looking-for-help-improving-cmake-configure-time/9313)）。
- Chisnall は、configure と generate を分ける段階が「precludes most forms of dynamic dependency generation」と書いた（[Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021)）。
- Effective Modern CMake は「CMake is a build system generator, not a build system.」と書き、GLOB が configure の時にしか評価されない理由をこれで説明する ([gist](https://gist.github.com/mbinna/c61dbb39bca0e4fb7d1f73b0d66a4fd1))。
- Visual Studio の文書は、うまく動かないときの手順の 1 つ目に「Delete the cache and reconfigure the project」を挙げる ([Microsoft Learn](https://learn.microsoft.com/en-us/cpp/build/cmake-presets-vs))。

今も残るか: **残る**。段階の分離は CMake の設計そのものである。

## 文書は参照であって指南ではない

各コマンドの参照は揃っているが、どう組み立てるべきかの指南が無い、という不満である。

- 2018 年の HN では「the official documentation is complete and current but provides no guidance」（ahartmetz）、「All of the tutorials i've seen are just cookbooks with no explanation of how anything works」（twic）など ([HN 17897685](https://news.ycombinator.com/item?id=17897685))【逸話】。
- Lobsters では「There's lots of variables that are a part of semi-public API, but are never documented.」（viraptor, 2024-02-13, [Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021))【逸話】。
- r/cpp では、公式の文書は「a reference not a tutorial」だと批判されている【逸話】([r/cpp](https://red.ks32.dev/r/cpp/comments/1jmbekf/comment/mkblzew))。Kitware の issue 25498 も同じ問題を扱う（[Kitware issue 25498](https://gitlab.kitware.com/cmake/cmake/-/issues/25498)。2026-12-20 は 403 で取得できず、中身は未確認）。
- 『Modern CMake』は公式の文書を「Really amazing documentation」と評しつつ、「It just doesn’t have a great “best practices tutorial”」と書き、Kitware 自身のチュートリアル一覧にも「horrible examples」があるとする ([Modern CMake](https://cliutils.gitlab.io/modern-cmake/))。
- SciPy と Roseman Labs の移行記は、下の「[CMake から移る道が細い](#cmake-から移る道が細い)」にある。

今も残るか: **一部対処されたが、効果は未確認**。CMake 4.5.2 の公式チュートリアルは 11 段階で、言語の基本・キャッシュ変数・依存の探し方・CTest まで扱う ([Tutorial](https://cmake.org/cmake/help/latest/guide/tutorial/index.html))。いつ今の形に書き直されたか、不満が減ったかは未確認。

## 同じことを書く方法が多く、古い書き方が残る

ディレクトリ単位の古い書き方（`include_directories`・`add_definitions`・`CMAKE_CXX_FLAGS`）と、ターゲット単位の「Modern CMake」が共存し、ネット上の例の多くは古い。

- Effective Modern CMake は、ディレクトリ単位のコマンドは依存を隠すとして避け、「Better operate on the targets directly.」と勧める ([gist](https://gist.github.com/mbinna/c61dbb39bca0e4fb7d1f73b0d66a4fd1))。
- 『Modern CMake』は「the poor examples and best practices that you’ll find proliferating the web」を正すことを目的に掲げる ([Modern CMake](https://cliutils.gitlab.io/modern-cmake/))。
- 「an overly complicated language that seems to have multiple, reasonable ways to do the same thing」（DoofusOfDeath, [HN 17897685](https://news.ycombinator.com/item?id=17897685))【逸話】。
- 互換性の切り捨てが既存のプロジェクトを壊す。CMake 4.0 は 3.5 より古いバージョンとの互換を外し、古い `cmake_minimum_required` はエラーになった ([4.0 release notes](https://cmake.org/cmake/help/latest/release/4.0.html))。Fedora は「776/2359 packages that dependent on `cmake`」が影響を受けると数えた ([Fedora Changes/CMake4.0](https://www.fedoraproject.org/wiki/Changes/CMake4.0))。OpenWrt では 2025-11-09 に、CMake の更新が「has broken about 100 packages」と報告された ([OpenWrt forum](https://forum.openwrt.org/t/cmake-4-1-2-broke-100-packages-due-to-old-stuff-in-upstream-cmakelists-txt/242811))。回避用の `CMAKE_POLICY_VERSION_MINIMUM` について Fedora は「not 'generally' recommended because it is not upstream friendly」と書く。

今も残るか: **残る**。古いコマンドは文書に残っており、4.0 の切り捨ては 4.x の間も続く問題である。

## configure が遅い

configure は主に `try_compile` によるシステムの調査で時間を使い、CMakeLists.txt を変えるたびに払う。

- ParaView の利用者は 2024-07-22 に「It costs me 30s every time I modify any of CMakeLists files.」と書き、Kitware の Ben Boeckel は初回の configure が約 2 分だと答え、`try_compile` を疑った ([ParaView Discourse](https://discourse.paraview.org/t/how-to-reduce-paraview-cmake-configure-time/15100))。
- 2023-10-30 の報告では、約 10 秒の configure のうち約 4 秒が `find_package(MPI)` の Fortran の調査だった ([CMake Discourse](https://discourse.cmake.org/t/looking-for-help-improving-cmake-configure-time/9313))。
- 「cmake is single threaded and slow」という HN のコメントが検索結果の抜粋にある。元のスレッドは未取得で【逸話】・未確認。

今も残るか: **未確認**。プロファイルの出力（`--profiling-output`、3.18 で追加, [cmake(1)](https://cmake.org/cmake/help/latest/manual/cmake.1.html)）はあるが、configure 自体が速くなったという記録は見つからなかった。

## Windows で Ninja を使うと環境を自分で整える

Visual Studio ジェネレータ以外（Ninja、Makefile）で MSVC を使うと、`vcvarsall.bat` で環境を整えてから CMake を呼ぶ必要がある。

- Microsoft の文書は「It's up to the user to configure the environment before CMake is invoked」と書き、Ninja と MSVC では `vcvarsall.bat` を先に呼ぶよう求める ([Microsoft Learn](https://learn.microsoft.com/en-us/cpp/build/cmake-presets-vs))。CMake の公式ガイドも「it is necessary to use the correct build environment to ensure that build tools are available」と書く ([User Interaction Guide](https://cmake.org/cmake/help/latest/guide/user-interaction/index.html))。
- x86 を指す名前が、Visual Studio ジェネレータでは `Win32`、Ninja などでは `x86` と分かれている（同 Microsoft Learn）。

今も残るか: **残る**（2026-05-14 更新の Microsoft Learn で確認）。利用者の不満としての出典は今回集められなかった（未確認）。

## ツール連携がジェネレータで欠ける

compile_commands.json や clang-tidy の連携は一部のジェネレータにしか無く、整形は組み込まれていない。

- `CMAKE_EXPORT_COMPILE_COMMANDS` は「implemented only by Makefile Generators and Ninja Generators. It is ignored on other generators.」([CMAKE_EXPORT_COMPILE_COMMANDS](https://cmake.org/cmake/help/latest/variable/CMAKE_EXPORT_COMPILE_COMMANDS.html))。Visual Studio ジェネレータでは clangd などのための compile_commands.json が出ない。
- `<LANG>_CLANG_TIDY`（3.6 で追加）も Makefile と Ninja のジェネレータでだけコンパイラと一緒に走る ([LANG_CLANG_TIDY](https://cmake.org/cmake/help/latest/prop_tgt/LANG_CLANG_TIDY.html))。
- clang-format を走らせる組み込みの仕組みは見つからなかった（未確認。文書の全体は検索していない）。
- テストは CTest という別のコマンドで走らせる。Visual Studio 2019 では Test Explorer が CMakePresets.json と連携しない ([Microsoft Learn](https://learn.microsoft.com/en-us/cpp/build/cmake-presets-vs))。CTest への利用者の不満の出典は集められなかった（未確認）。

今も残るか: **残る**（CMake 4.5.2 の文書で確認）。

## プリセットが複雑で、IDE ごとに読み方が違う

CMakePresets.json は configure・build・test のプリセットを JSON で書き、`inherits` で継承する。

- スキーマは 4.5 でバージョン 13 になった。共有する `CMakePresets.json` と、「should NOT be checked in」の `CMakeUserPresets.json` の 2 つのファイルがある ([cmake-presets(7)](https://cmake.org/cmake/help/latest/manual/cmake-presets.7.html))。
- Visual Studio は「reads and evaluates `CMakePresets.json` and `CMakeUserPresets.json` itself」で、`cmake --preset` を呼ばない。対応するスキーマのバージョンも Visual Studio のバージョンで決まる（16.10 で 2・3、17.5 で 5 まで）。古い `CMakeSettings.json` とは同時に読まず、連携は既定で無効で、ファイルが不正だと既定の動作に戻り、既定のプリセットだけを表示する ([Microsoft Learn](https://learn.microsoft.com/en-us/cpp/build/cmake-presets-vs))。
- 利用者がプリセットを複雑だと訴える出典は今回集められなかった（未確認）。ここにあるのは文書から読める複雑さだけである。

今も残るか: **残る**（文書で確認）。

## C++20 モジュールの対応に制限がある

- 対応するジェネレータは Ninja（1.11 以上）と Visual Studio 2022・2026 だけで、Makefile は挙がっていない。`import std` は Ninja だけ。全ジェネレータで「Header units are not supported.」。Visual Studio ジェネレータでは「Exporting or installing BMI or module information is not supported.」([cmake-cxxmodules(7)](https://cmake.org/cmake/help/latest/manual/cmake-cxxmodules.7.html))。
- 2026 年の ISO C++ 調査の要約は「modules support remain painful, slow, and inconsistently supported」と書くが、これは CMake に限った話ではない ([CppDevSurvey 2026](https://isocpp.org/files/papers/CppDevSurvey-2026-summary.pdf))。

今も残るか: **残る**（CMake 4.5.2 の文書で確認）。clang-cl は 4.4 から対応に加わった。

## CMake から移る道が細い

2026-11 の調査で集めたもの。

**CMake に残る理由は、依存が CMake の config パッケージを出していて、`find_package` がたいてい動くことにある。** 「Cargo-like build tool for C/C++」の Show HN では、新しいツールは CMake でビルドされるプロジェクトを依存として使えなければならない、CMake が吸収しているコンパイラの癖を作り直す必要がある、pkg-config と CPS に対応してほしい、という意見が出た【逸話の集まり】([HN 47705413 mirror](https://hn.nuxt.dev/item/47705413))。CMake を離れた側の理由は、脆さと、使いこなせている実感がないことだった。Roseman Labs は Modern CMake で書き直しても脆く、「never felt they had mastered CMake」と書いた ([Roseman Labs](https://techblog.rosemanlabs.com/c++/build-systems/2021/02/22/c++-build-systems-our-transition-from-cmake-to-meson.html))。SciPy は Meson を選んだ理由の 1 つに「great documentation (unlike CMake)」を挙げた ([Quansight Labs](https://labs.quansight.org/blog/moving-scipy-to-meson))。反例として、Snes9x は Meson から CMake に戻っている ([keasigmadelta](https://keasigmadelta.com/?p=8890))。移行を妨げるものを量で調べた調査は見つからなかった。

**CMake の書き方を自分の書き方に対応づける公式の表を、どのツールも持っていない。** あるのは 3 つの形だけである。

- CMake を使う側に回る相互運用: Meson の `cmake.subproject()` と `dependency(..., method: 'cmake')` ([CMake module](https://mesonbuild.com/CMake-module.html)、[Dependencies](https://mesonbuild.com/Dependencies.html))、xmake の `add_requires("cmake::ZLIB", ...)` ([using system packages](https://xmake.io/guide/package-management/using-system-packages.html))、Bazel の rules_foreign_cc ([cmake docs](https://bazel-contrib.github.io/rules_foreign_cc/cmake.html))。
- 骨組みの自動変換: Meson の `cmake2meson.py` は「data models differ greatly」として骨組みしか作らないと明言している ([Build system converters](https://mesonbuild.com/Build-system-converters.html))。Bazel 向けには第三者の rebaze がある。
- 手作業の移植ガイド: build2 の Packaging Guide。Bazel の公式の移行ページは Maven と Xcode しか扱っていない ([bazel.build/migrate](https://bazel.build/migrate))。

変換器が自ら「変換できない」と挙げているのは、条件分岐・ループ・関数とマクロ・キャッシュ変数・親のスコープの変数・ディレクトリをまたぐターゲットの変更・評価なしの `find_package` である ([rebaze CMake tutorial](https://albertocavalcante.github.io/rebaze/tutorials/cmake))。rebaze は CMakeLists を静的に解析する代わりに CMake File API の codemodel を読む道も用意しているが、pthread や m のようなシステムのライブラリを黙って無視する ([dependency mappings](https://albertocavalcante.github.io/rebaze/guides/dependency-mappings))。Meson の CMake の取り込みは、generator expression を「ignores most of them」としている ([Meson cmake/generator.py](https://qemu.googlesource.com/meson/+/refs/heads/1.1/mesonbuild/cmake/generator.py))。どの資料も明示的に対応づけていない概念は、PUBLIC・PRIVATE・INTERFACE の伝播（CMake の定義は [target_link_libraries](https://cmake.org/cmake/help/v4.0/command/target_link_libraries.html)）、generator expression、`option()` とキャッシュ変数、presets、install と export、`add_custom_command` である。これは読んだページになかったことからの推論で、全ページは確かめていない。

## 評価されている点

CMake に代わるものは、少なくとも次を満たす必要がある。

- **事実上の標準。** ISO C++ 2024 調査でビルドツールの利用は CMake が **83.24%**（回答 1,253, [CppDevSurvey 2024](https://isocpp.org/files/papers/CppDevSurvey-2024-summary.pdf)）。JetBrains の State of C++ 2025 でも CMake が 59% で 1 位、Visual Studio のプロジェクト 34%、Makefile 27%、Ninja 15% ([JetBrains](https://lp.jetbrains.com/the-state-of-cpp-2025/))。
- **IDE の対応。** Visual Studio は CMakePresets.json から configure・build・CTest を動かし、既定のプリセットは Ninja を使う。Windows・WSL・リモートの Linux を同じプリセットで扱う ([Microsoft Learn](https://learn.microsoft.com/en-us/cpp/build/cmake-presets-vs))。「Most IDEs seem to prefer cmake」（zeotroph, [HN 17897685](https://news.ycombinator.com/item?id=17897685)）【逸話】。
- **多プラットフォーム。** 「it makes managing multi-platform projects pretty straightforward」（tom_）、「a single file makes my project compile in several versions of Linux and Windows」（Shorel）（[HN 17897685](https://news.ycombinator.com/item?id=17897685)）【逸話】。
- **ほかより悪くない。** 「why everything else sucks more」の方が良い問いだという反論がある（xguerin, [Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021)）【逸話】。依存先の多くが CMake の config パッケージを出しているため移れない、という移行者の事情は、上の「[CMake から移る道が細い](#cmake-から移る道が細い)」にある。
- **コマンドの参照文書は網羅的。** 『Modern CMake』は「Really amazing documentation」と評する ([Modern CMake](https://cliutils.gitlab.io/modern-cmake/))。

## まとめ

| テーマ | 痛みの種類 | 根拠の強さ | 今も残るか |
|---|---|---|---|
| 依存の管理が CMake の外 | 手間 | 強い（調査 2024〜2026、公式文書） | 残る |
| 言語そのもの | 学ぶことが多い | 強い（公式文書・LLVM・Qt・保守者の発言） | 大部分は残る（3.25 で `return(PROPAGATE)`） |
| 黙って間違える | 黙って間違える | 強い（公式文書が仕様として書く） | 残る（`::` つきの名前は 4.0 でエラー） |
| configure と build の分離、キャッシュ | 手間 | 中（公式文書・保守者の発言） | 残る（3.24 で `--fresh`） |
| 文書は参照で指南ではない | 学ぶことが多い | 中（逸話が多い） | 一部対処、効果は未確認 |
| 書き方が多く古い書き方が残る | 学ぶことが多い | 中（4.0 の破壊は Fedora の数で強い） | 残る |
| configure が遅い | 遅い | 中（Kitware の回答つきの報告） | 未確認 |
| Windows で環境を整える | 手間 | 中（Microsoft の文書。不満の声は未確認） | 残る |
| ツール連携がジェネレータで欠ける | 書けない | 中（公式文書） | 残る |
| プリセットの複雑さ | 学ぶことが多い | 弱い（文書のみ） | 残る |
| C++20 モジュールの制限 | 書けない | 中（公式文書） | 残る |
| CMake から移る道が細い | 手間 | 中（移行記と変換器の文書、逸話の集まり） | 残る |
