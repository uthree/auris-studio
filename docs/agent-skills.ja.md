<a id="agent-skills"></a>
# エージェントスキル

[English](agent-skills.md)

<a id="auris-composition-skill"></a>
## Auris の作曲スキル

`auris-composition` は、歌詞のあるオリジナル曲やゲーム／映像向けの音楽を作る際に、コーディングエージェントが Auris Studio を使う場面と手順を示します。既定ではライブデスクトップ MCP（[`auris-mcp --live`](live-mcp.md)）を優先し、`live_launch` で Auris Studio の GUI ウィンドウを立ち上げてリアルタイムに編集・試聴・Undo できるようにしたうえで、GUI を使えない環境では保存済みファイル MCP やヘッドレス CLI へフォールバックします。[歌声ワークフロー](../skills/auris-composition/references/vocals.md)では、歌詞とメロディーの開発、声の選択、CLI／MCPでの合成、曲全体のカバレッジ確認を説明します。スキルはデスクトップアプリとは別に配布され、アプリをインストールまたは更新するものではありません。

スキルは内蔵エージェントと同じ FreeHand＋Auris 固有要点の方針を採り、過度なフェーズ縛りを外してメロディー作成・編曲・音色・ミキサー調整を柔軟に行き来し、音声入力対応モデルでは `listen` で聴きながら仕上げます。作成済みのメロディーと歌詞は保護されます。スキルのリファレンスが扱うのは Auris の操作方法で、作曲・編曲の細かな技法は [composition techniques](composition-techniques.md) にあり、インストール済みのビルドの `search_documentation` で必要なときに引けます。

Codex の全プロジェクトで使う場合は、`skills` CLI でインストールします。

```sh
npx skills add uthree/auris-studio --skill auris-composition -a codex -g -y
```

一つのプロジェクトだけで使う場合は、そのプロジェクトのディレクトリで `-g` を外して実行します。

```sh
npx skills add uthree/auris-studio --skill auris-composition -a codex -y
```

インストール済みのスキルの一覧表示と更新には、次のコマンドを使います。

```sh
npx skills list -g
npx skills update auris-composition -g -y
```

`skills` CLI のバージョンによっては対話形式の確認が表示される場合があります。対象のエージェントやインストール先を選びたいときは `-y` を外してください。スキルの原本は、このリポジトリの `skills/auris-composition/` にあります。インストール後は `$auris-composition` と指定して明示的に呼び出すこともできます。

<a id="auris-sound-design-skill"></a>
## Auris の効果音スキル

`auris-sound-design` は、ゲームや映像の効果音と環境音を Auris Studio で作る手順をコーディングエージェントに示します。対象は打撃音、風切り音、足音、UI の音、魔法、武器、爆発、ループする環境音で、依頼が求めるときはレトロな8ビットの効果音も作ります。感覚ではなく、出来事の物理から理詰めで作ります。作風で音源（ライセンスの分かる録音、プロジェクトの Workspace にスクリプトとして書く物理モデル、Auris の音源、レトロな Sound Effects）を選び、材質・大きさ・速さから数値を決め、納品前に `sound_design` の測定でその数値を確かめます。技法は [sound design techniques](sound-design-techniques.md) にあり、`search_documentation` で引けます。ツールの呼び出し方はスキルの[ワークフローのリファレンス](../skills/auris-sound-design/references/workflow.md)にあります。

```sh
npx skills add uthree/auris-studio --skill auris-sound-design -a codex -g -y
```

インストール、一覧表示、更新は `auris-composition` と同じです。MCP では `manual` と `mix` のツールグループを使います。

<a id="auris-runtime-prerequisite"></a>
## Auris 本体の準備

[リリースページ](https://github.com/uthree/auris-studio/releases)から Auris Studio を別途インストールするか、ソースからビルドしてください。スキルが提供するのはエージェント向けの手順だけです。`auris`、`auris-mcp`、SoundFont ライブラリ、デスクトップアプリは含まれません。画面を使わずに CLI を操作する前に、`auris --help` が動くことを確認してください。`auris` が PATH にない場合、macOS では `/Applications/Auris Studio.app/Contents/MacOS/auris` または `~/Applications/Auris Studio.app/Contents/MacOS/auris`、Windows では `%LOCALAPPDATA%\Programs\Auris Studio\auris.exe` を使います。`auris-mcp` も同じディレクトリにあります。MCP を使う場合は、`auris mcp setup` を一度実行するとインストール済みの外部エージェント（Codex・Claude Desktop・Antigravity・OpenCode・T3 Code）へ `auris-live`（`auris-mcp --live`）を一括登録・修復できます（またはホストの MCP 設定から `auris-mcp --live` を起動できるよう設定してください）。スキルは不足している実行ファイルを自動ではインストールしません。見つからない場合はリリースページから導入してください。

<a id="mcp-composition-group"></a>
## MCP のツールグループ

`auris-mcp` は通常、基本的な読み取り専用の探索・ヘルプツールを公開します。`AURIS_MCP_TOOL_GROUPS` でツールを制限している場合は、自動作曲には `composition`、ノート単位の編集には `manual` を有効にしてください。エージェントがルーティングの変更や納品用音声のノーマライズを行う場合は、`mix` も追加します。

```text
AURIS_MCP_TOOL_GROUPS=composition,manual,mix
```

歌声を合成する曲では、`vocals`も有効にしてください（例：`composition,manual,mix,vocals`）。選択したバックエンドには、インストール済みの歌声または設定済みで稼働中のVOICEVOX Engineが必要です。スキルは音声モデルをインストールしたり、不足しているサービスを自動起動したりしません。

Windows では、別のターミナルだけでなく、MCP サーバーのプロセス設定に環境変数を指定してください。macOS/Linux では、`auris-mcp` を起動する環境で変数をエクスポートします。変更後はサーバーを再起動してください。`all` は全グループを有効にします。作曲と納品だけを扱う場合は、上記のグループに絞れます。無効なグループはツールの結果に表示されます。エージェントは使えないツールを推測せず、設定を直してください。
