# ニュース

cuno のリリースと記事です。新しいものから並べています。

- ![cuno 0.9.0](../../../assets/news/thumbnail.svg) [cuno 0.9.0](cuno-0-9-0.md) 2026-12-31 `リリース`\
  コンパイラ、標準ライブラリ、サニタイザ、clang-tidy がすでに持っている検査を、`Cuno.toml` の 1 行で使えるようになりました。実行時の強化、ThreadSanitizer、名前で選ぶコーディングルールが加わりました。`-v` で手順を実行した理由がわかり、失敗したときは失敗したコマンドが表示されます。
- ![cuno 0.8.0](../../../assets/news/thumbnail.svg) [cuno 0.8.0](cuno-0-8-0.md) 2026-12-27 `リリース`\
  cuno のビルドが Ninja に並ぶ速さになりました。なぜ Ninja を使わず、自分のビルドエンジンを持つのかもお話しします。MSVC のインクリメンタルリンク、Linux のリンカの選択、ビルドの進み具合の表示、低い優先度でのビルドも加わりました。
- ![cuno のビルドエンジンと Ninja](../../../assets/news/build-engine-and-ninja/engine.svg) [cuno のビルドエンジンと Ninja](build-engine-and-ninja.md) 2026-12-25 `記事`\
  0.8.0 の開発の途中の報告です。cuno のエンジンを Ninja と同じ速さにするために試したこと、速くなったことと代わりに失ったもの、やめたことを、実験の結果とともにお話しします。
- ![cuno 0.7.0](../../../assets/news/thumbnail.svg) [cuno 0.7.0](cuno-0-7-0.md) 2026-12-18 `リリース`\
  GoogleTest、Catch2、doctest のテストが `cuno test` で動くようになり、テストには時間制限が付きました。サニタイザとカバレッジはプロファイルの 1 行で使え、`cuno bench` でベンチマークも測れます。
- ![cuno 0.6.0](../../../assets/news/thumbnail.svg) [cuno 0.6.0](cuno-0-6-0.md) 2026-12-15 `リリース`\
  複数のパッケージをまとめてビルドするワークスペースと、Visual Studio と VS Code との連携が加わりました。プリコンパイルヘッダ、ユニティビルド、独自のプロファイル、`[alias]` も使えます。
- ![cuno 0.5.0](../../../assets/news/thumbnail.svg) [cuno 0.5.0](cuno-0-5-0.md) 2026-12-09 `リリース`\
  いよいよ Linux と macOS でも、Windows と同じように cuno が動くようになりました。レシピインデックスには GLFW、Box2D、glm、stb、EnTT の 5 つのライブラリが加わりました。
- ![cuno 0.4.0](../../../assets/news/thumbnail.svg) [cuno 0.4.0](cuno-0-4-0.md) 2026-12-06 `リリース`\
  すでにある C/C++ のライブラリを、`cuno add` の 1 行で使えるようになりました。`cuno add sdl3` と `cuno run` だけで、SDL3 を CMake でビルドして動かします。レシピインデックス、ライセンスの表示、`cuno vendor`、カスタムルールも加わりました。
- ![cuno 0.3.0](../../../assets/news/thumbnail.svg) [cuno 0.3.0](cuno-0-3-0.md) 2026-12-01 `リリース`\
  パッケージがライブラリになり、ほかのパッケージに依存できるようになりました。依存先は手元のディレクトリ、Git、URL のどれでもよく、ハッシュ値は cuno が調べて `Cuno.lock` に記録します。
- ![cuno 0.2.0](../../../assets/news/thumbnail.svg) [cuno 0.2.0](cuno-0-2-0.md) 2026-11-29 `リリース`\
  GCC が MSVC と clang の仲間に加わりました。PowerShell の 1 行でインストールでき、`cuno self update` で cuno 自身を更新できます。`cuno init` と `cuno toolchain` も加わりました。
- ![cuno 0.1.0](../../../assets/news/thumbnail.svg) [cuno 0.1.0](cuno-0-1-0.md) 2026-11-26 `リリース`\
  cuno の最初のリリースです。1 つの `cuno.toml` で、C/C++ のビルド、実行、テスト、整形、静的解析までを動かします。なぜ cuno を作るのか、何を目指すのかもお話しします。
