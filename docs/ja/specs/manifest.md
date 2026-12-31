# 設定ファイル

利用者が書く設定ファイルと、その各項目を決める。項目ごとの既定値と取りうる値、設定を重ねる順番、プロジェクトに置かれた設定をどこまで信用するかもここで決める。

## ファイル構成

| ファイル | 役割 | cargo での対応 |
|---|---|---|
| `Cuno.toml` | プロジェクト設定。言語・規格・コンパイラ・テストフレームワーク・依存などを記述 | `Cargo.toml` |
| `.cuno/config.toml` | マシン固有の設定（コンパイラのパス、出力先など） | `.cargo/config.toml` |

利用者が書く設定ファイルはこの 2 つに限る（[仕様の概要](overview.md) のアンチゴール参照）。ただし次は例外とする。

- ユーザー単位の `<管理ディレクトリ>/config.toml`（既定は `~/.cuno/config.toml`）: `.cuno/config.toml` と同じ形式で、そのマシンの全プロジェクトに効く（下記「2 階層の設定」）。
- ビルドスクリプト（Lua。未実装）: 宣言的な設定で書けない処理のための逃げ道。必要な場合だけ置く（[ビルドの仕様](build.md)）。
- `Cuno.lock`: cuno が生成するファイルで、利用者は書かない（[依存ライブラリの仕様](dependencies.md)）。

プロジェクトの設定ファイルの名前は `Cuno.toml`（先頭が大文字）。

大文字と小文字を区別するファイルシステムで、`Cuno.toml` がなく、大文字と小文字だけが違う名前のファイル（`cuno.toml`、`CUNO.TOML` など）があるディレクトリに出会うと、プロジェクトを探すのをそこで止めてエラーにする（終了コード 3）。メッセージは実際のファイル名を示す。

```text
error: found <ファイル> in <ディレクトリ>; the manifest is named Cuno.toml
help: rename it to Cuno.toml
```

- ディレクトリの中身を一覧できないときは、`Cuno.toml` を開けるかどうかで判断する。
- 理由: 無視すると、さらに上のディレクトリにある別のプロジェクトを黙って使い、違うパッケージをビルドしてしまう。

同じ判定をほかの場面でも使う。

- `cuno init` も、そのディレクトリでは同じエラーにする。
- ソースを集めるときに別のパッケージの境界を見分けるのも同じ判定による。

> [!NOTE]
> Windows と macOS では、既定のファイルシステム（NTFS、APFS）が `cuno.toml` を `Cuno.toml` として開くため、小文字のままでも読める。cuno は、この 2 つの OS のファイルシステムを、大文字と小文字を区別しないものとして扱う。プロジェクトを探すとき、`cuno init` がパッケージかどうかを確かめるとき、ソースの中のパッケージの境界を調べるとき、すべて同じ扱いになる。

## Cuno.toml の全体像

全体像。コメントは項目の説明と、取りうる値（選択肢がある場合）。

```toml
[package]
name = "mygame"            # パッケージ名（必須）
version = "0.1.0"          # パッケージのバージョン（必須）
cxx-std = "c++20"          # C++ の規格（c++17 / c++20 / c++23）。C++ のパッケージ
# c-std = "c17"            # C の規格（c11 / c17 / c23）。C のパッケージ、または C++ のパッケージの .c
description = ""           # 説明（任意）
license = ""               # ライセンス（任意、SPDX 表記）

[toolchain]
compiler = "msvc"          # 使用するコンパイラ（msvc / clang / clang-cl / gcc / apple-clang）

[toolchain.version]        # コンパイラごとのバージョン制約（msvc / clang / clang-cl / gcc / apple-clang）。任意
msvc = ">=19.29"
clang = ">=17"

[build]
warnings = "all"           # 警告レベル（default / all / pedantic）
warnings-as-errors = false # 警告をエラーとして扱うか（true / false）
defines = []               # プリプロセッサ定義
include-dirs = []          # 追加のインクルードパス
links = []                 # リンクするシステムライブラリ（例: ["d3d12", "dxgi"]）
lib-dirs = []              # ライブラリの検索パス
link-flags = []            # リンカにそのまま渡すフラグ
runtime = "dynamic"        # C ランタイムのリンク方式（dynamic / static）
linker = "default"         # Linux のリンカ（default / mold / lld）
exceptions = true          # C++ の例外を使うか（true / false）
rtti = true                # C++ の RTTI を使うか（true / false）
precompiled-header = ""    # プリコンパイルヘッダ（任意）
unity = false              # ユニティビルドを使うか（true / false）
unity-exclude = []         # ユニティビルドでまとめないソースのパターン

[build.msvc]               # コンパイラごとの生フラグ（msvc / clang / clang-cl / gcc）
flags = []

[platform.windows.build]   # OS ごとの設定（windows / linux / macos / android / wasm）
defines = ["NOMINMAX"]

[profile.dev.build]        # プロファイルごとの設定
defines = ["GAME_DEBUG"]

[[bin]]                    # 実行ファイル（複数可）
name = "mygame"
path = "src/main.cpp"
subsystem = "console"      # 起動形態（console / windows）

[lib]                      # ライブラリ（最大 1 つ）
kind = "static"            # ライブラリの種類（static / shared / header-only）
public-headers = ["include"]
sources = ["src"]

[test]
framework = "cuno"         # 使用するテストフレームワーク（cuno / googletest / catch2 / doctest）
timeout = 60               # 1 つのテストの時間制限（秒。0 で制限なし）
isolation = "process"      # テストの動かし方（process / batch）

[profile.dev]
opt-level = 0              # 最適化レベル（0 / 1 / 2 / 3 / "s"）
debug-info = true          # デバッグ情報を出すか（true / false）
debug-assertions = true    # assert を有効にするか（true / false）
lto = false                # リンク時最適化を使うか（true / false）

[profile.release]
opt-level = 3
debug-info = false
debug-assertions = false
lto = false
```

`[fmt]` / `[lint]` の項目は [開発ツールの仕様](dev-tools.md) を参照。

### 未実装の項目

実装していない項目や値は、指定されたときの扱いで 2 種類に分ける。ここに挙げたもの以外（`[platform.<OS>.build]`、`[toolchain.version]` の `msvc` / `clang` / `clang-cl` / `gcc` を含む）は実装している。

**警告して無視する**: 無視しても、ビルド結果の意味は変わらないもの。

- `.cuno/config.toml` の `[build] cache`
  - cuno はビルドキャッシュを使わない（[ロードマップ](../roadmap.md#将来の検討事項)）。

**エラーにする**（終了コード 3）: 無視すると、利用者の意図と違うものが黙ってビルドされるもの。

- `[lib] sources`
- `.cuno/config.toml` の `[target.<ターゲット>]`、`--target`
- `[dependencies]` の `link`・`default-features`・`optional`・`package`
  - 理由: `package` は依存の名前を変え、`optional` は依存を使うかを変える。無視すると、書いたものと違うパッケージを使ったり、使わないはずの依存をリンクしたりする。

### 未知のキー

`Cuno.toml` / `config.toml` に cuno が知らないキーがあるときの扱いは、同じ表に名前の近い既知のキーがあるかで分ける。

- **近い名前の既知のキーがある**: 書き間違いとして**エラー**にする（終了コード 3）。近い名前を示す。

  ```text
  error: unknown key `depedencies` in engine/platform/Cuno.toml
   --> engine/platform/Cuno.toml:5:2
  help: did you mean `dependencies`?
  ```

  - 近いとは、大文字と小文字を区別せずに比べて、1 文字の挿入・削除・置き換え、または隣り合う 2 文字の入れ替えの回数が、キーが 4〜5 文字なら 1 回、6 文字以上なら 2 回以内であること。3 文字以下のキーと、一方が他方の先頭部分であるキー（`libs` と `lib`、`tests` と `test`）は、近いとみなさない。
    - 理由: 短いキーは 1 文字で別の語になり、先頭が同じキーは新しい cuno が足すかもしれない別の語だから。
  - 理由: 書き間違えた表は丸ごと無視される。依存の表なら依存が消えたままビルドが進み、関係のないコンパイルエラーで初めて気づく。
- **近い名前がない**: **警告**を出して続行する。
  - 理由: 新しい cuno で追加された項目を古い cuno で読んでも止まらないようにするため。
- ルートの `Cuno.toml` だけでなく、ワークスペースのメンバー、パスで指定した依存、ベースのファイル、`config.toml` のどれでも同じに扱う。ファイルは、cuno を実行した場所からのパスで示す。取得した依存（Git・URL・インデックス）の `Cuno.toml` は利用者が直せないので、書き間違いもエラーにせず、警告も示さない（[依存ライブラリの仕様](dependencies.md#dependencies-の書き方)）。
  - 理由: どのファイルの書き間違いかが分かるようにするため。ワークスペースのルートから実行すると、メンバーのファイルはどれも `Cuno.toml` という名前になる。

設定ファイルについての警告とエラーには、ファイルと行・列を示す（例: `--> Cuno.toml:12:1`）。

- 理由: 綴りの誤りなどをすぐ直せるようにするため。

### プロジェクトの探し方とパスの基準

cuno はカレントディレクトリから親ディレクトリへさかのぼって `Cuno.toml` を探し、最初に見つかった場所をプロジェクトのルートとする（cargo と同じ）。そのため、サブディレクトリから `cuno build` 等を実行できる。

設定ファイルに書いた相対パスは、**そのファイルが置かれている場所**を基準に解決する。

| ファイル | 例 | 基準 |
|---|---|---|
| `Cuno.toml` | `include-dirs` / `lib-dirs` 等 | プロジェクトのルート |
| `.cuno/config.toml` | `target-dir` 等 | `.cuno/` の親（プロジェクトのルート） |
| ユーザー単位の config.toml | | `<管理ディレクトリ>` |

Windows では、次の 2 つの書き方をエラーにする（終了コード 3）。絶対パスか相対パスで書く。

- ドライブを書かずに `\` や `/` で始まるパス（例: `/inc`）
- ドライブの後に区切りがないパス（例: `C:inc`）

理由: どちらも、どこを指すかが、書いたファイルの場所ではなく、そのときのドライブやカレントディレクトリで変わる。黙って解決すると、意図しない場所を見たままビルドが成功しうる。

## 各項目の説明

### `[package]`

| 項目 | 必須 | 既定値 | 説明 |
|---|---|---|---|
| `name` | ○ | — | パッケージ名。既定の実行ファイル名にもなる |
| `version` | ○ | — | パッケージのバージョン（セマンティックバージョニング） |
| `c-std` | | `"c17"` | C のソースの規格 |
| `cxx-std` | | `"c++20"` | C++ のソースの規格 |
| `description` | | なし | 説明 |
| `license` | | なし | ライセンス（SPDX 表記。例: `"MIT OR Apache-2.0"`） |

`c-std` の値:

| 値 | 意味 |
|---|---|
| `c11` | C11。C の最低サポート規格 |
| `c17` | C17。C の既定 |
| `c23` | C23。コンパイラが対応している場合のみ |

`cxx-std` の値:

| 値 | 意味 |
|---|---|
| `c++17` | C++17。C++ の最低サポート規格 |
| `c++20` | C++20。C++ の既定 |
| `c++23` | C++23。コンパイラが対応している場合のみ |

それぞれのキーは、その言語のソース（`.c` か `.cpp` / `.cc` / `.cxx`。[プロジェクト構成の仕様](project-layout.md#対象ファイル)）をコンパイルする規格を決める。書いていない言語のソースは、その言語の既定の規格でコンパイルする。

もう一方の言語の値（`c-std = "c++20"` など）はエラー（終了コード 3）で、正しいキーを示す。

```text
error: `c-std` is the standard of C, and "c++20" is one of C++
help: write `cxx-std = "c++20"`
```

**パッケージの言語**は、規格のキーから決まる。`c-std` だけを書けば C、それ以外（`cxx-std` だけ、両方、どちらもなし）は C++。

- 理由: 言語を別のキーで書かずに済む。C のパッケージの多くは C のソースだけを持ち、`c-std` だけを書く。

パッケージの言語は、既定のエントリファイル（`src/main.c` か `src/main.cpp`）、`.h` をどちらの言語として扱うか（[開発ツールの仕様](dev-tools.md)）、`cuno new` が作るものを決める。

> [!NOTE]
> C のつもりのパッケージでも、両方を書けば C++ のパッケージになる（既定のエントリファイルは `src/main.cpp`、`.h` は C++）。C のパッケージにする場合は `cxx-std` を書かない。

### `[toolchain]`

| 項目 | 必須 | 既定値 | 説明 |
|---|---|---|---|
| `compiler` | | 自動選択 | 使用するコンパイラ。選択の優先順位は [ツールチェーンの仕様](toolchain.md) |
| `version` | | 制約なし | コンパイラごとのバージョン制約（下記 `[toolchain.version]`） |

#### `[toolchain.version]`

コンパイラ名ごとにバージョン制約を書く。**実際に使用するコンパイラの制約だけ**を確認する。`--compiler` 等で別のコンパイラに切り替えても、無関係な制約で失敗しない。

```toml
[toolchain.version]
msvc = ">=19.29"     # cl.exe のバージョン（VS の製品バージョンではない）
clang = ">=17"
```

- キー: `msvc` / `clang` / `clang-cl` / `gcc` / `apple-clang`。`apple-clang` のバージョンは Apple の番号（Xcode に合わせたもの）で、`clang` の LLVM の番号とは別（[ツールチェーンの仕様](toolchain.md#macos)）。
- 値: 比較演算子 `>=` / `>` / `<=` / `<` / `=` とバージョンの組。カンマ区切りで複数の条件を組み合わせられる（例: `">=17, <19"`）。
- 照合は**書かれた桁まで**比較する。`"=19.40"` は `19.40.33811` に一致し、`">=17"` は `17.0.6` に一致する。
- 書かれていないコンパイラには制約をかけない。最低バージョンは [ツールチェーンの仕様](toolchain.md) に従う。

`compiler` の値:

| 値 | 意味 |
|---|---|
| `msvc` | Microsoft Visual C++（cl.exe）。Windows の自動選択の既定 |
| `clang` | Clang（GCC 形式のフラグを使う `clang` / `clang++`） |
| `clang-cl` | MSVC 互換モードの Clang（MSVC 形式のフラグを使う） |
| `gcc` | GCC。Windows では MinGW-w64 の GCC（[ツールチェーンの仕様](toolchain.md#mingwgcc)） |
| `apple-clang` | Apple Clang（macOS の `clang` のうち Apple のもの）。macOS の自動選択の既定（[ツールチェーンの仕様](toolchain.md#macos)） |

### `[build]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `warnings` | `"all"` | 警告レベル |
| `warnings-as-errors` | `false` | 警告をエラーとして扱うか |
| `hardening` | `"none"` | 実行時の強化（[ビルドの仕様](build.md#ハードニング)） |
| `defines` | `[]` | プリプロセッサ定義（例: `["GAME_DEBUG", "VERSION=3"]`） |
| `include-dirs` | `[]` | 追加のインクルードパス |
| `links` | `[]` | リンクするシステムライブラリ（下記） |
| `lib-dirs` | `[]` | ライブラリの検索パス |
| `link-flags` | `[]` | リンカにそのまま渡すフラグ（逃げ道）。空の文字列はエラー（終了コード 3） |
| `runtime` | `"dynamic"` | C ランタイムのリンク方式 |
| `linker` | `"default"` | Linux の GCC と Clang でリンクに使うリンカ（[ビルドの仕様](build.md#linux-のリンカ)） |
| `exceptions` | `true` | C++ の例外を使うか（C では無視） |
| `rtti` | `true` | C++ の RTTI を使うか（C では無視） |
| `precompiled-header` | なし | プリコンパイルヘッダとして扱うヘッダのパス（パッケージのルートから。[ビルドの仕様](build.md#ビルド設定)） |
| `unity` | `false` | ユニティビルドを使うか（[ビルドの仕様](build.md#ビルド設定)） |
| `unity-exclude` | `[]` | ユニティビルドでまとめないソースのパターン（パッケージのルートからのパス） |
| `target-dir` | `target/` | 出力先（[ビルドの仕様](build.md)、下記） |

`links` には名前だけを書く。cuno が各コンパイラの形式に変換する（[ビルドの仕様](build.md#設定とフラグの対応)）。ライブラリのあるディレクトリは `lib-dirs` に書く。

- パス（`/` か `\` を含むもの）や、ライブラリのファイル名（`user32.lib`、`libm.a`、`libm.so`、`libm.dylib`、`libz.dll.a` など、どれかのコンパイラがライブラリの名前から探すファイルの名前）はエラー（終了コード 3）。ヘルプは、そのファイルを探す名前（`libm.so` なら `m`）を示す。どの OS でも同じに扱う。
  - 理由: パスは GCC ではリンクできず、ほかのコンパイラでもそのファイルの変更を追えない。ファイル名を書くと、cuno がその名前のファイル（`liblibm.so.so` など）を探し、リンクに失敗する。名前とファイル名の対応は、リンクで探すファイルと同じ表から引く。

`target-dir` は `[build]` にだけ書ける。`[platform.<OS>.build]` / `[profile.<name>.build]` には書けない。

`warnings` の値（フラグは [ビルドの仕様](build.md#設定とフラグの対応) を参照）:

| 値 | 意味 |
|---|---|
| `default` | コンパイラの既定の警告のみ |
| `all` | 一般的に推奨される警告を有効にする。既定値。新規プロジェクトは厳しめから始める方が後で楽なため |
| `pedantic` | `all` に加え、規格への厳密な準拠を求める |

`warnings-as-errors`:

| 値 | 意味 |
|---|---|
| `true` | 警告をエラーにする。CI での利用を想定 |
| `false` | 警告は警告のまま。既定値。書きかけのコードでビルドが止まらないようにするため |

`hardening` の値:

| 値 | 意味 |
|---|---|
| `none` | 強化しない。既定値。今あるプロジェクトのビルドを変えないため |
| `standard` | 標準ライブラリの範囲の検査、`_FORTIFY_SOURCE`、スタックの保護を有効にする。範囲外のアクセスやバッファのあふれで、プログラムを止める。`cuno new` と `cuno init` が書く |

ルートの値が、cuno がルートと一緒にビルドする依存（パス依存、ワークスペースのメンバー）にも効く。依存の `Cuno.toml` の値は使わない。レシピは強化しない（[ビルドの仕様](build.md#ハードニング)）。

`runtime` の値:

| 値 | 意味 |
|---|---|
| `dynamic` | C ランタイムを DLL としてリンクする。既定値。全プロファイルでリリース版の C ランタイムを使う（デバッグ版は既定にしない。理由は [ビルドの仕様](build.md#設定とフラグの対応)） |
| `static` | C ランタイムを実行ファイルに取り込む。配布時にランタイムの同梱が不要になる |

`linker` の値:

| 値 | 意味 |
|---|---|
| `default` | cuno はリンカを選ばず、ドライバの既定のリンカでリンクする（Linux では、ふつうシステムの `ld`）。既定値 |
| `mold` | mold でリンクする。GCC 12.1 以上か Clang。ソースを 1 つ直したビルドのリンクが速い |
| `lld` | lld でリンクする。GCC の LTO（`lto = true`）とは使えない |

`mold` と `lld` は、Linux に向けたビルドでだけ書ける。ほかの OS にも向けるプロジェクトは `[platform.linux.build]` に書く。どちらのリンカも、静的ライブラリの探し方などが GNU の `ld` と違い、同じプログラムを作るとは限らない（[ビルドの仕様](build.md#linux-のリンカ)）。

`exceptions`:

| 値 | 意味 |
|---|---|
| `true` | C++ の例外を使う。既定値 |
| `false` | 例外を無効にする。ゲーム開発で多い設定 |

`rtti`:

| 値 | 意味 |
|---|---|
| `true` | RTTI（`dynamic_cast` / `typeid`）を使う。既定値 |
| `false` | RTTI を無効にする |

### `[build.<compiler>]`

抽象化された設定で足りない場合の逃げ道。コンパイラ名ごとに生のフラグを書く。

| 項目 | 既定値 | 説明 |
|---|---|---|
| `flags` | `[]` | そのコンパイラにそのまま渡すフラグ |

`<compiler>` の値:

| 値 | 意味 |
|---|---|
| `msvc` | MSVC 使用時のみ渡す |
| `clang` | Clang 使用時のみ渡す。Apple Clang（`apple-clang`）にも渡す（フラグの形式が同じため） |
| `clang-cl` | clang-cl 使用時のみ渡す。MSVC 形式のフラグを受け付けるが、独自のフラグもあるため `msvc` とは分ける |
| `gcc` | GCC 使用時のみ渡す |

### `[platform.<OS>.build]`

OS ごとの設定。`[build]` と同じ項目を書ける。

```toml
[platform.windows.build]   # OS（windows / linux / macos / android / wasm）
defines = ["NOMINMAX"]
links = ["d3d12", "dxgi"]
```

`<OS>` の値:

| 値 | 意味 |
|---|---|
| `windows` | Windows 向けのビルドのとき |
| `linux` | Linux 向けのビルドのとき |
| `macos` | macOS 向けのビルドのとき |
| `android` | Android 向けのビルドのとき |
| `wasm` | WebAssembly 向けのビルドのとき |

- 「どの OS 向けか」はターゲットで判定する（ビルドするマシンの OS ではない）。
- Rust の `cfg(...)` のような条件式は使わない。名前付きの表だけにする。
  - 理由: 条件式は読みにくくなる。

### `[profile.<name>.build]`

プロファイルごとの設定。`[build]` と同じ項目を書ける。

```toml
[profile.dev.build]
defines = ["GAME_DEBUG"]   # dev プロファイルのときだけ追加
```

### 設定の重ね合わせ

次の順に重ねる。

1. `[build]`
2. `[platform.<OS>.build]`
3. `[build.<compiler>]`
4. `[profile.<name>.build]`

後の設定の扱いは、項目の種類で決まる。

| 種類 | 項目 | 後の設定 |
|---|---|---|
| リスト | `defines`、`include-dirs`、`links`、`lib-dirs`、`link-flags`、`flags` | 内容が**追加**される |
| 単一の値 | `warnings`、`warnings-as-errors`、`runtime`、`exceptions`、`rtti`、`precompiled-header`、`unity` | **上書き**される |

`flags` は `[build.<compiler>]` にだけ書ける項目。

`[platform.<OS>.build]` / `[profile.<name>.build]` の下に `[build.<compiler>]` を入れ子にすることはできない。

- 理由: 複雑化を避けるため。

### `[[bin]]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `name` | `package.name` | 実行ファイル名。`package.name` と同じ規則（英数字・`-`・`_`、英字で始まる）で、満たさなければエラー（終了コード 3） |
| `path` | `src/main.cpp`（C は `src/main.c`） | エントリポイントのソース |
| `subsystem` | `"console"` | 起動形態（Windows のみ意味を持つ） |

`subsystem` の値:

| 値 | 意味 |
|---|---|
| `console` | コンソールアプリとして起動する。既定値 |
| `windows` | コンソールウィンドウを出さずに起動する。ゲームで必須。`WinMain` ではなく通常の `main` のまま書けるよう、cuno がエントリポイントも指定する（[ビルドの仕様](build.md#設定とフラグの対応)） |

`[[bin]]` を 1 つも書かない場合は、次を自動検出する。

- 既定の実行ファイル（`src/main.cpp` / `src/main.c`）
- `src/bin/` 直下の C/C++ ソース（`*.c` / `*.cpp` / `*.cc` / `*.cxx`）。1 ファイルが 1 実行ファイルになり、ファイル名が実行ファイル名になる。

`[[bin]]` を 1 つでも書いた場合は、**自動検出はしない**。書いたものだけが実行ファイルになる。

- 理由: 既定の `src/main.cpp` が意図せずエントリファイル扱いになり、`main` が重複するのを防ぐため。

実行ファイルが複数あるとき、`--bin` を付けない `cuno run` はエラー（終了コード 2）にし、選べる名前を表示する。

### `[lib]`

書くと、パッケージがライブラリを 1 つ作る（何を作り、どうリンクするかは [プロジェクト構成の仕様](project-layout.md#ライブラリ)）。`[lib]` だけを書けば、すべての項目が既定値になる。

| 項目 | 既定値 | 説明 |
|---|---|---|
| `kind` | `"static"` | ライブラリの種類 |
| `public-headers` | `["include"]` | 公開ヘッダのディレクトリ。パッケージのルートの下を、ルートからの相対パスで書く（[プロジェクト構成の仕様](project-layout.md#ライブラリ)） |
| `sources` | `["src"]` | ソースのディレクトリ（未実装。書くとエラー） |

`kind` の値:

| 値 | 意味 |
|---|---|
| `static` | 静的ライブラリ（`.lib` / `.a`）。利用側の実行ファイルに取り込まれる。既定値 |
| `shared` | 動的ライブラリ（Windows では `.dll` と、リンクに使う import ライブラリ）。実行時に読み込まれる |
| `header-only` | ヘッダのみのライブラリ。コンパイル成果物を持たない |

### `[dependencies]`

依存のパッケージ。キーはパッケージの名前、値はインラインテーブル。取得、`Cuno.lock`、ビルドのされ方は [依存ライブラリの仕様](dependencies.md#cuno-形式のパッケージを-git--url--パスから使う) を参照。

```toml
[dependencies]
fmt = { git = "https://github.com/example/fmt.git", tag = "v1.2.0" }
```

| 項目 | 説明 |
|---|---|
| `git` | Git リポジトリの URL |
| `tag` / `rev` / `branch` | `git` で取り出すもの。どれか 1 つ。なければ既定のブランチ |
| `url` | 圧縮ファイル（.zip / .tar.gz）の URL |
| `path` | ローカルのパッケージ。この `Cuno.toml` のディレクトリからの相対パスか、絶対パス |
| `version` | 取得したパッケージのバージョンが満たすべき条件 |
| `allow-build` | その依存のカスタムルール（[ビルドの仕様](build.md#カスタムルール)）を実行してよいか（`true` / `false`）。既定は `false`（下記） |

- `git`・`url`・`path` のどれか 1 つが要る。
- `allow-build` が効くのは、利用者のプロジェクトの `Cuno.toml` に書いたものだけ。依存の `Cuno.toml` に書かれたものは、その依存の依存の許可にならない。

### `[test]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `framework` | `"cuno"` | 使用するテストフレームワーク |
| `timeout` | `60` | 1 つのテストの時間制限（秒）。0 以上の整数で、`0` は制限なし。超えたテストは止めて失敗にする（[テストの仕様](testing.md#実行)）。`cuno test --timeout` で上書きする |
| `isolation` | `"process"` | テストの動かし方 |

`framework` の値:

| 値 | 意味 |
|---|---|
| `cuno` | cuno のテスト（`cuno/test.h`）。導入作業なしで使える。既定値。詳細は [テストの仕様](testing.md) |
| `googletest` | GoogleTest。cuno が取ってきてビルドする |
| `catch2` | Catch2。同上 |
| `doctest` | doctest。同上 |

どの値でも、cuno のテストは使える。ソース内テスト（`#ifdef CUNO_TEST`）は cuno のテストで書き、`tests/` では選んだフレームワークのテストと cuno のテストを一緒に書ける（[テストの仕様](testing.md#方針-a--b)）。

`isolation` の値:

| 値 | 意味 |
|---|---|
| `process` | 1 つのテストを 1 つのプロセスで動かす。テスト同士の状態が混ざらず、クラッシュしたテストだけが失敗になる。既定値 |
| `batch` | 複数のテストを 1 つのプロセスで順に動かす。プロセスの起動が少ない分速いが、前のテストが変えた状態が次のテストに残る。失敗した組は、1 テスト 1 プロセスで動かし直して特定する（[テストの仕様](testing.md#実行方式-まとめて実行する)）。`coverage = true` のプロファイルでは使わず、1 テスト 1 プロセスで動かす（[カバレッジ](testing.md#カバレッジ)） |

### `[profile.<name>]`

標準で `dev`（既定）と `release` を持つ。独自プロファイルは `inherits` で既存のものを継承して作る（[ビルドの仕様](build.md#プロファイル)）。

| 項目 | `dev` の既定 | `release` の既定 | 説明 |
|---|---|---|---|
| `opt-level` | `0` | `3` | 最適化レベル |
| `debug-info` | `true` | `false` | デバッグ情報を出すか |
| `debug-assertions` | `true` | `false` | `assert` を有効にするか |
| `lto` | `false` | `false` | リンク時最適化を使うか |
| `sanitize` | `[]` | `[]` | 使うサニタイザ（下記） |
| `coverage` | `false` | `false` | テストで、行ごとに実行された回数を数えるか（下記） |
| `inherits` | — | — | 継承元プロファイル（独自プロファイルのみ） |

`opt-level` の値（フラグは [ビルドの仕様](build.md#設定とフラグの対応) を参照）:

| 値 | 意味 |
|---|---|
| `0` | 最適化なし |
| `1` | 軽い最適化 |
| `2` | 標準的な最適化 |
| `3` | 最大の最適化 |
| `"s"` | サイズ優先の最適化 |

`debug-info`:

| 値 | 意味 |
|---|---|
| `true` | デバッグ情報を出す |
| `false` | 出さない |

`debug-assertions`（cargo と同じ名前）:

| 値 | 意味 |
|---|---|
| `true` | `assert` を有効にする（`NDEBUG` を定義しない） |
| `false` | `assert` を無効にする（`NDEBUG` を定義する） |

`lto`:

| 値 | 意味 |
|---|---|
| `true` | リンク時最適化を使う。リンク時間が長くなるため opt-in |
| `false` | 使わない。既定値 |

`sanitize`（配列。次の値を並べる）:

| 値 | 意味 |
|---|---|
| `"address"` | AddressSanitizer。範囲外のアクセス、解放後の使用などを実行時に見つけて止める |
| `"undefined"` | UndefinedBehaviorSanitizer。符号付き整数のオーバーフローなどの未定義動作を実行時に見つけて止める |
| `"thread"` | ThreadSanitizer。スレッドのあいだのデータ競合を実行時に報告する。`"address"` とは並べられない |

- ほかのプロファイルの項目と同じく重ねられる。後の層の `sanitize = []` は、前の層のものを消す。
- そのプロファイルの `cuno build`・`cuno run`・`cuno test` に効く。サニタイザを付けたものは、そのプロファイルの出力先に置かれるので、付けないものと混ざらない。
- 使えるサニタイザはコンパイラによって違う（[ビルドの仕様](build.md#サニタイザ)）。使えない組み合わせはエラー（終了コード 3）。
- 例: `[profile.asan]` に `inherits = "dev"` と `sanitize = ["address"]` を書き、`cuno test --profile asan` で使う。

`coverage`:

| 値 | 意味 |
|---|---|
| `true` | テストのビルドに計測を入れ、`cuno test` の終わりに、パッケージの `src/` のどの行が何回実行されたかを報告する |
| `false` | 数えない。既定値 |

- ほかのプロファイルの項目と同じく重ねられる。
- テストのビルド（`cuno test`・`cuno check --tests`）だけに効く。そのプロファイルの `cuno build`・`cuno run` のプログラムには計測を入れない。
- 例: `[profile.cov]` に `inherits = "dev"` と `coverage = true` を書き、`cuno test --profile cov` で使う。計測と報告は [テストの仕様](testing.md#カバレッジ)。

## ワークスペース（`[workspace]`）

複数のパッケージを 1 つにまとめ、設定・出力先・`Cuno.lock` を共有する。例（ゲーム）: `engine`（ライブラリ）・`game`・`editor` の 3 パッケージ（[プロジェクト構成の仕様](project-layout.md#成果物の数え方)）。

```toml
# リポジトリのルートの Cuno.toml
[workspace]
members = ["engine", "game", "editor"]   # メンバーのディレクトリ（このファイルからの相対パス）
exclude = ["tools/scratch"]             # ワークスペースの中にあるが、メンバーにしないパッケージ（任意）

[workspace.package]                     # メンバーがキーごとに受け継げる値
version = "0.3.0"
cxx-std = "c++20"

[workspace.dependencies]                # メンバーが名前で使える依存
sdl3 = "3.4"

[workspace.build]                       # 全メンバーに重なる設定（下記）
warnings-as-errors = true

[workspace.profile.shipping]            # 全メンバーが持つプロファイル（下記）
inherits = "release"

[workspace.profile.shipping.build]
defines = ["GAME_SHIPPING=1"]

[workspace.lint]
deny = ["bugprone-*"]
```

```toml
# engine/Cuno.toml
[package]
name = "engine"
version.workspace = true
cxx-std.workspace = true

[lib]

[dependencies]
sdl3 = { workspace = true }
```

### ルートとメンバー

- `[workspace]` を持つ `Cuno.toml` はワークスペースのルートで、`[package]` を持てない。両方あればエラー（終了コード 3）。
  - 理由: ルートで実行したコマンドが、ルートのパッケージだけを対象にするのか全メンバーを対象にするのかの規則が要らない。
- `members` は、メンバーのディレクトリをルートからの相対パスで並べる（`*` などのパターンは使えない）。各ディレクトリには `[package]` を持つ `Cuno.toml` が要る。ないもの、ルートの外を指すもの、同じパッケージ名が 2 つあるものはエラー（終了コード 3）。
- メンバーは、ほかのメンバーに今までどおり `path` で依存する。

### 探し方とコマンドの対象

カレントディレクトリから親へさかのぼって最初に見つけた `Cuno.toml` が `[package]` を持つときは、さらに親へさかのぼって `[workspace]` を持つ `Cuno.toml` を探す。見つかれば、そのパッケージはそのワークスペースのメンバーとして扱う。

- `members` にも `exclude` にもないパッケージがワークスペースの中にあれば、エラー（終了コード 3）。`help:` で `members` か `exclude` に足すよう案内する。
  - 理由: 足し忘れたパッケージが、ワークスペースの設定を受け継がないまま黙ってビルドされると、`Cuno.toml` と違う設定で成功してしまう。
- `exclude` にあるパッケージは、ワークスペースとは関係のない単独のパッケージとして扱う。

| 実行した場所 | 対象 |
|---|---|
| ワークスペースのルート（メンバーの外） | 全メンバー |
| メンバーの中 | そのメンバー |

ビルド系コマンド・`lint`・`fmt` は `-p <名前>`（`--package`、繰り返せる）で対象のメンバーを選べる。どこで実行しても同じ。メンバーでない名前はエラー（終了コード 3）。ワークスペースの外で `-p` を付けるのは使い方の誤り（終了コード 2）。

`cuno run` の対象に実行ファイルを持つメンバーが 2 つ以上あれば、`-p` で選ぶよう案内するエラー（終了コード 2）。

### 共有するもの

- 出力先は、ワークスペースのルートの `target/` 1 つ（`.cuno/config.toml` の `target-dir` で変えられる）。メンバーの中で実行しても同じ。2 つのメンバーの実行ファイルが同じ名前ならエラー（終了コード 3）。
- `Cuno.lock` は、ワークスペースのルートに 1 つ。全メンバーの依存を 1 つのグラフとして解決し、同じライブラリは 1 つのバージョンにそろう（[依存ライブラリの仕様](dependencies.md#解決)）。
  - メンバーは、パッケージ 1 つのときのルートと同じく、出どころのない項目として並べる。ワークスペース自体は記録しない。
  - 依存は、コマンドの対象にかかわらず全メンバーの分を解決する。レシピのビルドに使うツール（CMake・Ninja）の取得とライセンスの警告（[依存ライブラリの仕様](dependencies.md#ビルド)）は、コマンドの対象のメンバーとその依存の分だけ行う。
    - 理由: ビルドしないメンバーのためにネットワークへ出たり、関係のない警告を出したりしない。
- コンパイルやリンクなどの手順は、ワークスペースのルートで実行する（パスはルートからの相対で渡す）。メンバーのカスタムルールはそのメンバーのルートで、`cuno run` とテストの実行はそのメンバーのルートで実行する。
  - 理由: どのメンバーからビルドしても、共有する依存の手順が同じコマンドになり、メンバーを切り替えてもコンパイルし直さない。
- 一緒にビルドする 2 つのメンバーが共有する依存は、1 回だけビルドする。依存はそれを使うパッケージのバイナリ互換の設定（`runtime`・`exceptions`・`rtti`）でビルドされる（[依存ライブラリの仕様](dependencies.md#依存とともにビルドする)）ので、その 2 つのメンバーでこれらの値が違えば、何もビルドせずにエラー（終了コード 3）。共有する依存が `shared` のライブラリなら、`linker` が違うときも同じ（[ビルドの仕様](build.md#linux-のリンカ)）。メンバーと設定と値を示し、`[workspace.build]` でそろえるよう案内する。
  - 理由: 同じ出力先に違う設定でビルドした依存を置くと、どちらかのメンバーが違う設定の依存とリンクされる。`shared` のライブラリは、リンクしたリンカも出力に残る。静的ライブラリはリンクしないので、`linker` が違っても同じものができる。
- ワークスペースのメンバーは 1 つのコンパイラを使う。メンバーごとに選ばれるコンパイラ（[ツールチェーンの仕様](toolchain.md)）が違えば、どのメンバーをビルドするかにかかわらず、コンパイラを使うコマンドはエラー（終了コード 3）で、メンバーとコンパイラを示す。
  - 理由: ルートの `compile_commands.json` は、どのメンバーをビルドしても全メンバーを 1 つのコンパイラのコマンドで記述する。メンバーごとに違えば、`-p` で選んだメンバーのコンパイラで他のメンバーが書かれ、エディタが違うコマンドで解析する。2 つのメンバーが同じパスの出力（同じ名前の実行ファイルなど）を作るときもエラー（終了コード 3）。依存はそれを使うパッケージの profile の設定でもビルドされるので、共有する依存がメンバーごとに違う設定でビルドされることになるときも、同じくエラー（終了コード 3）で、その依存を示す。
- `compile_commands.json` は、ワークスペースのルートに 1 つ。どのメンバーをビルドしても、全メンバーのソースを載せる。メンバーの中に `compile_commands.json` があれば（以前のバージョンが書いたものなど）、エディタはそれをルートのものより先に読むので、消すよう警告する。cuno は消さない。
- `.cuno/config.toml` は、ワークスペースのルートのものを読む。メンバーの中の `.cuno/config.toml` は読まない。
- メンバーのカスタムルール（[ビルドの仕様](build.md#カスタムルール)）は、`allow-build` なしで実行する。メンバーは利用者自身のパッケージのため。

### 受け継ぐ設定

ワークスペースの表は、書けば全メンバーに受け継がれる。メンバーの同じ表がその上に重なり、リストは追加、単一の値は上書きする（[設定の重ね合わせ](#設定の重ね合わせ)と同じ扱い）。

| ワークスペースの表 | メンバーの表 |
|---|---|
| `[workspace.build]` | `[build]` |
| `[workspace.build.<compiler>]` | `[build.<compiler>]` |
| `[workspace.toolchain]` | `[toolchain]` |
| `[workspace.fmt]` | `[fmt]`（[開発ツールの仕様](dev-tools.md#fmt)） |
| `[workspace.lint]` | `[lint]`（[開発ツールの仕様](dev-tools.md#lint)） |
| `[workspace.profile.<name>]` | `[profile.<name>]`（[ビルドの仕様](build.md#プロファイル)） |
| `[workspace.profile.<name>.build]` | `[profile.<name>.build]` |

ビルドの設定の層は、次の順になる（土台は[共有する土台](#共有する土台base)）。

1. 土台の `[build]`
2. `[workspace.build]`
3. `[build]`
4. `[platform.<OS>.build]`
5. 土台の `[build.<compiler>]`
6. `[workspace.build.<compiler>]`
7. `[build.<compiler>]`
8. `[workspace.profile.<name>.build]`
9. `[profile.<name>.build]`

- `[toolchain]`・`[fmt]`・`[lint]` も同じく、土台、ワークスペース、メンバーの順に重なる。
- `[workspace.profile.<name>]` は、`dev`・`release` と独自プロファイルのどれにも書ける（独自プロファイルは、パッケージの `[profile.<name>]` と同じく `inherits` が必須）。書いたプロファイルは全メンバーが持ち、メンバーの同じ名前の `[profile.<name>]` がその上に重なる（値は上書き、`[profile.<name>.build]` のリストは追加）。
  - ワークスペースが定義した独自プロファイルの `inherits` は、メンバーでは書けない。書けばエラー（終了コード 3）。

    ```text
    error: `<名前>` is a profile of the workspace, whose `inherits` a member cannot change (<メンバー>/Cuno.toml)
    help: remove `inherits` from [profile.<名前>]
    ```

    - 理由: 継承元がメンバーごとに違うと、同じ名前のプロファイルで最適化などがメンバーごとに違い、メンバーを依存として使うときに互いに合わない。
  - ワークスペースのプロファイルの層（`[workspace.profile.<name>.build]`）は、メンバーが別のメンバーの依存としてビルドされるときにも重なる。ワークスペースの外の依存とレシピには重ならない（[依存ライブラリの仕様](dependencies.md#依存とともにビルドする)）。
    - 理由: 同じワークスペースのコードが、ヘッダのマクロ（`NDEBUG` 以外の、ビルドの種類を表す定義など）を同じ意味で読むようにする。外のライブラリは、その作者が決めた定義でビルドする。
- ワークスペースのルートの `Cuno.toml` に `[profile.<name>]` を書けばエラー（終了コード 3）。

  ```text
  error: `profile` cannot be written at a workspace's root
  help: write [workspace.profile.<名前>] for every member, or [profile.<名前>] in a member
  ```

  - 理由: どのメンバーにも効かない表を警告だけで読み飛ばすと、書いた定義のないままビルドが成功する。
- ワークスペースの表に書いたパス（`include-dirs`・`lib-dirs`）は、ワークスペースのルートからの相対で読む。`[workspace.fmt]`・`[workspace.lint]` の `exclude` と `[workspace.build]` の `unity-exclude` のパターンも、ワークスペースのルートからのパスに当てる（例: `engine/src/gen/**`、全メンバーなら `*/src/third_party/**`）。
  - 理由: ファイルに書いたパスはそのファイルの場所から読む、という 1 つの規則にそろえる（`[workspace.dependencies]` の `path` も同じ）。
- `path` で依存したパッケージが別のワークスペースのメンバーなら、そのワークスペースの表を受け継いで読む。どこからビルドしても同じ設定になる。
  - 理由: 受け継がずに読むと、同じソースが、そのワークスペースの中でビルドしたときと違うフラグで、成功としてビルドされる。
- `[workspace.build]` にカスタムルール（`[[workspace.build.rule]]`）は書けない。書けばエラー（終了コード 3）で、メンバーの `[[build.rule]]` に書くよう案内する。
  - 理由: ルールはメンバーのルートで実行され、入力と出力もメンバーのものなので、全メンバーに複製すると出力が重なったり、意図しないメンバーで実行されたりする。
- 理由: 共有したい設定（警告、lint の規則、コンパイラ）をメンバーごとに書き直さずに済む。メンバーごとに違うはずのものは表に書かないので、受け継いでも困らない。

`[workspace.package]` の値は、メンバーが `<キー>.workspace = true` と書いたキーだけ受け継ぐ。書けるキーは `version`・`c-std`・`cxx-std`・`license`。

- メンバーが受け継ぐと書いたキーがワークスペースにない、または書けるキー以外ならエラー（終了コード 3）。
- 理由: バージョンや規格はパッケージごとに違いうるので、受け継ぐことをメンバーに書かせる。

### `[workspace.dependencies]`

`[dependencies]` と同じ書き方で、メンバーが名前で使える依存を書く。`path` はワークスペースのルートからの相対パス。メンバーは `<名前> = { workspace = true }` と書いて使い、`features` と `allow-build` だけを足せる（`features` はワークスペースのものに追加し、`allow-build` はメンバーが書けばその値を使う）。それ以外のキーを足すか、ワークスペースにない名前ならエラー（終了コード 3）。

- 理由（`allow-build`）: メンバーが `false` と書いたのにカスタムルールが実行されることがないようにする。
- 依存を解決するときのエラーは、ワークスペースの `Cuno.toml` のその依存の行を `workspace.dependencies.<名前>` として示す。メンバーが足した `features` の誤りは、メンバーの行を示す。

## 共有する土台（`[base]`）

複数のリポジトリで同じ設定（警告、lint の規則、コンパイラなど）を使うために、1 つの土台のファイルを共有する。`Cuno.toml` の `[base]` で土台を指し、その設定を一番下の層として受け継ぐ。

```toml
# Cuno.toml（単独のパッケージ、またはワークスペースのルート）
[base]
git = "https://example.com/company/cuno-base.git"
tag = "v3"                  # tag / rev / branch のどれか 1 つ（なければ既定のブランチ）
file = "cuno-base.toml"     # リポジトリの中の土台のファイル（任意。既定は cuno-base.toml）

# または、ディスク上のファイル（この Cuno.toml からの相対パス）
# [base]
# path = "../company/cuno-base.toml"
```

```toml
# cuno-base.toml（土台）
[build]
warnings = "pedantic"
warnings-as-errors = true

[toolchain]
compiler = "clang"

[lint]
deny = ["bugprone-*"]
```

### 指せる場所

- `[base]` は、単独のパッケージの `Cuno.toml` と、ワークスペースのルートの `Cuno.toml` に書ける。ワークスペースでは全メンバーが受け継ぐ。
- ワークスペースのメンバーに `[base]` を書くとエラー（終了コード 3）。
  - 理由: メンバーごとに土台が違うと、共有する依存やコンパイラがメンバーでそろわなくなる（[共有するもの](#共有するもの)）。
- `git` と `path` のどちらか 1 つを書く。両方、またはどちらもなければエラー（終了コード 3）。`tag`・`rev`・`branch` の書き方と値の制限は、依存の `git` と同じ（[依存ライブラリの仕様](dependencies.md#dependencies-の書き方)）。`file` は `git` のときだけ書け、リポジトリの中の相対パスで、リポジトリの外を指せばエラー（終了コード 3）。

### 土台に書けるもの

土台のファイルに書けるのは、`[build]`・`[build.<compiler>]`・`[toolchain]`・`[fmt]`・`[lint]` だけ。それぞれ `Cuno.toml` の同じ表と同じ書き方で、[受け継ぐ設定](#受け継ぐ設定)の順に、ワークスペースより下（最初）の層として重なる。

- 次のものはエラー（終了コード 3）で、土台のファイルのその位置を示す。
  - それ以外の表（`[package]`・`[dependencies]` など）。
  - パスを持つキー（`include-dirs`・`lib-dirs`・`target-dir`、`[fmt]`・`[lint]` の `exclude`）。
  - カスタムルール（`[[build.rule]]`）。
  - 理由: 土台はどのリポジトリにも当てはまる方針だけを書くもの。取得した場所のパスやコマンドを、それを受け継ぐリポジトリのビルドに持ち込まない。
- 知らないキーは、`Cuno.toml` と同じく扱う（書き間違いはエラー、それ以外は警告して無視。「未知のキー」）。

### 取得と記録

- `git` の土台は、依存の Git と同じく取得してキャッシュに置き（[依存ライブラリの仕様](dependencies.md#いつ取得し何を使うか)）、使ったコミットを `Cuno.lock` に記録する。記録があればそのコミットを使い、`cuno update`（名前を付けないもの）で選び直す。`Cuno.toml` が土台を指さなくなれば記録を消す。
- 土台は設定の一部なので、`Cuno.toml` を読むコマンドはどれも（`cuno fmt`・`cuno lint` も）、キャッシュになければ取得する。`--offline` では取得せず、キャッシュになければエラー（終了コード 3）。`--locked` では、記録がないか記録を変える必要があればエラー（終了コード 3）。
  - 理由: どのコマンドも同じ設定で動く。
- `cuno doctor` は土台も取得しない（[依存ライブラリの仕様](dependencies.md#いつ取得し何を使うか)）。キャッシュになければ、`cuno fetch` で取得するよう案内する問題として示す。
- `path` で依存したパッケージや、別のワークスペースのメンバーが Git の土台を指すときは、その `Cuno.toml` の隣の `Cuno.lock` に記録されたコミットを使う。記録がなければエラー（終了コード 3）で、そのパッケージで一度ビルドして記録するよう案内する。その `Cuno.lock` は書かない。
  - 理由: 他のプロジェクトの記録を書き換えず、動くタグを黙って追わない。
- 取得した土台は、依存と同じくプロジェクトが選んだものとして信用する（[プロジェクトの設定と信用](#プロジェクトの設定と信用)）。土台を指すのはプロジェクトの `Cuno.toml` だけで、`.cuno/config.toml` とユーザー単位の設定には書けない。

## .cuno/config.toml

### 2 階層の設定

| 階層 | 場所 | 対象 | Git |
|---|---|---|---|
| プロジェクト単位 | `<プロジェクト>/.cuno/config.toml` | そのプロジェクト | 入れない（`cuno new` が `.gitignore` に追加） |
| ユーザー単位 | `<管理ディレクトリ>/config.toml` | そのマシンの全プロジェクト | — |

どちらもマシン固有の設定を書く。チームで共有する設定は `Cuno.toml` に書く。管理ディレクトリは [配布の仕様](distribution.md) を参照。

ユーザー単位の config の `[toolchain] compiler` は、`cuno toolchain default` でも書ける（[コマンドの仕様](commands.md#cuno-toolchain-default-コンパイラ)）。

同じ項目が複数の場所にあれば、次の順で上ほど優先する。

1. コマンド引数
2. 環境変数
3. プロジェクト単位の `.cuno/config.toml`
4. `Cuno.toml`（`Cuno.toml` でも設定できる項目の場合。例: `compiler`）
5. ユーザー単位の `<管理ディレクトリ>/config.toml`
6. 既定値

プロジェクトで決めた設定（`Cuno.toml`）は、個人の全体設定（ユーザー単位の config）より優先する。

例外として、色付けでは、設定ファイルの `[term] color` が環境変数 `NO_COLOR` より優先する（[コマンドの仕様](commands.md#全コマンドで使えるもの)）。

cuno の環境変数（`CUNO_HOME`・`CUNO_COMPILER`・`CUNO_TARGET_DIR`）は、値が空なら設定されていないものとして扱う。`NO_COLOR` は例外で、値が空でも設定されていれば有効（[コマンドの仕様](commands.md#全コマンドで使えるもの)）。

- 理由: POSIX のシェルでは、`CUNO_TARGET_DIR= cuno build` のように書いて、その実行だけ変数を外す使い方をする。`NO_COLOR` は、ツールをまたいだ慣習で空でも有効と決まっている。

### プロジェクトの設定と信用

ビルド系コマンド（`cuno build` など）、`cuno lint`、`cuno doctor`、`cuno toolchain`、`cuno ide vs`、`cuno ide vscode` は、プロジェクトに置かれた設定（`Cuno.toml`、`.cuno/config.toml`）を信用する。`.cuno/config.toml` の `[toolchain.paths]` に書いたツールも、そのまま実行する。

- 理由: `[build.<compiler>]` の生フラグだけでも、コンパイラにプラグインを読ませるなどして任意のコードを実行させられる。ビルドする時点で、そのプロジェクトはすでに信用されている。
- 理由: ツールのパスだけを制限しても安全にはならず、リポジトリに LLVM を同梱するプロジェクトが使えなくなる。
- `cuno doctor` と `cuno toolchain` も、その場所のビルドが選ぶものを示すために、同じ設定でツールを実行してバージョンを調べる。
  - 理由: プロジェクトの層を外すと、示すものが実際のビルドと食い違う。
- `cuno lint` は、ビルドと同じコンパイラと `Cuno.toml` のフラグで解析する（[開発ツールの仕様](dev-tools.md)）。
  - 理由: ツールの場所だけをビルドと変えると、ビルドとは別のコンパイラで解析した結果を示すことになる。フラグを渡す時点で信用していることも変わらない。
- `cuno ide vs` と `cuno ide vscode` は、ビルドと同じコンパイラを選び、それに合うデバッガの設定を書く。そのコンパイラが見つからなければ、ビルドと同じエラーにする。
  - 理由: 書いた設定は、ビルドした実行ファイルをデバッグするためのもので、ビルドと別のコンパイラに合わせると、デバッグを始めるまで違いに気づけない。`cuno metadata` と違い、フォルダを開いただけでは動かず、利用者が打ったときだけ動く。

> [!WARNING]
> 他人のプロジェクトをビルドする前に、`Cuno.toml` と `.cuno/config.toml` を確かめるのは利用者の責任とする。他人のプロジェクトの中で `cuno doctor` と `cuno toolchain` を実行する前にも、設定を確かめる。

`cuno fmt`（`--check` を含む）は、プロジェクトに置かれた層の `[toolchain.paths]` を使わない。ツールは、ユーザー単位の設定と自動検出だけで選ぶ。

`.cuno/config.toml` の `[toolchain.paths]` に `clang-format` が書かれ、ユーザー単位の設定の値と違えば、次の警告を出す。終了コードは変えない。

```text
warning: cuno fmt does not run the clang-format .cuno/config.toml names; it is chosen as if that line were not there
```

- 理由: `fmt` はコンパイラもプロジェクトのフラグも使わないので、ツールの場所を外せば、プロジェクトの設定から何も実行されなくなる。整形の確認は、他人の変更を読む前に流すことが多い。
- リポジトリに同梱された clang-format を使いたい利用者は、そのパスを自分のユーザー単位の設定に絶対パスで書く（ユーザー単位の設定の相対パスは管理ディレクトリから解決される）。

`cuno metadata` も、プロジェクトに置かれた層の `[toolchain.paths]` を使わない。報告するコンパイラは、ユーザー単位の設定と自動検出だけで選ぶ。プロジェクトに置かれた層が `[toolchain.paths]` に書いたツールのどれかが、ユーザー単位の設定の値と違えば、次の警告を出す。終了コードは変えない。同じファイルを別の綴りで書いたもの（大文字と小文字を区別しないファイルシステムで、大文字と小文字だけが違うものなど）は、違う値とみなさない。`cuno fmt` の警告も同じ。

```text
warning: cuno metadata does not run the tools .cuno/config.toml names; the compiler is chosen as if those lines were not there
```

- 理由: IDE やエディタの拡張は、フォルダーを開いただけで `cuno metadata` を実行することがある。利用者が設定を確かめる前に、プロジェクトが指定するものを実行しない。コンパイラのバージョンを調べるには、そのコンパイラを実行する必要がある。

ビルド系コマンドの信用にも例外があり、プロジェクトに置かれた層の `target-dir` はプロジェクトの中に限る（[ビルドの仕様](build.md#出力先ディレクトリ)）。`cuno clean` は何も実行せずに出力先を削除するため、ビルドとは別の扱いにする。

### 項目

```toml
[build]
target-dir = "D:/fast/target"  # 出力先
jobs = 16                      # 並列数
priority = "normal"            # ビルドの手順を動かす優先度（low / normal）
cache = "none"                 # ビルドキャッシュ（未実装。いまは none だけが効く）

[toolchain]
compiler = "clang"             # このマシンで使うコンパイラ（msvc / clang / clang-cl / gcc）

[toolchain.paths]              # ツールの場所を明示（自動検出に任せるなら不要）
clang = "C:/LLVM/bin/clang.exe"
clang-format = "C:/LLVM/bin/clang-format.exe"
clang-tidy = "C:/LLVM/bin/clang-tidy.exe"

[target.aarch64-linux-android] # ターゲットごとの設定
ndk = "C:/Android/ndk/27.0"

[term]
color = "auto"                 # 色付け（auto / always / never）
verbose = false                # 詳しく表示するか（true / false）

[index]                        # レシピインデックス（ユーザー単位の config のみ）
path = "D:/recipes"            # 手元のディレクトリをインデックスとして使う

[vendor]                       # vendor した依存（プロジェクト単位の config のみ）
dir = "vendor"                 # cuno vendor がコピーしたソースの場所

[alias]                        # コマンドの別名
b = "build"
rr = "run --release"
```

#### `[build]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `target-dir` | `target/` | 出力先（[ビルドの仕様](build.md)） |
| `jobs` | CPU コア数 | 並列数 |
| `priority` | `"low"` | ビルドの手順を動かす優先度（[ビルドの仕様](build.md#並列数と優先度)） |
| `cache` | `"none"` | ビルドキャッシュ（未実装） |

- `cache` は、いまは何も変えない。`none` 以外を書けば、無視したと警告する（上の「未実装の項目」）。ビルドキャッシュを既定で有効にすることはしない。
  - 理由: sccache・ccache は、キャッシュが当たったときに依存の記録を古いまま残したり、同じ名前のヘッダの出現に気づかなかったり、コンパイル中のヘッダの保存で壊れたりして、cuno が成功と報告したまま古いオブジェクトを使うことがある（[ロードマップ](../roadmap.md#将来の検討事項)）。

#### `[toolchain]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `compiler` | なし | このマシンで使うコンパイラ。値は `Cuno.toml` の `compiler` と同じ |

プロジェクト単位の `compiler` は `Cuno.toml` より優先し、ユーザー単位の `compiler` は `Cuno.toml` より優先度が低い（[ツールチェーンの仕様](toolchain.md)）。

#### `[toolchain.paths]`

ツール名ごとに場所を書く。書いたものは自動検出より優先される。

`msvc` には、Visual Studio（または Build Tools）の**インストールディレクトリ**を書く（例: `"C:/Program Files/Microsoft Visual Studio/2022/Community"`）。

- 理由: MSVC は cl.exe 単体では動かず、cuno がそのインストールから環境を解決するため（[ツールチェーンの仕様](toolchain.md)）。
- 書いた場合、Visual Studio はこのディレクトリのものだけを使う（clang / clang-cl が使う MSVC のツールセットも含む）。
- ここに C++ x64 ツールを持つ Visual Studio が見つからなければエラー（終了コード 3）。

`clang` / `clang-cl` / `gcc` / `clang-format` / `clang-tidy` / `sccache` / `ccache` には、実行ファイルのパスを書く。

#### `[target.<ターゲット>]`

クロスコンパイル用。ターゲットごとに、必要なツールの場所などを書く（例: Android の `ndk`、WebAssembly の `emsdk`）。未実装で、書くとエラーにする（上の「未実装の項目」）。全項目は未決。

#### `[term]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `color` | `"auto"` | 色付け。値は `--color` と同じ。`--color` より優先度が低く、環境変数 `NO_COLOR` より優先する（[コマンドの仕様](commands.md#全コマンドで使えるもの)） |
| `verbose` | `false` | 詳しく表示するか |

`verbose`:

| 値 | 意味 |
|---|---|
| `true` | 常に `-v` 付きと同じ表示にする。ただし `-q` を指定したときは `-q` に従う（[コマンドの仕様](commands.md#全コマンドで使えるもの)） |
| `false` | 通常の表示。既定値 |

#### `[index]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `path` | なし | 手元のディレクトリをレシピインデックスとして使う（[依存ライブラリの仕様](dependencies.md#レシピで既存ライブラリを使う)） |

ユーザー単位の config だけに書ける。プロジェクト単位の `.cuno/config.toml` に書くと、知らないキーと同じく警告して無視する。

- 理由: レシピを作る人がマシンで確かめるための設定で、プロジェクトの中に置くと、そのプロジェクトをビルドする人ごとに使うレシピが変わる。

相対パスは管理ディレクトリから解決する（ほかのユーザー単位の設定と同じ）。

#### `[vendor]`

| 項目 | 既定値 | 説明 |
|---|---|---|
| `dir` | なし | `cuno vendor` が依存のソースをコピーしたディレクトリ。あれば依存を取得せず、ここから使う（[依存ライブラリの仕様](dependencies.md#vendor依存をリポジトリに置く)） |

プロジェクト単位の `.cuno/config.toml` だけに書ける。ユーザー単位の config に書くと、知らないキーと同じく警告して無視する。

- 理由: どの依存をどこに置いたかはプロジェクトのもので、マシンごとに変えるものではない。

相対パスはプロジェクトのルートから解決する。プロジェクトの外を指せばエラー（終了コード 3）。

#### `[alias]`

コマンドの別名。ユーザー単位とプロジェクト単位の config に書け、同じ名前はプロジェクト単位のものが勝つ。

```toml
[alias]
b = "build"                          # 空白で区切る
rr = ["run", "--release", "--bin", "my app"]   # 空白を含む引数はリストで
```

- `cuno <別名> <引数>...` は、展開したコマンドの後に、続く引数を足して実行する（`cuno rr -- x` は `cuno run --release --bin "my app" -- x`）。
  - 別名の前には、どのコマンドにも使えるオプション（`-q`・`-v`・`--color <値>`）を書ける（`cuno -q rr`）。
- 別名の名前は、`-` で始まらない文字列。組み込みのコマンドの名前（`build`・`help` など）は別名にできず、書けば設定のエラー（終了コード 3）。断るのは、config を読むコマンド（ビルド系・`cuno tree` など）と、別名を探すとき。
  - 理由: 組み込みのコマンドの意味が、置かれた設定によって変わらないようにする。
- 展開後の最初の語は組み込みのコマンドでなければならない。別名を指せばエラー（終了コード 3）。
  - 理由: 循環が起きず、展開後の形がいつも 1 段で分かる。後から連鎖を許すこともできると考えている。

  ```text
  error: alias `<別名>` runs `<最初の語>`, which is not a built-in command
  help: an alias expands to a built-in command, not to another alias
  ```

- 展開が空（`""` や `[]`）ならエラー（終了コード 3）。
- ユーザー単位の config の別名はどこでも、プロジェクト単位の config の別名はそのプロジェクトの中でだけ効く。`--help` の一覧には出さない。
- 別名を実行しても、プロジェクトの外のプログラムは動かない（展開先は cuno のコマンドだけ）。
- 別名を探すために config を読むときは、ネットワークを使わない（`--offline` などのオプションを読む前のため）。Git の `[base]` をまだ取得していなければ、そのエラーになる。
- 最初の語がコマンドでも別名でもないときに config が読めなければ、その config のエラー（終了コード 3）になる。
  - 理由: その語は、読めない config の別名かもしれない。


## 未決

- `[target.<ターゲット>]` の全項目
- ワークスペースの `members` にパターン（`*`）を書けるようにするか
