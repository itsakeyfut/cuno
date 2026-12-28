# 依存ライブラリ管理

依存ライブラリをどう書き、どう取得し、どうビルドに使うかを決める。取得元ごとの範囲、`Cuno.lock` の形式、リンク方式とライセンスの警告、レシピ、features、システムライブラリ、vendor もここで決める。

## 方針: 両立型

- **cuno 形式のパッケージ**（`Cuno.toml` を持つもの）は、cuno 自身がビルドする。
- **既存ライブラリ**（SDL3、FFmpeg 等）は、レシピに書かれたビルド方法に従い、cuno が裏で既存のビルドシステム（CMake 等）を呼ぶ。
- 利用者は CMake を一切見ない。

## 依存の取得元

1. **Git / URL / パス直接指定**
   - `cuno add --git <URL>` などで依存を追加する。
   - ハッシュ値は cuno が自動で取得し、ロックファイルに記録する。
2. **レシピインデックス**
   - レシピのインデックスを cuno に同梱する（下の「インデックスとレシピ」）。
   - `cuno add sdl3` だけで追加できる。
   - レシピには既存ライブラリのビルド方法を記述する。
   - 依存をリポジトリ内にコピーする `cuno vendor` もある（[コマンドの仕様](commands.md)）。
3. **公開パッケージサービス**（未実装）
   - crates.io のようなサービスは、利用者が増えてから検討すると考えている。

## バージョン

- **1 ライブラリ 1 バージョン**: 依存グラフ全体で 1 ライブラリ 1 バージョンに解決する。両立できない場合は、どの依存同士が衝突しているかを示してエラーにする。
  - 理由: C/C++ では同じライブラリの複数バージョンを共存させるとシンボルが衝突する。
- **バージョン指定**: cargo と同じ書き方（例: `"3.2"` は 3.2 以上 4.0 未満）。
- セマンティックバージョニングに従わないライブラリは、レシピ側で互換範囲を宣言する。
- Git 依存は tag / commit で固定する。

## cuno 形式のパッケージを Git / URL / パスから使う

Git / URL / パスで使える依存は、`Cuno.toml` と `[lib]`（[プロジェクト構成の仕様](project-layout.md#ライブラリ)）を持つ cuno 形式のパッケージだけ。既存ライブラリは、レシピで使う（下の「レシピで既存ライブラリを使う」）。

### `[dependencies]` の書き方

```toml
[dependencies]
fmt = { git = "https://github.com/example/fmt.git", tag = "v1.2.0" }   # Git。tag / rev / branch のどれか 1 つ（なければ既定のブランチ）
mylib = { url = "https://example.com/mylib-1.0.zip" }                   # 圧縮ファイル（.zip / .tar.gz）
local = { path = "../local" }                                            # ローカルのパッケージ（ロックしない）
geom = { git = "https://github.com/example/geom.git", version = "0.3" }  # version は、取得したパッケージのバージョンを確かめる条件
```

取得元は `git`・`url`・`path` のどれか 1 つ。2 つ以上、またはどれもないとエラー（終了コード 3）。

`git` には `tag`・`rev`（コミット）・`branch` のどれか 1 つを書ける。2 つ以上はエラー。どれもなければリモートの既定のブランチ。

`url` は `https://` か `file://` で始まるものだけ。それ以外（`http://` など）はエラー（終了コード 3）。

```text
error: `dependencies.<依存>.url` in <ファイル> is "<URL>", which is not an https:// or file:// URL
```

- 理由: `http://` は途中で中身を入れ替えられる。`file://` は手元や社内の配布物を使うためで、Git の依存と同じく受け付ける。
- `https://` の取得が別の場所へ転送されるとき、転送先も `https://` だけ（`file://` へは転送させない）。

`git` と `url` の値に資格情報を書けない。値を次の 3 つに分け、3 つ目に `@` があるもの（`https://user:token@host/...`、`https://token@host/...`）はエラー（終了コード 3）。

1. スキーム（`https:` など、英字で始まり英数字と `+` `-` `.` が続き `:` で終わるもの。なくてもよい）
2. 続く `/` と `\`（いくつでも。git と curl は `https:///user:token@host` も資格情報として送る）
3. その後の最初の `/`・`?`・`#` まで

ただし、ssh がユーザー名を取る形（スキームに `ssh` を含むもの、たとえば `ssh://`・`git+ssh://`、またはスキームのない `<ユーザー>@<ホスト>:<パス>`）では、ユーザー名だけ（`:`・`%3A`・`@` を含まない。`ssh://git@host/...`、`git@host:repo.git`）を書ける（パスワードを書く場所がない）。

エラーは値を示さない。`cuno add` の名前の位置に書いた、資格情報を含むリポジトリも同じく示さない。この確かめは、値についてのほかの確かめより先に行う（ほかのエラーは値を示すため）。

```text
error: `dependencies.<依存>.<キー>` in <ファイル> holds credentials, which cuno would show in its output and record in Cuno.lock
```

- `git` では `help: let git supply them with a credential helper, or use an ssh:// URL and a key`、`url` では `help: download the archive and name it with file://, or use a git dependency`。
- 理由: 取得元は `cuno tree`、`Compiling` の行、取得の失敗のエラーに表示され、コミットする `Cuno.lock` に記録される。CI のログやリポジトリに秘密が残る。
- URL のクエリ（`?` の後）は確かめず、書いたとおり表示し記録する。
  - 理由: クエリは秘密とは限らず（バージョンや形式の指定もある）、拒否も伏せ字も正しい URL を壊す。期限付きの署名付き URL は、後で取得し直せないので依存には向かない。

取得したパッケージの `Cuno.toml` は、`file://` の `url` を書けず、`git` は遠隔の形（`https://`、`ssh://`、`<ユーザー>@<ホスト>:<パス>`）だけを書ける。それ以外（`file://`、`C:/repo`、`\\server\share`、`repo` など、git が手元のパスとして読むもの、そして相手を確かめない `http://`・`git://`）はエラー（終了コード 3）。後から緩めるのは互換を保てるが、締めるのは保てない。

```text
error: `dependencies.<依存>` in <ファイル> is <取得元>, which a fetched package may not name
```

- 理由: 取得したパッケージの依存は、ほかの人が書いたもの。共有フォルダを指されると、Windows はそこへ利用者の資格情報で接続する。手元や共有フォルダの取得元は、ルートとその手元のパスの依存だけが書ける。

`git`・`tag`・`rev`・`branch`・`url` の値は、空、`-` で始まるもの、`tag`・`rev`・`branch` では空白・`:`・`*`・`?`・`[`・`\`・`^`・`~`・`..` を含むものをエラー（終了コード 3）にする。

- 理由: 取得したパッケージの依存は、ほかの人が書いたもの。git のオプションや、参照の型やマッピングとして読まれる値を渡さない。

`version` は、取得したパッケージの `[package] version` が満たすべき条件（書き方は上の「バージョン」）。満たさなければエラー（終了コード 3）。

`version` だけの依存（取得元なし）は、レシピインデックスのライブラリを使う（下の「レシピで既存ライブラリを使う」）。

キーの名前は、取得したパッケージの `[package] name` と同じでなければならない。違えばエラー（終了コード 3）。

- 理由: `<NAME>_API`、公開ヘッダのディレクトリ、ライブラリのファイル名は、パッケージ自身の名前から決まる。別名を許すと、依存する側から見える名前と食い違う。

まだ使えないキー（[設定ファイルの仕様の一覧](manifest.md#未実装の項目)）はエラー（終了コード 3）。`features` と `system` はレシピインデックスの依存にだけ書ける（下の「features（条件付き機能）」「システムライブラリ（Vulkan SDK 等）」）。cuno 形式の依存は、そのパッケージの `[lib] kind` のとおりに使う。

- 理由: shared のパッケージを static として使うには、本体を `<NAME>_API` を空にしてコンパイルし直し、別の名前のライブラリを作る必要がある（MSVC 系では static と import ライブラリのファイル名が同じ）。一つの形に絞る。

依存のパッケージは `[lib]` を持たなければならない。なければエラー（終了コード 3）。依存の実行ファイルとテストはビルドしない。

`path` の相対パスは、それを書いた `Cuno.toml` のディレクトリから解決する。Git・URL の依存の中の `path` は、その取得したソースの中を指す場合だけ使え、外を指せばエラー（終了コード 3）。

`version` は `path` の依存にも確かめる。

依存の `Cuno.toml` は次のように読む。

- エラーは表示して止まる（ルートと同じ）。
- 取得した依存（Git・URL・インデックス）の警告（知らないキーなど）は表示せず、キーの書き間違いもエラーにしない。利用者が直せるファイルではないため。パスで指定した依存（取得した依存の中のものを除く）は利用者のファイルなので、ルートと同じく警告を示し、書き間違いはエラーにする（[設定ファイルの仕様](manifest.md#未知のキー)）。
- 依存の `Cuno.lock` は使わない。グラフ全体の記録はルートの `Cuno.lock` だけ。
- `[[bin]]`・`[test]` は使わない（実行ファイルもテストもビルドしない）。
- `[toolchain.version]` は、ルートが選んだコンパイラに対して確かめ、満たさなければエラー（終了コード 3）。コンパイラの選択には使わない（選ぶのはルート）。

  ```text
  error: `<依存>` needs <コンパイラ> <条件> ([toolchain.version] in <依存の Cuno.toml>), but <コンパイラ> <バージョン> is selected
  ```

### 取得とキャッシュ

取得したソースは、cuno home の `sources/` に置き、すべてのプロジェクトで共有する（[配布の仕様](distribution.md#管理ディレクトリ)）。

- Git: `sources/git/db/<URL のハッシュ>/` にリポジトリ（bare）、`sources/git/co/<URL のハッシュ>/<コミットの先頭 12 桁>/` にそのコミットの中身。URL のハッシュは、書いたとおりの URL の SHA-256 の先頭 16 桁。
- URL: `sources/url/<SHA-256 の先頭 16 桁>/` に展開したもの。SHA-256 は、取得した圧縮ファイルのもの（展開したものではない）。

理由: ディレクトリの名前を短くするのは、大きなライブラリは深いディレクトリを持ち、長いパスの下では Windows の 260 文字の上限で展開に失敗する（#419 で OpenCV が失敗した）。

ディレクトリの名前は先頭の桁だけなので、それぞれの横に、作ったときの完全な値（URL、コミット、SHA-256）を `<ディレクトリ>.id` に書く。使う前に比べ、違う（または `.id` がない）ものは使わずにエラー（終了コード 3）。

```text
error: the cache holds something other than <値> at <ディレクトリ>
help: remove <ディレクトリ> and build again
```

`.id` がなければ、`error:` の行は ``error: the cache holds something with no record of what it is at <ディレクトリ>`` になる。

- 理由: 先頭の桁が同じものは作れる。別のものを、記録したものとして黙って使わない。

Git は、利用者の `git` コマンドで取得する。認証・プロキシ・証明書は、git の設定のとおり。`git` が見つからなければエラー（終了コード 3）で、git を入れるよう案内する。

```text
error: git is needed to fetch `<名前>` from <URL>, but it was not found
```

- git には入力を求めさせない（`GIT_TERMINAL_PROMPT=0`）。認証の入力が要るときは、待たずに取得の失敗になる。
- 別のリポジトリを指す環境変数（`GIT_DIR`、`GIT_WORK_TREE`、`GIT_INDEX_FILE` など）は git に渡さない。
  - 理由: git はフックやエイリアスの中でこれらを設定する。そこから cuno を動かしたとき、取得が利用者自身のリポジトリを書き換えないようにする。
- git の 1 つのコマンドは 1 時間で打ち切り、取得の失敗にする。
  - 理由: 大きなリポジトリの最初の取得はほかのツールの上限（30 秒）より長くかかる。一方、通信が止まったまま待ち続けないよう、上限は残す。
- Git の操作（取得、tag・ブランチからコミットへの解決、取り出し）は `cuno-deps` の 1 か所にまとめる。Rust の git ライブラリに替えるかは未決（下の「未決」）。

URL は cuno の `curl`（[配布の仕様](distribution.md)）で取得して展開する。Windows では `.zip` も `.tar.gz` も Windows の `tar` で展開する。Linux では `.tar.gz` を `PATH` の `tar` で、`.zip` を `PATH` の `unzip` で展開する。`.zip` と `.tar.gz` を扱い、それ以外はエラー（終了コード 3）。どちらかは URL のパス（`?` や `#` より前）の末尾で決める。

```text
error: <URL> is not a .zip or .tar.gz archive
help: cuno reads .zip and .tar.gz archives
```

展開した中に `Cuno.toml` が直下にない場合は、ただ 1 つのディレクトリの中を見る（GitHub の圧縮ファイルの形）。

- Windows では、圧縮ファイルの中のシンボリックリンクを展開しない（ほかのものは展開する）。展開する前に中身を一覧し、シンボリックリンクを除いて展開する（除く名前は、数がいくつでも通るようにファイルで `tar` に渡す）。次の名前のシンボリックリンクは除けないので、何も展開せずにエラー（終了コード 3）。`*`・`?`・`[`・`\` を含むもの（`tar` がパターンとして読む）と、表示できる ASCII 以外の文字を含むもの（Windows の `tar` は一覧をコンソールのコードページで出し、名前のとおりに出さない）。コードページに置き換えの文字がある文字（`é` を `e` と出すなど）は見分けられず、`tar` の展開のエラーになる。Linux と macOS ではシンボリックリンクも展開する。

  ```text
  error: <URL> holds the link <名前>, which cuno cannot leave out on Windows
  help: cuno cannot use this archive on Windows
  ```

  - 理由: Windows の `tar` は、権限がないとシンボリックリンクを作れず、展開のすべてを失敗にする。ライブラリに関係のないシンボリックリンク（tinygltf の `attic/` の中など）で、そのライブラリが使えなくなる。飛ばしたシンボリックリンクをライブラリが使っていれば、そのファイルがないというコンパイルのエラーになる。
- `tar` には、その動きを変える環境変数（`TAR_READER_OPTIONS` など）を渡さない。`tar` は、`..` や絶対パスで展開先の外に書くものを拒む（既定の動き）。
- Linux の `unzip` にも、その動きを変える環境変数（`UNZIP`・`UNZIPOPT`・`ZIPINFO`・`ZIPINFOOPT`）を渡さない。展開する前に中身の名前を一覧し、`..` や絶対パス、ドライブで展開先の外を指す名前があれば、何も展開せずにエラー（終了コード 3）。

  ```text
  error: <URL> holds <名前>, which would be extracted outside its directory
  help: cuno cannot use this archive
  ```

- 取得したものの先頭のバイトが、URL の示す種類（zip は `PK`、gzip は `1f 8b`）でなければエラー（終了コード 3）。`tar` が読めるものでも拒む（ホストによって読めるものが違わないように）。

  ```text
  error: <URL> is not a <種類> archive: what it serves does not start as one
  ```

- 大文字小文字だけが違う名前を 2 つ含む配布物はエラー（終了コード 3）。Windows では片方がもう片方を黙って上書きし、違うプログラムになるため。

  ```text
  error: <URL> holds both <名前 1> and <名前 2>, which Windows cannot tell apart
  ```

- 展開したファイルの更新時刻は、配布物に記録された時刻ではなく、展開した時刻にする（GitHub の配布物はコミットの時刻を持ち、未来の時刻だと毎回ビルドし直すことになるため。Git の依存と同じ扱い）。
- `Cuno.lock` の `sha256` は 64 桁の 16 進数。そうでなければ読めない `Cuno.lock` としてエラー。大文字で書かれていても小文字として読む（`commit` も同じ）。

取得したソースは書き換えない。取り出すファイルは、利用者の改行の設定（`core.autocrlf`）によらず、コミットされたとおりのバイト列にする（リポジトリの `.gitattributes` には従う）。

- 理由: 同じコミットが、マシンや、キャッシュを先に作った設定によって、違うバイト列になる（`#embed` で読むデータが変わる）のを防ぐ。

取得と展開は、同じ場所の一時ディレクトリで行い、終わってから名前を変えて置く。途中で止まったものは使わない。

2 つの cuno が同時に同じものを取得したら、先に置いたほうを使う。1 つのもの（リポジトリ、アーカイブ、CMake などのツール）は、同時に 1 つの cuno だけが取得する（ほかの cuno は待つ）。止まった cuno が待たせ続けることはない。待つ間は、待ち始めに次の行を 1 回だけ出す。

```text
     Waiting for <名前> (<取得元>), which another cuno is fetching
```

1 時間待ってもほかの cuno が離さなければ、エラー（終了コード 3）。

```text
error: another cuno has held <パス>.lock for over an hour
help: stop the other cuno if it is stuck; it lets go when it ends
```

- 理由: cuno home に書けないのではないので、「書けない」のエラーと違う直し方を示す。git の 1 回の実行は 1 時間で打ち切るので、それより長く持ち続ける cuno は、止まっているか、ごく遅い取得の途中にある。

キャッシュに書き込めなければエラー（終了コード 3）。

```text
error: cannot write <パス> in the cuno home: <理由>
help: make the cuno home writable, or set CUNO_HOME to a directory that is
```

cuno home がファイルのロックを取れないファイルシステム（ロックに対応しない NFS など）にあれば、排他を取れないので、取得もレシピのビルドもエラー（終了コード 3）で、何もしない。

```text
error: cannot write <パス>.lock in the cuno home: it cannot be locked here (<理由>)
help: set CUNO_HOME to a directory on a file system that can lock files
```

- 理由: 排他なしで進めると、同時に動いた 2 つの cuno が、壊れたキャッシュを成功として使うおそれがある。

取得するとき、依存ごとに次の行を表示する。

```text
    Fetching <名前> (<取得元>)
```

端末に表示していて `--quiet` でないとき、取得とレシピのビルドの間は、進み具合を最後の行に 1 行で示し、書き換えながら更新する（Cargo の進み具合の行と同じ）。動いているものをすべて並べ、端末の幅で切る。ビルドの間は、この行がビルドの進み具合の行の一部になり、`Building` のあとに棒と手順の件数が付く（[コマンドの仕様](commands.md#形式)）。

```text
    Building [===>                          ] 4/5004: sdl3 [build 120/340], glfw [configure]
    Fetching sdl3 4.2 MiB
```

- 取得は、ダウンロードした量を示す（全体の量は示さない）。
- レシピのビルドは、段階を示す: `configure`（CMake の構成）、`build <済>/<全>`（Ninja が数える件数）、`install`。
- ほかの行を出すときは、進み具合の行を消してから出し、また示す。終われば消す。
- 端末でないとき（CI、リダイレクト）と `--quiet` のときは出さない。ほかの表示は変わらない。
- 理由: SDL3 の初回のビルドは約 2 分かかり、その間 1 行も出ないと止まって見える。

### `Cuno.lock`

パッケージのルート（`Cuno.toml` の隣）に置き、Git にコミットする。cuno が書き、利用者は書かない。

形式は次のとおり。

```toml
# This file is generated by cuno. Do not edit it by hand.
version = 1

[[package]]
name = "app"
version = "0.1.0"
dependencies = ["fmt", "mylib"]

[[package]]
name = "fmt"
version = "1.2.0"
git = "https://github.com/example/fmt.git"
tag = "v1.2.0"
commit = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"

[[package]]
name = "mylib"
version = "1.0.0"
dependencies = ["fmt"]
url = "https://example.com/mylib-1.0.zip"
sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
```

- ルートを含むすべてのパッケージを、名前の順に並べる。`dependencies` は、そのパッケージが直接使う依存の名前（名前の順）で、ないときは書かない。
- Git は `git`、書いてあれば `tag`・`rev`・`branch`、解決した `commit`。URL は `url` と、取得した圧縮ファイルの `sha256`。パスは `path`（ルートからの相対パスを `/` で区切ったもの）だけで、ハッシュもコミットも記録しない（パスの中身は、ビルドがソースとして変更を追う）。
- 取得したソースの中を指すパスの依存は、そのソースの `git`・`tag`・`rev`・`branch`・`commit`（URL なら `url`・`sha256`）と、ソースの中での相対パス `path` を記録する。URL の `path` は展開した直下からの相対パスで、GitHub の配布物が持つ最上位のディレクトリを含む。
  - 理由: 取得したソースは cuno home の中にあり、ルートからの相対パスはマシンごとに変わる。コミットした `Cuno.lock` が人によって変わらないようにする。
- 記録しないもの: コンパイラ、ランタイム、プロファイル、ビルドの設定。
  - 理由: ロックはソースを固定するもので、ビルドの設定ごとに別のロックを持つと、統合も更新も難しくなる。

レシピの依存は、`version` と、取得したソースの `sha256`、レシピを引いたインデックス `index` を記録する。値は cuno のレシピインデックスを指す `"cuno"` で、`[index] path` の手元のインデックスを使っても同じ。

- 理由: どのインデックスから引いたかはマシンごとの設定で、記録に入れるとマシンごとに `Cuno.lock` が書き換わり、`--locked` が失敗する。ソースは `sha256` が固定する。インデックスのバージョンは cuno のバージョンで、記録しない（下の「インデックスとレシピ」）。

インストール済みのものを使う依存（`system = true`）は、見つけたバージョンの `version` と `system = true` を記録する（下の「システムライブラリ（Vulkan SDK 等）」）。features は記録しない（下の「features（条件付き機能）」）。

Git の土台（[設定ファイルの仕様](manifest.md#共有する土台base)）は、`[base]` の表に `git`、`tag`・`rev`・`branch` のうち書いたもの、使った `commit` を記録する。依存の解決で `Cuno.lock` を書き直しても、この記録は残す。

土台を記録した `Cuno.lock` は `version = 4`、システムライブラリを含むものは `version = 3`、レシピの依存を含むものは `version = 2`、どれも含まないものは `version = 1` のまま書く。

- 理由: レシピを使わないプロジェクトは、古い cuno でもそのまま読める。

キーを足すときは `version` を上げる。知らないキーは、捨てずにエラーにする。

`version` が cuno の知るものより新しければエラー（終了コード 3）。消すようには案内しない。

```text
error: Cuno.lock was written by a newer cuno (version <バージョン> of the format)
help: update cuno with cuno self update
```

- 理由: 古い cuno が新しいキーを黙って捨てて書き直すと、記録が失われたまま成功と報告する。

依存のないパッケージには `Cuno.lock` を作らない（あれば、ルートだけの内容に書き換える）。

- 理由: 依存を使わない既存のプロジェクトに、ファイルが増えないようにする。

読めない `Cuno.lock`（TOML として読めない、知らない `version`、40 桁の 16 進数でない `commit`）はエラー（終了コード 3）。`help: remove Cuno.lock to have it written again`。

### いつ取得し、何を使うか

ビルド系のコマンド（`build`・`run`・`check`・`test`）と `lint`・`fetch`・`tree` は、依存を次のとおり決める。

- `Cuno.toml` の依存の書き方（`git`・`url`・`path` と `tag`・`rev`・`branch` を、書いたとおりの文字列で比べる。`version` は比べず、毎回確かめる）が `Cuno.lock` の記録と同じなら、記録どおりのもの（`commit`、`sha256`）を使う。tag やブランチが動いていても追わない。
- 記録がない、または書き方が変わった依存は、取得して解決し、`Cuno.lock` に書く。`Cuno.toml` から消えた依存は `Cuno.lock` から消す。
- ルートや `path` の依存の `[package] version` が変わったときも書き換える。
- 書き換えたときは、変わったパッケージごとに次の 1 行目（消したものは 2 行目）を、ビルドの表示（`Compiling`）の前に表示する。

  ```text
       Locking <名前> v<バージョン>
      Removing <名前> v<バージョン>
  ```

- 表示はどれも状態の行で、`-q` では出さない。

`--locked`（ビルド系、`lint`、`fetch`、`tree`）: `Cuno.lock` を書き換える必要があればエラー（終了コード 3）。CI 用。記録のない依存は、取得する前にエラーにする。

```text
error: Cuno.lock needs to be updated (<理由>), but --locked was given
help: run the command without --locked to update it
```

`<理由>` は、加わる・変わる・消えるパッケージ（`` `fmt` changed `` など）。

`Cuno.lock` は、テキストではなく中身（パッケージとその記録）で比べる。改行コードの違いなど、中身が同じなら書き換えず、`--locked` でもエラーにしない。

`--offline`（同じ）: ネットワークを使わない。キャッシュにないものが要ればエラー（終了コード 3）。記録のない tag・ブランチは、キャッシュにあるリポジトリが最後に取得したときの値で解決する。

```text
error: `<名前>` (<取得元>) is not in the cache, and the network may not be used
help: build without --offline to fetch it
```

依存の解決と取得は、コマンド自身の引数を確かめた後に行う。引数の誤りは、何かを取得する前に示す。

`cuno doctor` は取得しない。キャッシュと `Cuno.lock` にあるものだけを使い、足りなければそう示す。

取得の失敗（ネットワーク、`git` のエラー）は、依存の名前と取得元を示すエラー（終了コード 3）。`git` の出力は、ほかのツールの出力と同じく、そのまま示す。

```text
error: could not fetch `<名前>` from <URL>: `<git のコマンド>` failed
```

続く行に git の出力を示す。リポジトリに書いた tag・rev・ブランチがなければ次のエラー（`rev`・`branch` も同じ形で、そのキーを示す）。

```text
error: <URL> has no tag `<tag>` for `<名前>`
```

取得したパッケージのパスの依存が、取得したソースの外を指していればエラー（終了コード 3）。

```text
error: `dependencies.<依存>` in <ファイル> points at <パス>, outside what was fetched from <URL>
```

依存の書き方やグラフの誤り（取得元がない・2 つ以上、名前の食い違い、`version` を満たさない、`[lib]` がない、取得したソースに `Cuno.toml` がない、扱えない圧縮ファイル）は、どれも終了コード 3 で、依存の名前と、それを書いた `Cuno.toml` を、その行とともに示す。`path` の依存の文言は次のとおり（`<依存>` は `[dependencies]` のキー、`<ファイル>` はそれを書いた `Cuno.toml`）。

```text
error: `dependencies.<依存>` in <ファイル> points at <パス>, which has no Cuno.toml
```

```text
error: `dependencies.<依存>` in <ファイル> points at <パス>, whose package is `<名前>`
help: name it `<名前>` in [dependencies]
```

```text
error: `dependencies.<依存>` in <ファイル> points at <パス>, which has no [lib]
```

```text
error: `dependencies.<依存>` in <ファイル> needs <条件>, but `<依存>` is <バージョン>
```

記録と合わないものは、`Cuno.lock` を書き換えずにエラー（終了コード 3）にする。

- URL: 取得した圧縮ファイルの SHA-256 が `sha256` と違う。

  ```text
  error: <url> no longer matches Cuno.lock (sha256 <記録> expected, <取得したもの> found)
  help: run cuno update <名前> if the change is expected
  ```

- Git: 記録した `commit` を取得できない（リモートから消えた）。`help:` は URL と同じ。

  ```text
  error: commit <commit> of <url> is not in the repository any more
  ```

理由: 記録と違うものを黙って使うと、記録したバージョンと違うコードで成功と報告する。

### 解決

依存の依存も、それぞれの `Cuno.toml` から読み、依存グラフ全体を作る。ワークスペースでは、全メンバーの依存を 1 つのグラフとして解決し、`Cuno.lock` はルートに 1 つ（[設定ファイルの仕様](manifest.md#共有するもの)）。

1 ライブラリ 1 バージョン（上の「バージョン」）: グラフの中で同じ名前の依存は、同じ取得元（URL は書いたとおりの文字列、パスはファイルシステムが同じ場所とするもの）・同じ解決結果（`commit`、`sha256`）でなければならない。違えばエラー（終了コード 3）で、両方を、それを求めたパッケージとともに示す。

```text
error: two different `fmt` are needed: app needs <取得元 1>, mylib needs <取得元 2>
```

Git は、URL に加えて `tag`・`rev`・`branch` も書いたとおりに同じでなければならない（同じコミットを指していても、`tag` と `rev` の書き分けはエラー）。比べるのは取得する前で、同じ依存は 1 度だけ取得する。

- 理由: `Cuno.lock` は名前ごとに 1 つの書き方を記録する。書き分けを許すと、記録と合わない側が毎回取得し直し、`--locked` が常に失敗する。

ルートと同じ名前の依存は、取得元が何であってもエラー（終了コード 3）。

```text
error: `dependencies.<依存>` in <ファイル> names the package being built
```

ルートのディレクトリを指す `path` も同じくエラー（終了コード 3）。

```text
error: `dependencies.<依存>` in <ファイル> points at <パス>, the package being built
```

名前を小文字にし `-` を `_` にすると同じになる 2 つのパッケージ（`my-lib` と `my_lib`）は、グラフに同時に置けない。片方がもう片方の依存でも同じ。エラー（終了コード 3）。

```text
error: `dependencies.<依存>` in <ファイル> cannot be in one build with `<名前>`: their names differ only in case or in `-` and `_`
```

- 理由: `<NAME>_API`、名前空間、Windows のディレクトリ名がぶつかる。

循環はエラー（終了コード 3）。その循環を示す。

### 依存とともにビルドする

依存のパッケージは、ルートと同じビルドで、ルートの出力先の中にビルドする（オブジェクトは `obj/<依存の名前>/`、ライブラリは [プロジェクト構成の仕様](project-layout.md#ライブラリ) のとおり）。依存の依存から順に。

依存のコンパイルには、次の設定を使う。

- 依存自身の `Cuno.toml` から: `[package]` の `c-std`・`cxx-std`、`[build]`・`[platform.<OS>.build]`（OS はルートのターゲット）・`[build.<コンパイラ>]`（ルートが選んだコンパイラ）の `defines`・`include-dirs`・`warnings`・`warnings-as-errors`・`flags`・`links`・`lib-dirs`・`link-flags`、`[lib]`。
- ルートから: コンパイラ、プロファイル（`opt-level`・`debug-info`・`debug-assertions`・`lto`）、`runtime`・`exceptions`・`rtti`・`linker`。
  - 理由: `linker` 以外は、バイナリの互換性を決める。依存ごとに違うと、リンクできないか、黙って誤動作する（#419）。
  - 理由: `linker` は、依存の `shared` のライブラリもルートのプログラムの一部としてリンクするため。依存が書いた `linker` は警告せずに使わない（互換性を決めないので、下の警告の対象にしない）。
- ルートの `defines`・`include-dirs`・`flags` などは、依存には渡さない。依存と共有したい定義は、ワークスペースのプロファイル（`[workspace.profile.<名前>.build]`）に書く。依存がルートと同じワークスペースのメンバーなら、それはその依存の層でもあるので、依存のビルドにも重なる（[設定ファイルの仕様](manifest.md#受け継ぐ設定)）。ワークスペースの外の依存には重ならない。
- 依存が、使う層のどこかで `runtime`・`exceptions`・`rtti` にルートと違う値を書いていれば、無視したことを警告する。比べるのは、依存とルートそれぞれの、プロファイルの外の層（`[build]` と、ルートのターゲットの `[platform.<OS>.build]`）で決まる値（ルートが書いていなければ既定値）。ルートが `[profile.<名前>.build]` で変える値とは比べない。

  ```text
  warning: <依存> sets `<キー> = <依存の値>`, which the build of <ルート> overrides with <ルートの値>
  ```

- 依存の `[profile.*]`（`[profile.<名前>.build]` を含む）は使わず、あれば次の警告を示す。

  ```text
  warning: <依存> has [profile.<名前>], which a dependency's build does not use
  ```

依存する側のコンパイルでは、次のようにする。

- インクルードパスに、依存（依存の依存を含む）の公開ヘッダのディレクトリを、`src/` と自身の公開ヘッダの後、同梱ヘッダの前に加える。依存の `src/` は加えない。
  - レシピインデックスのライブラリ（レシピからビルドしたものとインストール済みのもの）の公開ヘッダのディレクトリは、システムヘッダとして加える（[ビルドの仕様](build.md#設定とフラグの対応)）。利用者の警告の設定、`warnings-as-errors`、clang-tidy の指摘は、その中のヘッダには当たらない。cuno 形式の依存（`path`・`git`・`url`）は、これまでどおりのインクルードパス。
  - 理由: cuno 形式でない作者のヘッダで、利用者は直せない。Windows SDK や標準ライブラリのヘッダがシステムヘッダとして扱われるのと揃える。
  - ただし、`exceptions` か `rtti` が `false` のパッケージでは、通常のインクルードパスに加える。
    - 理由: システムヘッダの中では、MSVC・clang・clang-cl が例外や RTTI を使うコードを止めない（clang はコンパイラ自身の規則で、フラグでは戻せない）。ビルドが通り、実行時に落ちる（[ビルドの仕様](build.md#設定とフラグの対応) の、`exceptions = false`・`rtti = false` でビルドを止める保証が崩れる）。
  - ヘッダの中のマクロを利用者のコードで展開したときの警告と、ヘッダ自身の `#pragma` による警告の扱いは、コンパイラによって違う。
- 依存（依存の依存を含む）ごとに `<NAME>_API` を定義する。shared の依存は `__declspec(dllimport)`、static と header-only の依存は空。レシピインデックスのライブラリには定義しない。
  - 理由: そのヘッダは cuno の `<NAME>_API` の約束を使わない。定義すると、利用者のプログラムの同じ名前とぶつかる。

依存する側のリンクでは、次のようにする。

- static の依存はそのライブラリのファイルを、shared の依存はその import ライブラリを、パスで渡す（`links` は使わない）。依存する側を先に、それが使う依存をその後に並べる（GCC の `ld` は、後に並んだものから未解決のシンボルを探す）。
- 依存の `links` と `lib-dirs` も渡す（静的ライブラリが使うシステムのライブラリ）。
- C++ を含む依存のライブラリ（static でも shared でも。依存の依存を含む）をリンクするときは、C だけのパッケージでも C++ のドライバでリンクする。GCC と Linux・macOS の clang ではドライバが `g++`・`clang++` になり、`runtime` の行も C++ のものになる（[ビルドの仕様](build.md#リンク)）。
  - Windows の MSVC・clang-cl・clang では、オブジェクト自身が必要なランタイムを指定しているので、ドライバは変わらない。
- 同じ static の依存を、shared の依存と、それに依存する側の両方が使うと、そのライブラリは DLL と実行ファイルの両方に取り込まれ、グローバル変数などの状態が 2 つになる。1 つにしたいときは、そのライブラリを shared にする。
- これらのファイルは同じビルドの手順が作るので、変われば依存する側はリンクし直す（#430 のように、追われない道を通らない）。

依存のコンパイルやリンクに失敗したときは、``could not compile `<依存>` `` のように依存の名前を示す。

shared の依存の DLL は、ルートと同じ出力先のプロファイルのディレクトリに置かれるので、実行ファイルの横にある。`cuno test` は、テストの実行ファイルを動かすとき、Windows ではこのディレクトリを `PATH` の先頭に加える（テストの実行ファイルは別のディレクトリにあるため）。Linux では `.so` が同じディレクトリにあり、テストの実行ファイルは rpath でそこを探すので、何も加えない（[ビルドの仕様](build.md#リンク)）。

`compile_commands.json`、`cuno lint`、`cuno doctor` は、ビルドと同じ依存のインクルードパスと定義を使う。依存のソースは `cuno fmt` / `cuno lint` の対象にしない（パッケージのコードではない）。

## リンク方式

既定は**静的リンク**。依存ごとに `link` で変更できる。

```toml
[dependencies]
ffmpeg = { version = "7.1", link = "dynamic" }   # リンク方式（static / dynamic）
```

| 値 | 意味 |
|---|---|
| `static` | 静的リンク。依存を実行ファイルに取り込む。既定値 |
| `dynamic` | 動的リンク。依存を DLL / 共有ライブラリとして実行時に読み込む |

**ライセンス**: cuno は依存のライセンスを表示する。LGPL（FFmpeg 等）のように、静的リンクで配布すると問題になりうる場合は警告する。

- ライセンスは SPDX の式で、cuno 形式のパッケージは `[package] license`、レシピは `license` に書く。書かれていなければ表示も警告もしない。
- 表示は `cuno tree` の各行の末尾（[コマンドの仕様](commands.md#cuno-tree)）。

ビルド系コマンド（`build`・`run`・`check`・`test`・`lint`）は、ビルドする依存ごとに次の場合に警告する。ビルドは止めない。

- LGPL（`LGPL-` で始まる識別子）の依存を静的にリンクするとき（static のレシピと、`kind = "static"` の cuno 形式のパッケージ）。

  ```text
  warning: `<名前>` is under <ライセンス> and is linked statically; distributing the program carries obligations under that license
  help: check what <ライセンス> asks of a program that links it statically
  ```

- GPL か AGPL（`GPL-`・`AGPL-` で始まる識別子）の依存をリンクするとき（リンクの仕方によらない）。

  ```text
  warning: `<名前>` is under <ライセンス>, which extends to a program distributed with it
  help: check what <ライセンス> asks of a program that links it
  ```

- 式が `OR` で別のライセンスを選べるとき（選べるもののどれかが上のどちらにも当たらないとき）は警告しない。選べるものがすべて当たれば、`OR` の組み合わせ（`LGPL-2.1-only OR GPL-3.0-only` を静的にリンクするなど）でも警告する（選べるものがすべて GPL のときだけ GPL の警告、ほかは LGPL の警告）。
- `WITH` で例外の付いた識別子（`GPL-2.0-or-later WITH GCC-exception-3.1` など）と、例外を名前に含む SPDX の非推奨の識別子（`GPL-2.0-with-autoconf-exception`・`GPL-2.0-with-bison-exception`・`GPL-2.0-with-classpath-exception`・`GPL-2.0-with-font-exception`・`GPL-2.0-with-GCC-exception`・`GPL-3.0-with-autoconf-exception`・`GPL-3.0-with-GCC-exception`）は当たらない。
- 識別子と演算子は大文字小文字を区別しない。
- SPDX の式として読めないもの（識別子に使えない文字を含む、括弧の対応が取れない、入れ子が 64 段を超える）は、そのことを警告する。

  ```text
  warning: cannot read the license of `<名前>` (<ライセンス>) as an SPDX expression
  help: check what it asks of a program yourself
  ```

  - 理由: 書き損じた GPL を、黙って見逃さないため。

理由: 静的リンクした LGPL のライブラリは、利用者が差し替えられる形での配布が求められ、GPL はプログラム全体に及ぶ。どちらもビルドは成功し、配布する段になって初めて問題になる。ライセンスの書かれていない依存を警告すると、自作のパッケージのたびに警告が出る。

## レシピで既存ライブラリを使う

### 書き方

`Cuno.toml` には名前とバージョンの条件（と features）だけを書く。取得元の URL やビルドの方法は書かない。

```toml
[dependencies]
sdl3 = "3.4"
```

取得元とビルドの方法はインデックスのレシピから引き、選んだバージョンとソースのチェックサムを `Cuno.lock` に記録する。

### インデックスとレシピ

インデックスは、cuno のリポジトリの `crates/cuno-deps/index/` に置く（全クレートを crates.io に公開するため、埋め込むクレートの中に置く）。利用者は触らない。利用者が増えたら、別の Git リポジトリに切り離すと考えている。`Cuno.lock` にはインデックスの場所を書かず、切り離しても記録が変わらないようにする。

cuno はインデックスを実行ファイルに同梱し（cuno のビルド時に埋め込む）、取得しない。インデックスのバージョンは cuno のバージョンで、`Cuno.lock` には書かない。新しいライブラリは cuno の更新で届く。`[upstream]` のレシピの新しいバージョンは、上流のタグから届く（下記）。

- 理由: インデックスを読むのにネットワークは要らず、中身は cuno 本体と同じリリースの検証を通る。ソースは `sha256`（`[upstream]` のバージョンは `Cuno.lock` の記録）が固定し、レシピのビルドの方法が cuno のバージョンで変わっても、ビルドのキー（下の「ビルド」）が変わるので古いビルドを使い回さない。
- `[index] path` は、同梱のインデックスの代わりに手元のディレクトリを読む。

1 ライブラリ 1 ファイル（`<名前の先頭 2 文字>/<名前>.toml`）。ビルドの方法を 1 回書き、バージョンの見つけ方を次のどちらかで書く。

- **タグから見つける**（`[upstream]`）: 上流の Git リポジトリ、リリースのタグの形、配布物の URL の型を書く。バージョンはレシピに並べず、上流のタグにあるバージョンをすべて使える。

  ```toml
  [upstream]
  git = "https://github.com/glfw/glfw"      # タグを一覧にするリポジトリ
  tag-pattern = "{version}"                 # リリースのタグの形（"v{version}"、"release-{version}" など）
  url-pattern = "https://github.com/glfw/glfw/releases/download/{tag}/glfw-{tag}.zip"
  verified = "3.5.1"                        # 同梱の条件（下記）を確かめたバージョン
  verified-sha256 = "ea79bc5feffc254c87291980c2d0bce9acebb68c4983b79f961dcd2cb8a611a0"
  ```

  - タグの一覧は `git ls-remote --tags <git>` で得る。`tag-pattern` の `{version}` の部分がバージョンとして読めるタグだけを使い、`3.4` のように 2 つの部分しかないものは `3.4.0` と読む。プレリリースのバージョン（`3.5.0-rc1` など）は、`@` や条件で指定しない限り選ばない。`git` が空か `-` で始まれば、レシピを読むときのエラー（終了コード 3）。
  - `url-pattern` の `{tag}` には、選んだバージョンのタグを、上流が書いたとおりに入れる（`3.4.0` を選べば、タグ `3.4`）。`{version}` にはバージョンを入れる。
  - 理由: 上流が新しいバージョンを出しても、インデックスを直さずに使える。Git のタグは、GitHub 以外のリポジトリでも、回数の制限なく一覧にできる。
  - `verified` を書くときは、そのバージョンのアーカイブの SHA-256 を `verified-sha256` に書く（片方だけならレシピを読むときのエラー、終了コード 3）。そのバージョンを取得するときは、`Cuno.lock` に記録がなくても、この値と比べる（違えば `[[version]]` のバージョンと同じエラー）。`Cuno.lock` がそのバージョンを別の SHA-256 で記録していても、エラー（終了コード 3）。

    ```text
    error: `<名前>` v<バージョン> is recorded in Cuno.lock with sha256 <記録>, but cuno verified it as <レシピの値>
    help: run cuno update <名前> to fetch it again
    ```

    - 理由: ほかのバージョンは初めての取得の中身をそのまま記録するので、上流のアーカイブがすり替えられていても気づけない。少なくとも確かめたバージョンは、初めての取得でも、すでに記録した後でも、すり替えを見つける。
- **バージョンを並べる**（`[[version]]`）: バージョンごとに、上流の配布物の URL と SHA-256 を並べる。タグを付けないライブラリ（stb など）に使う。バージョンによって設定が違うときは、そのバージョンの中で上書きする。
  - バージョンの番号がないライブラリは、取り込むコミットのアーカイブを URL にし、バージョンをそのコミットの日付（コミットした日時の UTC での日付）で `0.0.<年月日>` と書く（2026-11-19 のコミットなら `0.0.20261119`）。
    - 理由: `0.0.x` の条件は、そのバージョンだけを意味する（Cargo と同じ）。互換の約束がないライブラリが、利用者の知らないうちに別のコミットに変わらない。日付なので、どのバージョンが新しいかが読める。

1 つのレシピには、`[upstream]` と `[[version]]` のどちらか一方だけを書く（両方ならレシピを読むときのエラー、終了コード 3）。

ソースは上流の配布物を使う。cuno はソースを預からない（預かる公開パッケージサービスは未実装）。取得したソースは SHA-256 を比べ、違えばエラー（終了コード 3）。何もビルドしない。`[upstream]` のレシピのバージョンは、初めて取得したときの SHA-256 を `Cuno.lock` に記録し、以後はそれと比べる（`url` の依存と同じ）。

利用者の `config.toml` の `[index] path` で、手元のディレクトリをインデックスとして使える（レシピを作って確かめるため）。

バージョンは、そのライブラリのバージョン（`[upstream]` なら上流のタグにあるバージョン、`[[version]]` なら並べたバージョン）のうち、依存グラフの中でそのライブラリに付いたすべての条件を満たす最も新しいもの。`Cuno.lock` の記録がすべてを満たしていれば、それを使う。すべてを満たすバージョンがなければエラー（終了コード 3）で、条件を付けた依存を示す。

`[upstream]` のレシピでは、上流のタグを一覧にするのはバージョンを選ぶときと、記録したバージョンのソースを取得し直すときだけ（`cuno add`、条件を満たす記録が `Cuno.lock` にないとき、`cuno update`、取得済みのソースがないとき）。記録が条件を満たし、ソースも取得済みなら、上流に問い合わせない。取得し直すときにタグを探すのは、上流のタグの書き方（`3.4`）がバージョン（`3.4.0`）から決まらないため。バージョンを選ぶ必要があるのに `--offline` なら、エラー（終了コード 3）。

```text
error: `<名前>` needs a version chosen from upstream, which --offline does not allow
help: build once without --offline, or run cuno fetch
```

タグを一覧にできなければ（ネットワーク、リポジトリがない）、git の出力を添えてエラー（終了コード 3）。

```text
error: cannot list the releases of `<名前>` at <git>: <git の出力>
```

```text
error: `<名前>` is needed as <条件> by <依存>, as <条件> by <依存>, and no version in the recipe index meets them all
help: change one of these requirements
```

レシピは `license` に、ライブラリのライセンスを SPDX の式で書ける（上の「リンク方式」）。

cuno に同梱するレシピは、次を満たすものにする。どのライブラリをいつ足すかは [ロードマップ](../roadmap.md#レシピの候補) に書く。

- Windows と Linux で、その OS で cuno が扱うすべてのコンパイラ（Windows では MSVC・Clang・clang-cl・GCC、Linux では GCC・Clang）で、`cuno add <名前>` → `cuno run` が通る。macOS では確かめない。レシピを足す PR で、OS とコンパイラの組み合わせそれぞれで手で確かめ、`examples/` に使い方の例を 1 つ置く。`[upstream]` のレシピは、確かめたバージョンを `verified` に、そのアーカイブの SHA-256 を `verified-sha256` に書く。それより新しいバージョンも使えるが、確かめてはおらず、警告もしない。
  - 確かめるバージョンは、レシピを足す（または確かめ直す）ときの上流の最も新しいリリース（プレリリースを除く）。OS とコンパイラの組み合わせそれぞれで `cuno add <名前>@=<バージョン>` → `cuno run` を通し、`verified-sha256` には、そのバージョンのアーカイブを `url-pattern` から取得して計算した値を書く。`verified` は cuno が確かめたバージョンの記録で、利用者がそのバージョンを使うかどうかによらない。上流が新しいバージョンを出しても書き換えず、確かめ直したときだけ書き換える。
  - 理由: どのコンパイラも同じに扱う（[設計原則 5](../concept.md#5-主要コンパイラをすべて平等に扱う)）。実際のソースからのビルドは時間がかかり、ネットワークにも左右されるので、CI では走らせない。後から壊れたときや、確かめていないバージョンがビルドできないときは、利用者の手元で読めるエラーとして見つかる。macOS は確かめない。すべてのプラットフォームを同等にサポートし続けるのは 1 人の保守では難しいので、Windows と Linux のサポートを主に強め、手元で速く確かめられる範囲で検証を回す（macOS は CI での実行が要る）。macOS で壊れていれば、同じく読めるエラーとして見つかる。
- 許容的なライセンス（MIT・BSD・Zlib・Apache-2.0・BSL-1.0 など）のものを先にする。LGPL・GPL のライブラリは、上の「リンク方式」の警告を出したうえで、足す理由を issue に書いたときだけ同梱する。

レシピは、`name` がファイルの名前と同じで、`links`（リンクするライブラリ）を 1 つ以上挙げ（ヘッダだけのものは除く。下記）、同じバージョンを 2 度書かない。`options`（CMake の設定）には、`CMAKE_` か `CUNO_` で始まるものを書けない（大文字小文字を問わない）。ただし `CMAKE_POLICY_VERSION_MINIMUM` は書ける。そうでないレシピはエラー（終了コード 3）。

- 理由: `CMAKE_` の設定はコンパイラ・フラグ・構成・インストール先を変えられ、cuno が渡したもの（下の「ビルド」）を上書きすると、パッケージと違う設定でビルドされても気づけない。`CMAKE_POLICY_VERSION_MINIMUM` は、古い CMake を求めるライブラリを CMake 4 でビルドするために要る。同じバージョンが 2 つあると、ビルドのたびに選ばれるものが変わりうる。

ライブラリの名前が OS ごとに違うときは、`[platform.<OS>]`（`windows` / `linux` / `macos`）に `links` を書く。その OS では、トップレベルの `links` の代わりに、この表の `links` をリンクする。

```toml
name = "glfw"
kind = "shared"
build-system = "cmake"
links = ["glfw"]

[platform.windows]
links = ["glfw3dll"]
```

- `[platform.<OS>]` に書けるのは `links` だけで、空にはできない。ほかの OS の名前は、レシピを読むときのエラー（終了コード 3）。
- 理由: CMake のビルドが OS ごとに違う名前のライブラリを作ることがある（GLFW は、共有ライブラリの import ライブラリを Windows では `glfw3dll`、Linux と macOS では `glfw` と名付ける）。OS の名前は、`Cuno.toml` の `[platform.<OS>.build]` のうち、cuno がビルドできるターゲットの OS のもの（`windows`・`linux`・`macos`）を使う。どの表を使うかは、`[system.<OS>]` も含めて、ルートのターゲットの OS で決まる（`Cuno.toml` の `[platform.<OS>.build]` と同じ）。
- `[platform.<OS>]` は、レシピからビルドするライブラリと、ヘッダだけのライブラリ（その OS で要るシステムのライブラリ。下の「ヘッダだけのライブラリ」）のためのもの。インストール済みのライブラリ（`system = true`）には効かず、その OS ごとの `links` は `[system.<OS>]` に書く（下の「システムライブラリ」）。

ヘッダだけのライブラリは、`kind = "header-only"` と、アーカイブの中のヘッダのディレクトリ `include`（例: `include = "src"`）で書く。何もビルドしない。リンクするのは、`[platform.<OS>]` の `links` に書いた、その OS のシステムのライブラリだけ（リンカがいつもの場所から見つける）。展開したアーカイブの `include` のディレクトリを、ほかのレシピのライブラリと同じく、依存する側のコンパイルにシステムヘッダとして渡す（`compile_commands.json` にも書く）。

```toml
name = "entt"
kind = "header-only"
include = "src"
license = "MIT"

[[version]]
version = "3.15.0"
url = "https://github.com/skypjack/EnTT/archive/refs/tags/v3.15.0.tar.gz"
sha256 = "..."
```

- ヘッダだけのレシピには、`build-system`・`links`・`options`・`features`・`[system]` を書けない。`[platform.<OS>]` は書ける（stb は、`pow` を使うので Linux で `m` をリンクする。C++ のプロジェクトは標準ライブラリが引き込むが、C のプロジェクトはしない）。`include` は、アーカイブの中を指す相対パス（空・絶対パス・`..` を含むものは書けない）で、`.` はアーカイブの直下を指す（ヘッダが直下にある stb など）。違えばレシピを読むときのエラー（終了コード 3）。ヘッダだけでないレシピは `include` を書けない。
- 展開したアーカイブに `include` のディレクトリがなければエラー（終了コード 3）。
- CMake と Ninja は取得しない。ビルドのキーと cuno home のビルドのディレクトリも作らない。
- `cuno tree` の表示とライセンスの警告は、ヘッダだけの cuno 形式のパッケージと同じ（静的にリンクするものとは数えないので LGPL は警告せず、GPL と AGPL は警告する。上の「リンク方式」）。
- 理由: ヘッダだけのライブラリには、ビルドすることがない。CMake を使わないので、CMake のビルドを持たないライブラリ（stb など）も書ける。代わりに、インストールの時にヘッダを生成するライブラリは書けない（その場合は、ヘッダが見つからないコンパイルのエラーになる）。

上流にビルドの仕組みがないライブラリ（Dear ImGui・tinygltf など）は、`build-system = "sources"` と、アーカイブの中のソースの一覧 `sources` で書く。cuno がそのソースを、自分のコンパイラで静的ライブラリにする。

```toml
name = "imgui"
kind = "static"
build-system = "sources"
sources = ["imgui.cpp", "imgui_draw.cpp", "imgui_tables.cpp", "imgui_widgets.cpp", "imgui_demo.cpp"]
include = "."
license = "MIT"

[features.glfw]
sources = ["backends/imgui_impl_glfw.cpp"]
include = "backends"
dependencies = { glfw = "3" }
```

- cuno 形式の static の依存と同じに、ルートと同じビルドで、ルートの出力先の中にビルドする（上の「依存とともにビルドする」）。コンパイラ・プロファイル・`runtime`・`exceptions`・`rtti` はルートのもの。規格は各言語の既定（[設定ファイルの仕様](manifest.md#package)）で、警告は `warnings = "default"`。CMake と Ninja は取得せず、cuno home のビルドのキーも作らない。
  - 理由: ソースが数個で、cuno 自身のコンパイルなら、パッケージと違う設定でビルドされることが起こりえない。ビルドのやり直しの判定も、cuno 形式の依存と同じものを使える。
- `include` は、依存する側に公開ヘッダのディレクトリとして渡すもの（ヘッダだけのレシピと同じ書き方。システムヘッダとして渡すのもほかのレシピと同じ）。ライブラリ自身のコンパイルにも渡す。
- `sources` は、アーカイブの中を指す相対パス（空・絶対パス・`..` を含むものは書けない）で、拡張子が C か C++ のソース（[プロジェクト構成の仕様](project-layout.md#対象ファイル)）のもの。区切りは `/` で、`\` は書けない。空にはできない。大文字と小文字だけが違う 2 つ（Windows では同じファイル）も書けない。違えばレシピを読むときのエラー（終了コード 3）。展開したアーカイブにないファイルを挙げていれば、エラー（終了コード 3）。
- `links` は、ヘッダだけのレシピと同じく、その OS のシステムのライブラリを `[platform.<OS>]` にだけ書ける（ライブラリ自身は cuno がリンクする）。`kind` は `static` だけ。`options` と `[system]` は書けない。違えばレシピを読むときのエラー（終了コード 3）。
- `defines` は、ライブラリ自身のコンパイルにだけ渡すプリプロセッサ定義（`Cuno.toml` の `[build] defines` と同じ書き方。`NAME` か `NAME=value`）。依存する側には渡さない。次のものは、レシピを読むときのエラー（終了コード 3）。`NAME` が C の識別子でないもの、値に制御文字（改行など）を含むもの（コンパイラは行の終わりで値を黙って切る）、そのライブラリの `<NAME>_API`（cuno が後から定義して上書きする）、1 つの名前に違う値を書いたもの（コンパイラは黙って後のほうを使う）。`build-system = "sources"` でないレシピは書けない。
  - 理由: tinygltf は、ファイルを読む関数を `TINYGLTF3_ENABLE_FS` を定義してコンパイルしたときだけ持つ。ヘッダの宣言は定義によらないので、依存する側に渡す必要はない。
- `[features.<名前>]` には、CMake の設定の代わりに、その feature で足す `sources`・`include`（1 つ）・`dependencies` を書く。`dependencies` は、ほかのレシピへの依存で、名前とバージョンの条件（`Cuno.toml` の `[dependencies]` の、バージョンだけの書き方か、インストール済みのものを使う `{ version = "1", system = true }`。Vulkan のように、インストール済みのものしか使えないライブラリのため）。2 つの feature が同じライブラリに違う条件を書けば、レシピを読むときのエラー（終了コード 3）。有効な feature の依存は、ライブラリの依存として、ほかの依存と同じく解決し、ビルドし、`Cuno.lock` に記録する。依存のヘッダは、ライブラリ自身のコンパイルに渡す。依存する側が、その依存のヘッダ（バックエンドのヘッダが読む `<GLFW/glfw3.h>` など）を自分で使うなら、その依存を自分の `[dependencies]` にも書く（ほかの依存の依存と同じ）。
  - 理由: バックエンドのように、使うかどうかで要るソースもほかのライブラリも変わるものを、1 つのレシピで選べる。依存を feature の中だけに書けるのは、今それを使うレシピが feature の中で使うため。

エラーは次のとおり（どれも終了コード 3）。

| 場合 | メッセージ |
|---|---|
| レシピがない | ``error: the recipe index has no recipe for `<名前>` `` |
| 条件を満たすバージョンがない | ``error: the recipe index has no version of `<名前>` matching <条件>`` |
| ソースの SHA-256 が違う | ``error: the source of `<名前>` v<バージョン> from <URL> does not match the recipe's sha256`` |
| ヘッダだけのレシピか `build-system = "sources"` のレシピ（feature のものを含む）の `include` のディレクトリが、展開したアーカイブにない | ``error: the source of `<名前>` v<バージョン> has no directory <include>, which its recipe names as include`` |
| `build-system = "sources"` のレシピの `sources` のファイルが、展開したアーカイブにない | ``error: the source of `<名前>` v<バージョン> has no file <パス>, which its recipe lists in sources`` |

レシピに Lua は要らない。SDL3 は CMake の設定だけで書けることを確かめた。レシピで書けないものが現れたら、Lua の逃げ道（#489）を設計する。

### ビルド

ビルドシステムは CMake。CMake と Ninja は、cuno がバージョンを固定し、初めて要るときに公式の配布物を取得して（SHA-256 を比べる）cuno home に置く。インストール済みのものは使わない。配布物は OS ごとに違い、Linux では CMake の `linux-x86_64.tar.gz` と Ninja の `ninja-linux.zip`、macOS では CMake の `macos-universal.tar.gz` と Ninja の `ninja-mac.zip` を使う。

- 取得するのは、ビルドするコマンド（`build`・`check`・`run`・`test`・`lint`）と `cuno fetch` だけ。`cuno tree` などグラフを読むだけのコマンドは取得しない。
- 理由: マシンごとに CMake のバージョンが違うと、同じレシピでも結果が変わる。利用者が CMake を入れる必要もない（[コンセプト](../concept.md)）。

パッケージと同じコンパイラ（種類とバージョン）と同じランタイム（Windows では `/MD`・`/MT` など）でビルドする。Windows では、clang と clang-cl に cuno のコンパイルと同じターゲット（`x86_64-pc-windows-msvc`）を渡し、GCC は cuno のリンクと同じく GCC 自身のランタイムを静的にリンクする（`-static`）。

- 理由: GCC の既定では、C++ の DLL が `libstdc++-6.dll` などに依存し、実行ファイルの横にないため、ビルドは成功しても実行時に別のバージョンを読んで壊れるか起動しない（[ビルドの仕様](build.md#設定とフラグの対応)）。

Windows の GCC（MinGW）では、`shared` のレシピのライブラリは、cuno の import ライブラリの名前（`lib<名前>.dll.a`）でリンクする。インストールがその名前のファイルを作らなければ、GNU の `ld` が `-l<名前>` で探す順（`<名前>.dll.a`・`lib<名前>.a`・`<名前>.lib`・`lib<名前>.lib`・`lib<名前>.dll`・`<名前>.dll`）で `lib` にある最初のものを、`lib<名前>.dll.a` としてコピーする。どれもなければエラー（`CMake installed no ..., which the recipe's links names`）。

- 理由: import ライブラリの名前はライブラリが決め、MinGW では揃っていない（GLFW は `libglfw3dll.a`）。`ld` が自分で選ぶものと同じものをリンクし、そのあとの計画（プロジェクトへのコピーと、最新かどうかの判定）は名前が 1 つに決まっている今のままにする。
- `lib<名前>.a` が静的ライブラリでも、`ld` と同じくそれをコピーしてリンクする（`ld` も `-l<名前>` でそれを取る）。

Linux では、ターゲットも `-static` も渡さない（cuno のリンクと同じく、glibc を静的にリンクしない。[ビルドの仕様](build.md#設定とフラグの対応)）。Linux でも、cuno のビルドと同じく、静的ライブラリは位置独立なコードにし（`-fPIC`）、`runtime = "static"` なら C++ と GCC のランタイムを取り込む（`-static-libgcc -static-libstdc++`）。コンパイラは、cuno が選んだものと同じバージョンの C++ ドライバを使う（`clang-18` なら `clang++-18`）。

- 理由: どれかが違うと、レシピのライブラリを共有ライブラリのパッケージにリンクできないか、cuno が選んだものと違うランタイムやコンパイラでビルドしたものを、成功と報告して使う。

macOS では、Linux と同じくターゲットを渡さず、静的ライブラリは位置独立にする。CMake には、cuno のビルドと同じ SDK（`CMAKE_OSX_SYSROOT`）と arm64（`CMAKE_OSX_ARCHITECTURES`）を渡す。動く最低の macOS のバージョンは、cuno のビルドと同じくコンパイラの既定に任せる（[ツールチェーンの仕様](toolchain.md#macos)）。`runtime = "static"` は、cuno のビルドと同じく macOS ではエラー。`shared` のレシピの `.dylib` は、CMake の既定の `@rpath/` の install name のまま、実行ファイルの横に置く。

- 理由: SDK と CPU を CMake の推測に任せると、cuno のビルドと違う SDK や CPU 向けに作ったものを、成功と報告して使いうる。

ルートのパッケージのプロファイルに `sanitize`（[ビルドの仕様](build.md#サニタイザ)）があれば、レシピのライブラリも同じサニタイザでビルドする。フラグは、cuno が書く CMake のファイルを `CMAKE_PROJECT_INCLUDE` でレシピのプロジェクトに読ませ、`add_compile_options`（C と C++ だけ）と `add_link_options` で、レシピ自身のターゲットに付ける。リンクには、CMake がドライバ（clang・GCC）でリンクするときはそのサニタイザのフラグを、clang-cl では、CMake が lld-link で直接リンクするので、AddressSanitizer のライブラリとランタイムの thunk を名前で付ける（MSVC の `link.exe` はオブジェクトから見つける）。サニタイザはビルドの鍵に入り、サニタイザのあるビルドとないビルドは別に持つ。

- 理由（ファイルで渡す）: `CMAKE_C_FLAGS` などで渡すと、CMake の構成時の確かめ（`try_compile`・`try_run`）もサニタイザ付きでビルドされ、Windows の clang では実行時ライブラリの DLL が見つからず、Linux ではリークの検出で、確かめの結果が変わる（成功と報告して、違う構成でビルドする）。レシピが自分の `CMakeLists.txt` で `CMAKE_C_FLAGS` を設定すると、サニタイザも消える。
- Linux の clang では、未定義のシンボルを許さないリンク（`-Wl,--no-undefined`・`-z defs`）をする共有ライブラリのレシピは、サニタイザ付きではリンクできないことがある（clang は共有ライブラリにサニタイザの実行時ライブラリをリンクしないため。#945）。

- 理由: サニタイザのないライブラリは、そのコードの誤りを報告しない。MSVC では、AddressSanitizer を付けた C++ のコードと付けないものは、標準ライブラリの注記（`annotate_string` など）が合わずリンクできない（`LNK2038`）。

CMake（configure・ビルド・インストール）には、利用者の環境変数のうち、ビルドするものを変えうるものを渡さない（名前の大文字・小文字は区別しない）。

- `CMAKE_` で始まるもの、`_ROOT` か `_DIR` で終わるもの（`find_package` が探す `<パッケージ>_ROOT`・`<パッケージ>_DIR`）、`PKG_CONFIG` で始まるもの。
- `ASM` で始まるもの（アセンブラとそのフラグ。`ASM_MASM`・`ASM_MASMFLAGS`・`ASM_NASM` など方言ごとのものを含む）。
- コンパイラとフラグ: `CC`・`CXX`・`CFLAGS`・`CXXFLAGS`・`CPPFLAGS`・`LDFLAGS`・`RC`・`RCFLAGS`、ほかの言語の `OBJC`・`OBJCFLAGS`・`OBJCXX`・`OBJCXXFLAGS`・`CUDACXX`・`CUDAFLAGS`・`CUDAHOSTCXX`・`CUDAARCHS`・`HIPCXX`・`HIPFLAGS`・`HIPHOSTCXX`・`HIPARCHS`・`ISPC`・`ISPCFLAGS`・`SYCLCXX`・`SYCLFLAGS`・`ACPP_TARGETS`・`HIPSYCL_TARGETS`・`SWIFTC`・`CSFLAGS`・`FC`・`FFLAGS`。ml64 が自分で読むオプション `ML`。
- `DESTDIR`・`VERBOSE`・`MAKEFLAGS`。
- CMake のパッケージレジストリ（ユーザーとシステム）も使わせない（`CMAKE_FIND_USE_PACKAGE_REGISTRY` と `CMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY` を `OFF`）。

理由: レシピが意図したものではなく、マシンにあるライブラリやフラグでビルドされても気づけない。`PATH` は渡す（CMake はリソースコンパイラなどを `PATH` から探すため）。そのため、`PATH` にあるディレクトリの近くのライブラリを `find_package` が見つけることは防がない。

設定が変わって configure をやり直すときは、前のビルドとインストールの中身を消してから始める。

- 理由: 前のバージョンやコンパイラが置いたヘッダや DLL が残ると、今のバージョンにないヘッダでもビルドが通る。

`cuno check` と `cuno lint` も、レシピの依存はビルドする（ヘッダがインストールでできるため）。

構成は、プロファイルによらず常に最適化とデバッグ情報（CMake の `RelWithDebInfo`）。

- 理由: 1 回のビルドを `dev` と `release` で共有でき、デバッガでライブラリの中も追える。代償として、ライブラリの中の assert は `dev` でも効かない。

レシピが挙げるヘッダのディレクトリ、リンクするライブラリ、DLL を依存として使う。DLL の置き場所は cuno 形式の shared の依存と同じ（上の「依存とともにビルドする」）。

表示は cuno 形式の依存と同じ。取得元は `index` と示す（`Compiling <名前> v<バージョン> (index)`、`cuno tree` も同じ）。CMake の初回の取得は `Fetching CMake <バージョン>` の行を出す。

CMake の configure・ビルド・インストールのどれかが失敗すると、その出力を示し、ビルドの失敗と同じエラー（終了コード 1）。

```text
error: could not compile `<名前>`
```

CMake と Ninja を取得できなければエラー（終了コード 3）。

ビルドした結果は cuno home に置き、プロジェクトをまたいで、また `cuno clean` の後も使い回す（下の「バイナリキャッシュ」）。キーは、ビルドに渡すものすべて: CMake の configure に渡す引数すべて（レシピの `options`、ソースの場所（SHA-256 を含む）、コンパイラの場所とバージョン、ランタイム、サニタイザ、Ninja の場所（バージョンを含む）など）と、cuno が CMake に読み込ませるファイルの中身、それに引数にならないもの（レシピの `kind` と `links`、バージョン、features、コンパイラの環境（`INCLUDE`・`LIB`・`LIBPATH` など、ビルドの記録が比べるもの）、CMake の場所（バージョンを含む））。

- 理由: キーに入らない設定があると、違う設定でビルドしたものを黙って使う。SDL3 の初回のビルドは約 2 分（ほとんどが CMake の configure）で、プロジェクトごとに払わせない。
- 理由（引数からキーを作る）: CMake に渡すものを cuno が増やしても、キーに入れ忘れることがない。cuno のバージョンが変わって渡すものが変われば、キーも変わり、ビルドし直す。
- 置き場所は `builds/<名前>-<バージョン>-<キーの先頭 16 桁>/`（その中に `build/` と `install/`）。キーの全文をその横の `.id` に書き、違えば使わずにビルドし直す（先頭の桁が同じ別のものを使わない）。
- ビルドするマシンが Windows のとき、ビルドするディレクトリ（`builds/<名前>-<バージョン>-<キーの先頭 16 桁>/build`）の絶対パスが 150 文字を超えるなら、何もコンパイルする前にエラー（終了コード 3）にする。長さは UTF-16 の単位で数える。

  ```text
  error: the build of `<名前>` would be in <ディレクトリ>, which is <数> characters, longer than a CMake build can use
  help: set CUNO_HOME to a shorter directory
  ```

  - 理由: CMake は、ビルドするディレクトリの下に、ライブラリのソースの置き方に応じた深さのパスを作り、オブジェクトのパスが 250 文字を超えると失敗する（SDL3 では、ディレクトリの下で最も深いもので 91 文字）。途中まで進んでから、理由の分からない形で失敗するので、ライブラリの側に 100 文字を残して先に止める。既定の cuno home なら約 70 文字。これより深いパスを作るライブラリは、CMake のエラーで失敗する。
- プロジェクトは、cuno home のインストールを出力先ディレクトリの `recipes/<名前>/` にコピーして使う（ヘッダ、ライブラリ、DLL）。コピーする前にそこを空にする。
- 同じものを 2 つの cuno が同時にビルドしようとすると、後のものは先のものが終わるまで待つ。待つ間は次の行を出す。

  ```text
  Waiting for <名前> v<バージョン>, which another cuno is building
  ```

## features（条件付き機能）

cargo と同じ仕組み。

```toml
[dependencies]
sdl3 = { version = "3.2", features = ["audio", "vulkan"] }
```

レシピは、`[features.<名前>]` に、その feature で足すビルドの設定（CMake の設定）を書く。`build-system = "sources"` のレシピは、代わりに足すソースと依存を書く（上の「インデックスとレシピ」）。

```toml
[features.vulkan]
SDL_VULKAN = "ON"
```

- 書ける設定は `[options]` と同じ（`CMAKE_`・`CUNO_` で始まるものは書けない）。有効な feature の設定を、`[options]` とバージョンごとの `options` の後に重ねる。
- 2 つの feature が同じ設定に違う値を書くレシピは、読むときにエラー（終了コード 3）。両方を有効にしたときの値が決まらないため。

`features` は、レシピインデックスの依存（`version` だけで書いたもの）にだけ書ける。`path`・`git`・`url` の依存に書くとエラー（終了コード 3）。

レシピにない feature を求めるとエラー（終了コード 3）。

```text
error: the recipe of `<名前>` has no feature `<feature>`
help: its features: <一覧>
```

feature のないレシピでは、`help:` の行は `help: it has none`。

グラフの中で、同じライブラリに複数のパッケージが features を求めたときは、そのすべて（和）を有効にして 1 回ビルドする。

- 理由: ライブラリは 1 つのバージョンを 1 回ビルドする（上の「バージョン」）。feature は機能を足すものなので、求めていない feature が入っても、求めたパッケージは動く。

既定で有効な feature（Cargo の `default`）はない。依存の `default-features` は、まだ使えないものとしてエラー。

- 理由: レシピの `[options]` が基本の設定で、features はそこに足すだけ。後から足しても、今の `Cuno.toml` は変わらない。

有効な features は、ビルドのキー（上の「ビルド」）に入る。`Cuno.lock` には記録しない（`Cuno.toml` から決まる）。`cuno tree` は、有効な features を `sdl3 v3.4.22 (index) [audio, vulkan]` のように示す。

## システムライブラリ（Vulkan SDK 等）

既定は、再現性のためにレシピからソースビルドする。

`system` で、インストール済みのものを使うかを指定できる。

```toml
[dependencies]
vulkan = { version = "1.4", system = true }   # インストール済みのものを使うか（true / false）
```

| 値 | 意味 |
|---|---|
| `true` | インストール済みのものを使う（`VULKAN_SDK` 等の環境変数から検出） |
| `false` | レシピからソースビルドする。既定値 |

レシピは、`[system]` に、インストール済みのものの見つけ方を書く。

```toml
[system]
env = "VULKAN_SDK"     # インストール先を示す環境変数
include = "Include"    # ヘッダのディレクトリ（インストール先からの相対パス）
lib = "Lib"            # ライブラリのディレクトリ（同じ）
version = "directory"  # バージョンの読み方
```

`version` の値:

| 値 | 意味 |
|---|---|
| `directory` | インストール先のディレクトリの名前の、先頭の 3 つの数をバージョンとする（`C:\VulkanSDK\1.4.341.1` なら `1.4.341`） |
| `header` | ヘッダの中のマクロの値をバージョンとする。ヘッダとマクロは `version-header`（`include` の中のパス）と `version-macro` に書く。値は `1.4.341` の形の文字列か、Vulkan の `VK_MAKE_API_VERSION(0, 1, 4, VK_HEADER_VERSION)` の形（最初の引数を除く 3 つをバージョンとする）。引数がマクロの名前なら、同じヘッダのその `#define` の数を読む。コメントの中の `#define` は読まず、同じマクロが 2 回以上定義されていれば（`#if` の枝ごとの定義など）どれとも決めずに読めないものとする。読めなければ、下の「バージョンを読めない」エラー |

- 理由: `header` を設けるのは、Linux ではディストリビューションのパッケージが `/usr` に入れ、バージョンを名前に持つディレクトリがないため。ヘッダはどの入れ方でもあり、バージョンを書いている。

リンクするライブラリは `links`（ソースビルドと同じ）。DLL はコピーしない（ドライバや OS が置いたものを読む）。

`system = true` で使うときは、次のとおり。

- 環境変数がないか、指すディレクトリがなければエラー（終了コード 3）。

  ```text
  error: `<名前>` is to be the installed one, but <環境変数> is not set
  help: install <名前>, or set <環境変数> to where it is
  ```

  指すディレクトリがないときは、`error:` の行は ``..., but <環境変数> names <パス>, which does not exist`` になる。

- バージョンを読めないか、`version` の条件を満たさなければエラー（終了コード 3）。

  ```text
  error: the installed `<名前>` at <パス> is <バージョン>, which does not meet <条件>
  ```

  読めないときは ``error: cannot read the version of the installed `<名前>` from <パス>``。

- `Cuno.lock` には、インストール済みを使うことと、見つけたバージョンを記録する。バージョンが変われば `Cuno.lock` も変わる（`--locked` ではエラー）。
- インストール先のパスはコンパイルとリンクのコマンドに現れ、ヘッダとライブラリはビルドの記録が比べるので、別のインストールに替えればビルドし直す。
  - 理由: インストール先がビルドの判定に入らないと、SDK を替えても前のビルドを使い、成功と報告する。
- `cuno tree` は `vulkan v1.4.341 (system)` と示す。

`[system]` のないレシピに `system = true` を書くとエラー（終了コード 3）。

```text
error: the recipe of `<名前>` does not say how to find an installed one
help: remove system = true to build it from source
```

`[[version]]` のないレシピ（Vulkan のように、ソースからビルドできないもの）は、`system = true` でしか使えない。書かなければエラー（終了コード 3）。

```text
error: `<名前>` cannot be built from source
help: write <名前> = { version = "<条件>", system = true }
```

- 理由: `Cuno.toml` を読めば、マシンに入っているものに頼っていると分かるように。
- `cuno add <名前>` は、このレシピでは、インストール済みのバージョンで `<名前> = { version = "<バージョン>", system = true }` を書く。インストールされていなければ、上の `system = true` のエラーと同じ。

レシピは、OS ごとに見つけ方を変えられる。`[system.linux]` のように OS の名前（`windows` / `linux` / `macos`）の表を書けば、その OS ではそれを使う。OS の表がなければ `[system]` を使う。

`links` も `[system.<OS>]` の中に書け、書けばその OS ではそれをリンクする（Vulkan は Windows では `vulkan-1`、Linux では `vulkan`）。Linux で環境変数がなければ、`/usr` をインストール先として探す。このとき、ライブラリは `lib` に加えて、ディストリビューションが使う `lib/x86_64-linux-gnu`（Debian・Ubuntu）と `lib64`（Fedora など）からも探し、見つけたものをビルドの記録が比べる。

- 理由: ライブラリがどこにあってもリンクはできるが、記録が比べなければ、入れ替えても前のビルドを使い、成功と報告する。

macOS には、Linux の `/usr` のような既定のインストール先を置かない。環境変数がなければエラー（終了コード 3）。

- 理由: macOS には OS が管理するライブラリの置き場所がない。Homebrew の場所を既定にすると、入れ方によって選ばれるものが変わる（LLVM の道具を `PATH` だけから探すのと同じ。[ツールチェーンの仕様](toolchain.md#macos)）。

macOS と Linux では、環境変数で指したインストール済みのライブラリの `lib` のディレクトリを、それをリンクする実行ファイルと共有ライブラリの rpath（Linux では RUNPATH）にも足す（`-Xlinker -rpath -Xlinker <ディレクトリ>`）。実行時には、ライブラリをインストール先から読む。足すのはインストール済みのライブラリの `lib` だけで、`lib-dirs` に書いたディレクトリは足さない。Linux で環境変数がなく `/usr` から見つけたときも足さない（`/usr` のライブラリはシステムが最初から探す）。

- 理由: cuno が足す rpath は実行ファイルの横（macOS は `@executable_path`、Linux は `$ORIGIN`）だけなので、足さないとビルドは成功しても起動時に止まる。macOS では、Vulkan SDK の `libvulkan.1.dylib` のようにインストール名が `@rpath/` で始まるライブラリを dyld が読めない（Vulkan SDK 1.4.363 で確認）。Linux では、システムが探さないディレクトリのライブラリを動的リンカが見つけない（Ubuntu 24.04 の GCC 13 で確認）。
- Linux で、システムにも同じ名前のライブラリ（ディストリビューションの `libvulkan.so.1` など）があっても、環境変数で指したほうを読む。RUNPATH はシステムの場所より先に探される。
- 実行ファイルにはインストール先の絶対パスが入る。別のマシンで動かすには、同じ場所に同じものが入っている必要がある。

`/usr/include` はコンパイラが最初から探す場所なので、ヘッダのディレクトリとしてコンパイルのコマンドに渡さない（渡すと、C++ の標準ライブラリのヘッダが壊れる）。

バージョンの読み方（`version`）も OS の表に書け、Vulkan は Linux と macOS では `header` で `vulkan/vulkan_core.h` の `VK_HEADER_VERSION_COMPLETE` を読む（macOS の Vulkan SDK の `VULKAN_SDK` は `<バージョン>/macOS` を指し、バージョンがディレクトリの名前にないため）。

`[system]` の `env` は空にできない。`include` と `lib` は、インストール先の中を指す相対パス（空・絶対パス・`..` を含むものは書けない）。違えばレシピを読むときのエラー（終了コード 3）。

環境変数の値が相対パスなら、cuno を実行したディレクトリからのものとして読む。今のドライブによって指す場所が変わる値（Windows の `C:1.4.300` や `\VulkanSDK`）はエラー（終了コード 3）で、何もしない。

```text
error: <変数> is `<値>`, which depends on the current drive
help: set <変数> to an absolute path, or a path relative to the current directory
```

- 理由: ほかのパス（`CUNO_TARGET_DIR` など）と同じ扱いにする。黙って読むと、そのドライブの今のディレクトリにある別のバージョンの SDK を使い、ビルドは成功したと報告する。

インストール先に `include` か `lib` のディレクトリがなければエラー（終了コード 3）。

```text
error: the installed `<名前>` at <パス> has no <ディレクトリ>
help: set <環境変数> to where <名前> is installed
```

バージョンは、数字だけの 3 つ以上の部分（`.` で区切る）から読む。`v1.4.341`、`1.4`、`1.2.3-rc1` などからは読めない。

`system = true` の依存には `features` を書けない（エラー、終了コード 3）。インストール済みのものは、そのビルドの設定を選べないため。

グラフの中で、同じライブラリをインストール済みで使う依存と、レシピからビルドする依存があればエラー（終了コード 3）。順は先に見つけたものから。

```text
error: two different `<名前>` are needed: <依存> needs the installed one, <依存> needs it built from its recipe
help: write system = true in both, or in neither
```

- 理由: ライブラリは 1 つ（上の「バージョン」）。どちらかに黙って揃えると、先に見つけた依存によって結果が変わる。

インストール済みのものは、それを使うすべての依存の `version` の条件を満たさなければならない。満たさない依存があれば、その依存の位置で、上の ``error: the installed `<名前>` at <パス> is <バージョン>, which does not meet <条件>``。

## vendor（依存をリポジトリに置く）

`cuno vendor` は、取得する依存のソースをプロジェクトの `vendor/` にコピーし、プロジェクトの `.cuno/config.toml` に `[vendor] dir = "vendor"` を書く（[コマンドの仕様](commands.md#cuno-vendor)）。`vendor/`・`.cuno/config.toml`・`Cuno.lock` をコミットすれば、ほかのマシンでも依存を取得せずにビルドできる。

- `.cuno/config.toml` が Git に無視されていれば（`cuno new` の `.gitignore` は `.cuno/` を無視する）、警告する。Git がなければ確かめない。確かめる git は取得と同じ扱いで動かす（上の「取得とキャッシュ」）。

  ```text
  warning: .cuno/config.toml is ignored by Git, so a clone will fetch its dependencies rather than use vendor/
  help: commit it with git add -f .cuno/config.toml
  ```

コピーするもの: `git`・`url` の cuno 形式のパッケージと、レシピからビルドするライブラリのソース。`vendor/<名前>-<バージョン>/` に置く。`path` の依存とインストール済みのもの（`system = true`）はコピーしない。CMake と Ninja はコピーしない（それぞれのマシンの cuno home に置く。`cuno fetch` で取得できる）。

- 理由: リポジトリを小さく保ち、OS に依らない形にする。ツールはマシンごとに一度取得すれば足りる。
- ソースの中の `.git`・`.gitignore`・`.gitattributes` はコピーしない。`vendor/.gitattributes` に `* -text` を書き、Git に改行を変換させない。
  - 理由: コピーしたソースの Git の設定が利用者のリポジトリの中で効き、ファイルがコミットされなかったり、改行が変わって書き換えと見なされたりする。ビルドには使わない。
- シンボリックリンクやジャンクションを含むソースはコピーせずエラー（終了コード 3）。

  ```text
  error: cannot vendor <パス>, which is a link
  ```

`[vendor] dir` が設定されていれば、ビルド系コマンドは依存を取得せず、`Cuno.lock` が記録するバージョンを `vendor/<名前>-<バージョン>/` から使う。`Cuno.lock` はそのまま使う（`vendor/` の中身とは比べない）。

- そこにない依存はエラー（終了コード 3）。`Cuno.lock` に書いたとおりの記録がなければ、`error:` の行は ``error: `<名前>` is not in vendor/ as Cuno.toml writes it`` になる。

  ```text
  error: `<名前>` v<バージョン> is not in vendor/
  help: run cuno vendor to copy it
  ```

- `cuno add`・`cuno remove`・`cuno update` は `[vendor]` によらず取得して `Cuno.toml` と `Cuno.lock` を書く。そのあとのビルドは、`cuno vendor` をもう一度実行するまで上のエラーになる。

`vendor/` の中のソースは書き換えてよく、ビルドは書き換えたソースを使う（変更はビルドが追う）。レシピのライブラリは、`vendor/` のソースからビルドするとき、ビルドのキーにその場所を含める（cuno home の、取得したソースのビルドを使わない）。

- 理由: vendor したコードに手を入れるのはよくあることで、それを拒むと、`path` の依存に書き換えることを強いる。

`cuno vendor` をもう一度実行すると、`Cuno.lock` のとおりにコピーし直す。バージョンが同じでも取得元（コミット、SHA-256）が変わっていればコピーし直す。

- 書き換えられたコピーがあれば、何も取得せず何も上書きせずにエラー（終了コード 3）。

  ```text
  error: vendor/<名前>-<バージョン> has changes cuno vendor would overwrite
  help: move the changes elsewhere, or remove vendor/<名前>-<バージョン>
  ```

- `vendor/` の中の、cuno vendor がコピーしたのでないディレクトリ（記録のないもの）には触らずエラー（終了コード 3）。

  ```text
  error: vendor/<名前> was not made by cuno vendor
  help: move it out of vendor/
  ```

- コピーは一時的な名前で作り終えてから置き換え、使われなくなったコピーはすべてコピーし終えてから消す。途中で失敗しても、作りかけのコピーは残さない。
- 書き換えは、コピーしたときに `vendor/<名前>-<バージョン>/.cuno-vendor` に記録した取得元と、各ファイルのパスと SHA-256 と比べて見つける（足したファイル、消したファイルも書き換え）。
  - 理由: 使われなくなった依存は元のソースが手元にないことがあり、取得し直して比べることができない。

## バイナリキャッシュ

- ビルド済みの依存をマシン内でキャッシュし、プロジェクト間で再利用する。
- チーム・CI での共有キャッシュは未実装。

## 未決

- Git の取得を、`git` コマンドから Rust の git ライブラリ（Cargo の libgit2 に当たるもの）に替えるか。git のない環境や、cuno が認証を扱う必要が出たときに決める
- ライセンス警告の判定ルール
- インデックスを切り離した後の取得・更新と、レシピの形式のバージョン
- cuno home にたまったレシピのビルド（`builds/`）を消す手段
