# cabin を調べ、cuno の立ち位置を確かめる

cabin（[cabinpkg/cabin](https://github.com/cabinpkg/cabin)、旧 Poac）は、cuno と同じく「Cargo に倣った C/C++ のビルド・パッケージ管理」を掲げるツールである。cabin が何を目指し、どう実装しているかを、そのドキュメントとコードで確かめ、cuno がどうするか、何を参考にするかをまとめる。

- 調べた版: cabin `3a2b2fe59193`（2026-11-27）、ports `5c3d60f7a076`（2026-11-27）。以下のファイルへのリンクはこの版のもの。読んだのはドキュメントとコードだけで、cabin を動かしてはいない。
- 証拠の書き方は [build-tool-complaints.md](build-tool-complaints.md) と同じ。ドキュメントかコードで確かめたものは事実として書き、確かめられなかったものは「未確認」と書く。

## どういう競合か

| 項目 | 内容 |
|---|---|
| 始まり | 2018 年。2018 年度の未踏 IT 人材発掘・育成事業で始まった（README） |
| 実装 | Rust |
| 規模 | ★1,521、貢献者 30 人、最新は 0.18.0（2026-11-02）。0.14〜0.18 を 2026 年に出している |
| ライセンス | Apache-2.0（本体、ports とも） |
| 状態 | 1.0 前。ホストするレジストリ（`registry.cabinpkg.com`）は限定公開のアルファで、匿名の要求は拒む（[remote-registry.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/remote-registry.md)） |

自らを「an opinionated build and package manager for conventional C/C++ projects」と呼び、「best suited for projects that want a simple, explicit, package-oriented workflow rather than a fully programmable build system」と書く（README）。位置づけは「*Cargo-inspired*, not *Cargo-compatible*」で、比べる相手は Cargo だけである（[index.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/index.md)）。CMake・vcpkg・Conan に対する位置づけは書いていない（vcpkg・Conan とは連携しない、とだけある。[system-dependencies.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/system-dependencies.md)）。

cuno との重なりは大きい。TOML のマニフェスト、`new` / `init` / `build` / `run` / `test` / `fmt` / clang-tidy、ロックファイル、パス依存、features、ワークスペース、プロファイル。同じ利用者を取り合う、正面からの競合である。

## cabin は何を目指し、何を解決するか

cabin が解決しようとしているのは、**C/C++ のプロジェクトを、宣言で整った、再現性の高いパッケージとして扱えるようにすること**である。そのために、次の選択を一貫して取っている。

- **すべてを明示させる。** ターゲットごとに `type`・`sources`・`include-dirs`・`deps` を書く。言語の版にも既定値がなく、「There is no built-in default」（[manifest.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/manifest.md)）。何がどうビルドされるかが、常にマニフェストに書いてある。
- **既存のライブラリは、宣言に書き直す。** 「foundation ports」は、`cabin.toml` を持たない既存ライブラリを cabin のパッケージに作り直したもの（[foundation-ports.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/foundation-ports.md)）。上流の tarball を URL と SHA-256 で固定し、ソースの一覧を `cabin.toml` に書き直す。CMake などの上流のビルドは呼ばない。
- **公開物は、検証したものと同じ手順で組み立てる。** port の取り込みは「Every step is declarative: no commands run」で、レジストリの検証も同じ宣言の手順を再生する（[manifest.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/manifest.md)）。
- **ビルドの実行は Ninja に任せる。** `build.ninja` と `compile_commands.json` を作り、Ninja（1.10 以上）を呼ぶ（[installation.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/installation.md)、`crates/cabin-ninja`）。
- **外のコードは、OS の機能で閉じ込めて動かす。** ビルドスクリプトは「confined, and only confined」で、閉じ込められない環境ではビルドを止める（[build-scripts.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/build-scripts.md)）。

## cabin の良いところ

### 安全性の作り込み

ビルドスクリプト（パッケージ直下の `build.c` / `build.cpp`）の閉じ込めは、3 つの OS それぞれで作り込まれている（`crates/cabin-sandbox`）。

- 共通: 環境変数を消してから必要なものだけ渡す。書き込めるのは実行ごとに作り直す出力・結果・HOME・一時ディレクトリだけ。ネットワークなし。終わったら子孫のプロセスをすべて止める。閉じ込められなければ「never starts the program unconfined」。
- Linux: Landlock（ABI 3、Linux 6.2 以上を必須）と、手書きの seccomp。
- macOS: `sandbox-exec` のプロファイル。
- Windows: 能力を持たない AppContainer をジョブオブジェクトに入れる。書き込みの許可は、コンテナの SID への一時的な ACE で与える。
- 自ら書いた限界も具体的である。Windows では、すべての AppContainer に開かれた場所（システムや Program Files）は読める、大きな SDK ディレクトリでは ACL の変更が遅い、cabin が強制終了されると ACE とコンテナが残る、ループバックの通信は落ちて待たされる、など（[build-scripts.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/build-scripts.md)）。

一方で、依存のビルドスクリプトは許可なしに走る。「registry package's script runs the first time you build what depends on it, without asking」とあり、利用者には「Read a build script before you build a package you do not trust」と勧める（同上）。閉じ込めを前提に、許可を求めない設計である。

スクリプトを再び走らせるかは、cabin の版、ツールチェーン、環境変数、スクリプトとツールのハッシュなどを入れた SHA-256 のキーで決める。`rerun-if-changed` があればその内容で、なければパッケージのファイルの大きさと時刻で判定する。

### 宣言に書き直す道の作り込み

- ports は 932 の版がある（ports リポジトリの `cabin.toml` の数）。zlib、libpng、freetype、harfbuzz、openssl、zstd、glslang、abseil、googletest、fmt、boost の各部品など。
- 書き直しを支える宣言が揃っている。上流の固定（URL・SHA-256・展開時に落とす先頭のディレクトリ）、上流にある生成済みファイルのコピー（libpng の `pnglibconf.h.prebuilt`）、ずれを許さないパッチ（`-p1` 固定、fuzz なし）、`cfg(...)` によるプラットフォームごとのソースの切り替え（freetype）。
- 生成が要るヘッダ（`config.h`）は、上流の生成済みファイルのコピーか、パッチで足すかのどちらかで済ませ、ビルドスクリプトは最後の手段にしている（ビルドスクリプトを持つ port は openssl・boost-python・boost-mpi の 3 つ）。

### パッケージの仕組み

- 名前は必ず `<scope>/<name>` で、scope は GitHub のログイン名（[package-index.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/package-index.md)）。
- インデックスはパッケージごとの JSON で、ローカル（`--index-path`）か、疎な HTTP（`--index-url`）。
- 版の解決は PubGrub で、グラフ全体で 1 つの名前に 1 つの版。
- features は Cargo と同じく足し合わせる方式（「public, additive, named-boolean capabilities」、`dep:x`、`x/feat`。[features.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/features.md)）。
- `cabin vendor` は、ロックファイルで固定した版を `vendor/` にファイルのレジストリとして置き、`--offline --index-path ./vendor` で使う。

### ツールチェーンの細部

- MSVC は `find_msvc_tools` クレートで、レジストリと COM から見つける。vcvars も vswhere も走らせない（`crates/cabin-toolchain/src/msvc.rs`）。
- `VSLANG=1033` で `/showIncludes` の出力を英語に固定し、Ninja の `deps = msvc` で読む（同上）。
- MSVC のデバッグ情報は `/Z7`。並列のコンパイルが 1 つの PDB を取り合わないため（`crates/cabin-driver/src/lower.rs`）。

### ワークスペースとコマンド

- ワークスペースの継承は、項目ごとに `{ workspace = true }` と書いたものだけ（「a member that does not opt in inherits nothing」。[workspaces.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/workspaces.md)）。上の階層で見つけたルートは、持ち主が同じで、リンクでなく、誰でも書けるものでないときだけ信用する。
- `cabin test` の `--junit`・`--test-timeout`・`--test-jobs`（[testing.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/testing.md)）、`explain`、`metadata`、`tree`、`install`、補完と man ページの生成（`compgen` / `mangen`）。

## cuno と何が違うか

| 観点 | cabin | cuno |
|---|---|---|
| 既存のライブラリ | ソースの一覧に書き直す（ports）。上流のビルドは呼ばない。SDL・SDL3・FFmpeg の port はない | レシピに従い、ライブラリ自身のビルド（CMake など）を裏で呼ぶ（[dependencies.md](../ja/specs/dependencies.md)）。M7 の完了条件は `cuno add sdl3` |
| 書き直しの忠実さ | freetype の port は「`-fvisibility=hidden` is not reproduced」と書く。書き直しは元のビルドと差を生みうる | 上流のビルドを使うので、上流と同じものになる（ただし下の「弱いところ」） |
| 始め方 | ターゲット・ソース・言語の版を明示する | `src/` を拾い、既定値で動く。`cuno new` の直後は 1 行も書かない |
| Windows | MSVC が既定。他の GCC/Clang 系は best-effort。`/MD`・`/MT` は指定しない。CP932 の扱いはない | MSVC・clang・clang-cl・GCC を平等に扱う。CP932、ASCII でないパス、パスの長さの検査まで扱う |
| ビルドの実行 | Ninja（別に入れる） | 自前のエンジン。単一バイナリで完結（[build.md](../ja/specs/build.md)） |
| 整形・静的解析の設定 | `.clang-format` と `.clang-tidy` をリポジトリに置く。cabin は生成しない | `Cuno.toml` の `[fmt]`・`[lint]` から生成する |
| テスト | 実行ファイルの終了コードだけで判定する。テストを数えない | 同梱のフレームワークで、テストごとに見つけて結果を出す |
| ライブラリの種類 | 静的とヘッダだけ（[targets.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/targets.md)） | 静的と共有（DLL と `<NAME>_API`） |
| 依存 | レジストリ（scope 付き）とパス。Git は非対応 | Git・URL・パス。レジストリはレシピのインデックスとして M7 |
| 拡張 | C/C++ のビルドスクリプト（閉じ込めて実行） | カスタムルール（宣言）と Lua のビルドスクリプト |
| 依存のスクリプト | 許可なしに走る（閉じ込めが前提） | `allow-build` で許したものだけ |
| ライセンス | メタデータとして持つだけで、判断しない | 表示し、LGPL の静的リンクなどを警告する（M7） |
| 対応 OS | Linux・macOS・Windows | Windows（Linux・macOS は M8） |

## cuno の弱いところ（正直に）

- **既存のビルドを呼ぶ道は難しい。** コンパイラやランタイム（`/MD` / `/MT`）をライブラリ側にそろえさせること、CMake の設定への翻訳、再現性。vcpkg・Conan が苦しんでいる場所と同じで、cabin が宣言に書き直す道を選んだのもこの難しさを避けるためと読める。M7 が 4 つのコンパイラで SDL3 を正しく（ランタイムやフラグを黙ってずらさずに）ビルドできるかに、cuno の差別化がかかっている。
- **速さはこれから示す。** cabin は Ninja という実績のある土台に乗っている。cuno は自前の実行なので、ビルド時間（ISO C++ 2024 調査で痛みの 2 位、42.86%）は M9 の高速化で示す必要がある。
- **対応 OS が狭い。** M8 まで Windows だけで、今の市場は cabin の方が広い。
- **パッケージの数と仕組みは cabin が先行している。** 932 の port、PubGrub の解決、scope 付きの名前、疎なインデックス。

## cuno はどうするか

需要の中心は、依存の管理（45.43%）とビルド時間（42.86%）と CMake の管理（30.38%）で、ビルドツールは CMake が 83.24% を占める（[build-tool-complaints.md](build-tool-complaints.md) が引く CppDevSurvey 2024）。世の中のライブラリはほぼ CMake で書かれていて、新しいマニフェストに乗り換えるのをエコシステムに求める道は、そこに届きにくい。cuno は次の線を保つ。

- **既存の C/C++ の世界を、そのまま受け止める。** ライブラリは、そのライブラリ自身のビルドで取り込む。既存のプロジェクトは、構成を変えずに `Cuno.toml` を書くだけで移れる（[concept.md](../ja/concept.md) 原則 3）。
- **新しいプロジェクトには、強い既定を。** 何も書かなければ、整った構成、整形、静的解析、テストが効いている。従わせるかはチームが選ぶ（同上）。
- **1 つのファイル、1 つのバイナリ。** 設定は `Cuno.toml` に集め、整形・静的解析の設定も生成する。Ninja を要しない。
- **Windows の全コンパイラを平等に。** ゲーム開発の実務を先に固める。

## cuno が cabin から参考にし、取り入れるもの

| cuno の作業 | 参考にするもの |
|---|---|
| Lua のビルドスクリプト（[#489](https://github.com/itsakeyfut/cuno/issues/489)） | 閉じ込めの設計（環境変数を消す、書き込み先を実行ごとの専用ディレクトリに限る、Windows は AppContainer とジョブオブジェクト）と、自ら書いた Windows での限界。再実行の判定（`rerun-if-changed` とキー）。cuno は `allow-build` の許可と閉じ込めを併用できる |
| レシピ（[#490](https://github.com/itsakeyfut/cuno/issues/490)） | 宣言に書き直す道との併用。上流の固定、生成済みファイルのコピー、ずれを許さないパッチ、プラットフォームごとのソースの宣言。小さいライブラリは宣言で、CMake で重いものは上流のビルドで、という使い分けを設計で比べる。cabin の ports（Apache-2.0）の宣言を材料として読めるかも確かめる |
| レシピのインデックス（[#491](https://github.com/itsakeyfut/cuno/issues/491)） | パッケージごとの JSON、疎な HTTP、scope 付きの名前、PubGrub による解決、版を変えずに作り直したものの区別（revision） |
| features（[#492](https://github.com/itsakeyfut/cuno/issues/492)） | 足し合わせる方式、`dep:x`、`x/feat` |
| vendor（[#493](https://github.com/itsakeyfut/cuno/issues/493)） | `vendor/` をファイルのレジストリとして置き、オフラインで使う方式 |
| 設定の共有・ワークスペース（[#497](https://github.com/itsakeyfut/cuno/issues/497)、M9） | 項目ごとに選んで継承する方式と、上の階層のルートを信用する前の確かめ方 |
| ツールチェーン | vcvars を走らせずに MSVC を見つける方式（レジストリと COM）、並列のコンパイルで PDB を取り合わない `/Z7`、`VSLANG=1033`。cuno の今のやり方と比べる |
| コマンド（M9・M10） | `explain`、`metadata`、`test --junit` / `--test-timeout`、補完と man ページの生成 |

逆に、取り入れないものは次のとおり。

- **依存のスクリプトを許可なしに走らせること。** cuno は、閉じ込めを入れても `allow-build` の許可を残す。閉じ込めの限界（cabin が自ら書いたもの）を、利用者の明示の許可で補う。
- **言語の版やソースをすべて明示させること。** cuno は既定値で動くことを選んでいる（原則 3）。
- **Ninja を前提にすること。** 単一バイナリで完結する（原則 7）。Ninja はバックエンドとして足す余地を残している（[roadmap.md](../ja/roadmap.md)「将来の検討事項」）。
