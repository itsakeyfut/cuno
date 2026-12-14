# vendor

依存のソースをリポジトリに置いて（vendor）、取得もネットワークもなしでビルドしたいときは、`cuno vendor` を 1 回実行するだけです。このページでは、その使い方と、vendor したソースとの付き合い方を紹介します。

## 依存をリポジトリに写す

これまでは、Git のサブモジュールで `third_party/` に置き、CMake から読み込んでいたかもしれません。

```sh
git submodule add https://github.com/g-truc/glm.git third_party/glm
```

```cmake
add_subdirectory(third_party/glm)
target_link_libraries(app PRIVATE glm::glm)
```

cuno では、`Cuno.toml` に書いた依存がそのまま写せます。

```sh
cuno vendor
```

```text
   Vendoring glm v1.0.3 (index)
warning: .cuno/config.toml is ignored by Git, so a clone will fetch its dependencies rather than use vendor/
help: commit it with git add -f .cuno/config.toml
```

`cuno vendor` は、依存を取得して、そのソースを `vendor/<名前>-<版>/` に写し、`.cuno/config.toml` に次の行を書きます（[コマンドの仕様](../specs/commands.md#cuno-vendor)、[依存ライブラリの仕様](../specs/dependencies.md#vendor依存をリポジトリに置く)）。

```toml
[vendor]
dir = "vendor"
```

これがあると、ビルドは依存を取得せず、`Cuno.lock` に記録された版を `vendor/` から使います。`Cuno.toml` の書き方も、ビルドのコマンドも変わりません。

## コミットするもの

ほかのマシンでも取得なしでビルドするには、次の 3 つをコミットします（[依存ライブラリの仕様](../specs/dependencies.md#vendor依存をリポジトリに置く)）。

- `vendor/`
- `Cuno.lock`
- `.cuno/config.toml`

`cuno new` が書く `.gitignore` は `.cuno/` を無視するので、`.cuno/config.toml` はそのままではコミットされません。上の警告は、その足し忘れを防ぐためのものです。`git add -f .cuno/config.toml` で足します。

```sh
git add vendor Cuno.lock
git add -f .cuno/config.toml
```

## 写すもの、写さないもの

| 依存 | 写すか |
|---|---|
| Git と URL の cuno のパッケージ | 写す |
| レシピからビルドするライブラリ | ソースを写す |
| `path` の依存 | 写さない（もとからリポジトリの中か、手元にあるため） |
| インストール済みのもの（`system = true`） | 写さない |
| レシピのビルドに使う CMake と Ninja | 写さない。マシンごとに cuno の管理ディレクトリに置く |

（[依存ライブラリの仕様](../specs/dependencies.md#vendor依存をリポジトリに置く)）

- 写したソースの中の `.git`、`.gitignore`、`.gitattributes` は写しません。`vendor/.gitattributes` に `* -text` を書き、Git が改行を書き換えないようにします。
- CMake と Ninja は、ネットワークのあるうちに `cuno fetch` で取得しておけます（[コマンドの仕様](../specs/commands.md#cuno-fetch)）。

## vendor したソースを直す

ライブラリにちょっとした修正を入れたいときは？ `vendor/` の中のソースをそのまま書き換えてかまいません。ビルドは書き換えたソースを使い、書き換えたファイルを読むものだけをビルドし直します（[依存ライブラリの仕様](../specs/dependencies.md#vendor依存をリポジトリに置く)）。

手で写した `third_party/` では、どこに手を入れたかが分からなくなりがちです。cuno は、書き換えた写しを黙って上書きしません。書き換えた写しがあるときに `cuno vendor` をもう一度実行すると、上書きせずにエラーになります（終了コード 3）。

```text
error: vendor/glm-1.0.3 has changes cuno vendor would overwrite
help: move the changes elsewhere, or remove vendor/glm-1.0.3
```

cuno は、写したときに記録したファイルの中身と比べて、書き換えを見つけます。足したファイルや消したファイルも書き換えとみなします。

## 依存を変えたとき

`cuno add`、`cuno remove`、`cuno update` は、vendor していても取得して `Cuno.toml` と `Cuno.lock` を書き換えます。そのあと `cuno vendor` をもう一度実行するまで、ビルドは次のエラーになります。古い写しのまま、気づかずにビルドしてしまうことはありません（[依存ライブラリの仕様](../specs/dependencies.md#vendor依存をリポジトリに置く)）。

```text
error: `glm` v1.0.2 is not in vendor/
 --> Cuno.toml:7:1
help: run cuno vendor to copy it
```

`cuno vendor` は `Cuno.lock` のとおりに写し直し、使われなくなった写しを消します。使われなくなった写しでも、書き換えてあれば消さずに、上の「上書きしない」エラーになります。残したい変更を移すか、その写しを自分で消してから、もう一度実行します。`vendor/` の中に、`cuno vendor` が写したのではないディレクトリがあれば、触らずにエラーにします。

## vendor しないでオフラインで作業する

依存をリポジトリに置かず、手元のマシンでだけオフラインで作業したいなら、vendor は要りません。次の 2 つで足ります（[依存ライブラリとレシピ](dependencies.md)）。

```sh
cuno fetch            # ネットワークのあるうちに、依存を取得する
cuno build --offline  # ネットワークを使わずにビルドする
```

## 予定

- ビルドした依存を、チームや CI で共有するキャッシュ: 予定（時期未定、[依存ライブラリの仕様](../specs/dependencies.md#バイナリキャッシュ)）。
