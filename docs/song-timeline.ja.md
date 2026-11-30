<a id="song-timeline"></a>
# 曲のタイムライン

[English](song-timeline.md)

曲の中で何がいつ起こるかを秒で書き出します。MVの編集点を曲に合わせるためのものです。

```bash
auris timeline Song.auris --fps 60 --audio Song.wav      # Song.timeline.json
auris timeline Song.auris -o Song.srt                    # 字幕
auris timeline Song.auris -o Song.lrc                    # 歌詞
```

エージェントは同じ機能を `export_timeline` で使えます。引数は `output`、`fps`、`audio` です。結果にセクション、終わりの時刻、警告が含まれるため、簡単な作業ならファイルを開く必要はありません。

時刻はテンポマップに従い、曲全体を書き出した音声の先頭を0秒とします。値は譜面上の時刻です。ミックスで聞こえる変化はセクションの境界より遅れることがあり、歌の子音は音符より早く聞こえることがあります。切り替え位置は書き出した音を聴いて決めてください。

<a id="json"></a>
## JSON

時刻はすべて `{"seconds": 62.4, "frame": 3744}` の形です。`frame` は0から数えた最も近いフレームで、フレームレートを指定したときだけ入ります。終わりの時刻はその区間に含まれません。続いているセクションでは、前の終わりと次の始まりが一致します。

| フィールド | 内容 |
|---|---|
| `document_revision` | エージェント用ツールが返すリビジョン。曲を編集すると変わる |
| `ends` | `last_note`（最後の音符）、`score`（最後のクリップ）、`last_bar`（最後の小節） |
| `audio` | 音声ファイルを指定したとき：`sha256`、残響を含む `end`、最後に-60 dBFSを超えた `audible_end` |
| `loop` | サイクルが有効なときの範囲 |
| `sections` | `label`、`instance`、`start`、`end` と、始まりの `bar`、`beat` |
| `bars` | すべての小節と、各拍の時刻 |
| `tempos`、`meters` | テンポと拍子の変化。連続的なテンポ変化は1拍ごとに並ぶ |
| `lyrics.lines` | `text`、`start`、`end` と、最初に歌う音符から最後までの `sung` |
| `lyrics.syllables` | 歌う音符ごとの `text`、`phonemes`、`track` と、属する行の番号 `line` |
| `warnings` | 使う前に知っておくべきこと |

前の単語を伸ばす音符は、`text` が空で `"continues": true` になります。ミュートしたトラックとクリップの音符は入りません。`lyrics.line_source` は、曲の歌詞行を使ったときは `lyrics` です。歌詞行がなく、歌声トラックの音符を休符で区切って読んだときは `notes` です。

タイムラインが古くなっていないかは、`document_revision` を曲のリビジョンと、`audio.sha256` を映像に使う音声と比べて確かめます。譜面より短い音声には警告が付きます。曲の一部を書き出したものか、以前に書き出した音声です。表示が0.5秒に満たない歌詞行にも警告が付きます。
