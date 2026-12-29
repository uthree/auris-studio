//! Translations for the words plugins use.
//!
//! Plugin metadata belongs to the plugin, not to this crate: a third-party instrument will never
//! appear in any table here, and its parameter names still have to be shown. So these are
//! *lookups keyed by the English term* with a fallback to that term, rather than an enum.
//!
//! Keying on the English word rather than on `(plugin id, parameter key)` is deliberate. Audio
//! vocabulary is shared — every compressor's "Attack" is the same idea — so one entry translates
//! the word everywhere it appears, including in plugins written later by someone else.

use crate::Language;

/// Translation of a plugin's display name, or `name` itself when it is not known here.
pub fn plugin_name(name: &str, language: Language) -> &str {
    lookup(PLUGIN_NAMES, name, language)
}

/// Translation of a plugin's one-line description, or `text` itself when it is not known here.
pub fn plugin_description(text: &str, language: Language) -> &str {
    lookup(PLUGIN_DESCRIPTIONS, text, language)
}

/// Translation of a chord progression's or a groove's one-line description.
///
/// Same shape as [`plugin_description`], and here for the same reason: what the picker has to
/// show is a *sentence*, and the catalogue lives in `auris-core`, which may not name a language.
/// The names themselves — `royal-road`, `basic-rock` — are not translated: they are what the
/// text format writes and what a specification file has to say to get the same progression back.
pub fn theory_description(text: &str, language: Language) -> &str {
    lookup(THEORY_DESCRIPTIONS, text, language)
}

/// The short name a chord progression is shown under, or `name` itself when it is not known here.
///
/// Keyed on the catalogue's own name — `axis`, `royal-road` — because that is the stable thing: it
/// is what a document stores and what a tool takes, and it does not move when somebody
/// rewords a description.
///
/// The only table here whose English column is a real entry rather than the key, and it has to be:
/// the key is a slug, and a picker row reading `royal-road` is not what anybody calls it. That is
/// also why the picker cannot simply show the description — "王道進行 (4536): the J-pop staple" is
/// a sentence, and a menu of sixteen sentences is a menu nobody can scan.
///
/// The progressions with Japanese names keep them in both columns, for the reason
/// [`theory_description`] gives: 王道進行 is what the thing is called.
pub fn theory_name(name: &str, language: Language) -> &str {
    THEORY_NAMES
        .iter()
        .find(|(key, _, _)| *key == name)
        .map_or(name, |(_, english, japanese)| match language {
            Language::English => english,
            Language::Japanese => japanese,
        })
}

/// A key as a reader would name it: `C major` in English, `C メジャー` in Japanese.
///
/// Takes the text format's own spelling — `C major`, `F# dorian` — because that is what
/// `auris-core` writes and this crate may not name it. Anything not in that shape comes back
/// as it was.
pub fn key_name(text: &str, language: Language) -> String {
    let Some((tonic, scale)) = text.split_once(' ') else {
        return text.to_owned();
    };
    let Some((_, english, japanese)) = SCALE_NAMES.iter().find(|(key, _, _)| *key == scale) else {
        return text.to_owned();
    };
    let name = match language {
        Language::English => english,
        Language::Japanese => japanese,
    };
    format!("{tonic} {name}")
}

/// The text format's scale names, and what each language calls them.
const SCALE_NAMES: &[(&str, &str, &str)] = &[
    ("major", "major", "メジャー"),
    ("minor", "minor", "マイナー"),
    ("harmonic-minor", "harmonic minor", "ハーモニック・マイナー"),
    ("melodic-minor", "melodic minor", "メロディック・マイナー"),
    ("dorian", "dorian", "ドリアン"),
    ("phrygian", "phrygian", "フリジアン"),
    ("lydian", "lydian", "リディアン"),
    ("mixolydian", "mixolydian", "ミクソリディアン"),
    ("locrian", "locrian", "ロクリアン"),
    (
        "major-pentatonic",
        "major pentatonic",
        "メジャー・ペンタトニック",
    ),
    (
        "minor-pentatonic",
        "minor pentatonic",
        "マイナー・ペンタトニック",
    ),
    ("blues", "blues", "ブルース"),
    ("whole-tone", "whole tone", "ホールトーン"),
];

/// Translation of a parameter's display name, or `name` itself when it is not known here.
pub fn parameter(name: &str, language: Language) -> &str {
    lookup(PARAMETERS, name, language)
}

/// Translation of a parameter or performance processor's concise hover description, or `text`
/// itself when it is not known here.
pub fn parameter_description(text: &str, language: Language) -> &str {
    lookup(PARAMETER_DESCRIPTIONS, text, language)
}

/// Translation of one option of a choice parameter, or `label` itself when unknown.
pub fn choice(label: &str, language: Language) -> &str {
    lookup(CHOICES, label, language)
}

/// Translation of a plugin category, or `label` itself when it is not known here.
pub fn category(label: &str, language: Language) -> &str {
    lookup(CATEGORIES, label, language)
}

/// Whether `term` appears in any table here.
///
/// Distinct from "the translation differs": a handful of audio terms such as `Q` are the same
/// word in Japanese, so a completeness check has to ask whether the term was *considered*, not
/// whether it changed.
pub fn is_known(term: &str) -> bool {
    [
        PLUGIN_NAMES,
        PLUGIN_DESCRIPTIONS,
        PARAMETERS,
        PARAMETER_DESCRIPTIONS,
        CHOICES,
        CATEGORIES,
    ]
    .into_iter()
    .any(|table| table.iter().any(|(english, _)| *english == term))
}

/// Finds `term` in `table`, falling back to the term itself.
///
/// The fallback is the whole point: English is the canonical label a plugin ships with, so an
/// untranslated term shows as its author wrote it rather than as a missing-string marker.
fn lookup<'a>(
    table: &[(&'static str, &'static str)],
    term: &'a str,
    language: Language,
) -> &'a str {
    match language {
        Language::English => term,
        Language::Japanese => table
            .iter()
            .find(|(english, _)| *english == term)
            .map(|(_, translated)| *translated)
            .unwrap_or(term),
    }
}

/// Japanese names for the built-in plugins.
const PLUGIN_NAMES: &[(&str, &str)] = &[
    ("Orchestra Hit", "オーケストラヒット"),
    ("Reverse Cymbal", "リバースシンバル"),
    ("Guitar Fret Noise", "ギターのフレットノイズ"),
    ("Breath Noise", "息継ぎ音"),
    ("Seashore", "波の音"),
    ("Bird Tweet", "鳥のさえずり"),
    ("Telephone Ring", "電話のベル"),
    ("Helicopter", "ヘリコプター"),
    ("Applause", "拍手"),
    ("Gunshot", "銃声"),
    ("Sound Effects", "効果音"),
    ("Physical Piano", "ピアノ"),
    ("Physical Guitar", "ギター"),
    ("Electric Guitar", "エレキギター"),
    ("Physical Bass", "ベース"),
    ("Physical Bell", "ベル"),
    ("Physical Mallet", "マレット"),
    ("Physical Violin", "バイオリン"),
    ("Physical Strings", "ストリングス"),
    ("Violin", "バイオリン"),
    ("Viola", "ビオラ"),
    ("Cello", "チェロ"),
    ("Contrabass", "コントラバス"),
    ("Physical Reeds", "リード管楽器"),
    ("Physical Hammered Strings", "打弦楽器"),
    ("Physical Whistles", "ホイッスル"),
    ("Physical Brass", "金管楽器"),
    ("Trumpet", "トランペット"),
    ("Muted trumpet", "ミュートトランペット"),
    ("Harmon trumpet", "ハーモントランペット"),
    ("Horn", "ホルン"),
    ("French horn", "ホルン"),
    ("Trombone", "トロンボーン"),
    ("Tuba", "テューバ"),
    ("Physical Harp", "ハープ"),
    ("Concert harp", "ハープ"),
    ("Harp harmonics", "ハープのハーモニクス"),
    ("Bright harp", "明るいハープ"),
    ("Physical Folk Strings", "和楽器・民族撥弦"),
    ("Concert koto", "十三絃箏"),
    ("Tsugaru shamisen", "津軽三味線"),
    ("Ukulele", "ウクレレ"),
    ("Koto harmonics", "箏のハーモニクス"),
    ("Koto tremolo", "箏のトレモロ（スクイ爪）"),
    ("Physical Timpani", "ティンパニ"),
    ("Timpani", "ティンパニ"),
    ("Timpani roll", "ティンパニのロール"),
    ("Hard-stick timpani", "硬いマレットのティンパニ"),
    ("Oboe", "オーボエ"),
    ("Cor anglais", "コーラングレ"),
    ("Bassoon", "ファゴット"),
    ("Physical Saxophone", "サックス"),
    ("Alto saxophone", "アルトサックス"),
    ("Tenor saxophone", "テナーサックス"),
    ("Soprano saxophone", "ソプラノサックス"),
    ("Baritone saxophone", "バリトンサックス"),
    ("Growl tenor sax", "グロウル・テナーサックス"),
    ("Subtone alto sax", "サブトーン・アルトサックス"),
    ("Flute", "フルート"),
    ("Piccolo", "ピッコロ"),
    ("Physical Drums", "ドラム"),
    ("Grand piano", "グランドピアノ"),
    ("Felt piano", "フェルトピアノ"),
    ("Bright piano", "ブライトピアノ"),
    ("Physical Electric Piano", "エレクトリックピアノ"),
    ("Tine electric piano", "タイン・エレピ（ローズ系）"),
    ("Suitcase electric piano", "スーツケース・エレピ"),
    ("Reed electric piano", "リード・エレピ（ウーリッツァー系）"),
    ("Funk clavinet", "ファンク・クラビネット"),
    ("Physical Organ", "オルガン＆フリーリード"),
    ("Tonewheel organ", "トーンホイール・オルガン"),
    ("Rotary rock organ", "ロータリー・ロックオルガン"),
    ("Church pipe organ", "パイプオルガン"),
    ("Cathedral grand tutti", "大聖堂フルオルガン（トゥッティ）"),
    ("Cathedral reed trumpet", "大聖堂リード・トランペット管"),
    ("60s combo organ", "60年代コンボオルガン"),
    ("Psychedelic combo organ", "サイケデリック・コンボオルガン"),
    ("90s house organ", "90年代ハウスオルガン"),
    ("Musette accordion", "ミュゼット・アコーディオン"),
    ("Blues harmonica", "ブルース・ハーモニカ"),
    ("Acoustic guitar", "アコースティックギター"),
    ("Nylon guitar", "ナイロンギター"),
    ("Steel guitar", "スチール弦ギター"),
    ("Muted guitar", "ミュートギター"),
    ("Clean electric guitar", "クリーンエレキギター"),
    ("Rock rhythm DI", "ロック・リズムギター DI"),
    ("Palm muted DI", "パームミュートギター DI"),
    ("Rock lead DI", "ロック・リードギター DI"),
    ("Warm electric guitar", "ウォームエレキギター"),
    ("Bright electric guitar", "ブライトエレキギター"),
    ("Crunch electric guitar", "クランチエレキギター"),
    ("Overdrive electric guitar", "オーバードライブギター"),
    ("Rock distortion guitar", "ロックディストーションギター"),
    ("Finger bass", "フィンガーベース"),
    ("Pick bass", "ピックベース"),
    ("Muted bass", "ミュートベース"),
    ("Slap bass", "スラップベース"),
    ("Pizzicato strings", "ピチカートストリングス"),
    ("Tremolo strings", "トレモロストリングス"),
    ("Guitar harmonics", "ギターハーモニクス"),
    ("Classic bell", "クラシックベル"),
    ("Soft bell", "ソフトベル"),
    ("Bright bell", "ブライトベル"),
    ("String section", "ストリングスセクション"),
    ("Sul ponticello", "スル・ポンティチェロ"),
    ("Sul tasto", "スル・タスト"),
    ("Honky-tonk piano", "ホンキートンクピアノ"),
    ("Piezo guitar", "ピエゾギター"),
    ("Upright bass", "アップライトベース"),
    ("Tubular bells", "チューブラーベル"),
    ("Handbell", "ハンドベル"),
    ("Singing bowl", "シンギングボウル"),
    ("Rubbed singing bowl", "擦奏シンギングボウル"),
    ("Marimba", "マリンバ"),
    ("Vibraphone", "ビブラフォン"),
    ("Xylophone", "シロフォン"),
    ("Glockenspiel", "グロッケンシュピール"),
    ("Celesta", "チェレスタ"),
    ("Kalimba", "カリンバ"),
    ("Music box", "オルゴール"),
    ("Recorder", "リコーダー"),
    ("Hard mallet", "ハードマレット"),
    ("Muted mallet", "ミュートマレット"),
    ("Clarinet", "クラリネット"),
    ("Soft clarinet", "ソフトクラリネット"),
    ("Breathy clarinet", "ブレシークラリネット"),
    ("Hammered dulcimer", "ハンマー・ダルシマー"),
    ("Bright dulcimer", "ブライトダルシマー"),
    ("Muted dulcimer", "ミュートダルシマー"),
    ("Tin whistle", "ティンホイッスル"),
    ("Soft whistle", "ソフトホイッスル"),
    ("Airy whistle", "エアリーホイッスル"),
    ("Mixed choir", "混声合唱"),
    ("Soprano choir", "ソプラノ合唱"),
    ("Tenor choir", "テノール合唱"),
    ("Bass choir", "バス合唱"),
    ("Natural drum kit", "ナチュラルドラムキット"),
    ("Rock drum kit", "ロックドラムキット"),
    ("Tight pop kit", "タイトポップキット"),
    ("Dry drum kit", "ドライドラムキット"),
    ("Resonant drum kit", "レゾナントドラムキット"),
    ("Physical Percussion", "パーカッション"),
    ("Acoustic percussion", "アコースティック・パーカッション"),
    ("Tight percussion", "タイト・パーカッション"),
    ("Live room percussion", "ライブルーム・パーカッション"),
    ("Physical Clarinet", "クラリネット"),
    ("Physical Hammered Dulcimer", "ハンマー・ダルシマー"),
    ("Physical Tin Whistle", "ティンホイッスル"),
    ("Physical Choir", "合唱"),
    ("Chiptune", "チップチューン"),
    ("FM 2-Op", "FM 2 オペレーター"),
    ("SuperSaw", "スーパーソウ"),
    ("Synth Pad", "シンセパッド"),
    ("Synth Lead", "シンセリード"),
    ("Synth Bass", "シンセベース"),
    ("PWM Strings", "PWM ストリングス"),
    ("Synth Brass", "シンセブラス"),
    ("Synth Pluck", "シンセプラック"),
    ("House Bass", "ハウスベース"),
    ("Growl Bass", "グロウルベース"),
    ("Reese Bass", "リースベース"),
    ("Wavetable Synth", "ウェーブテーブルシンセ"),
    ("Future Chord", "フューチャーコード"),
    ("FM Electric Piano", "FM エレクトリックピアノ"),
    ("Glass Bell", "グラスベル"),
    ("Modern FM Bass", "モダン FM ベース"),
    ("Formant Lead", "フォルマントリード"),
    ("Noise Drum", "ノイズドラム"),
    ("Drum Kit", "ドラムキット"),
    ("Electro Kit", "エレクトロキット"),
    ("EDM Kit", "EDM キット"),
    ("Trap Kit", "トラップキット"),
    ("Boom Bass", "ブームベース"),
    ("Kick Bass", "キックベース"),
    ("Sub Bass", "サブベース"),
    ("Vocal", "ボーカル"),
    ("Chorus", "コーラス"),
    ("Compressor", "コンプレッサー"),
    ("Delay", "ディレイ"),
    ("Distortion", "ディストーション"),
    ("Guitar Amp", "ギターアンプ"),
    ("Guitar Cabinet", "ギターキャビネット"),
    ("Body Resonance", "ボディ共鳴"),
    ("Sympathetic Strings", "共鳴弦"),
    ("Plate Reverb", "プレートリバーブ"),
    ("Spring Reverb", "スプリングリバーブ"),
    ("Tape Echo", "テープエコー"),
    ("Tube Stage", "真空管ステージ"),
    ("Rotary Speaker", "ロータリースピーカー"),
    ("Equalizer", "イコライザー"),
    ("Gain & Pan", "ゲイン & パン"),
    ("Limiter", "リミッター"),
    ("Filter", "フィルター"),
    ("Ring Modulator", "リングモジュレーター"),
    ("Pitch Shifter", "ピッチシフター"),
    ("Granular Cloud", "グラニュラークラウド"),
    ("Transient Shaper", "トランジェントシェイパー"),
    ("Gate", "ゲート"),
    ("Trance Gate", "トランスゲート"),
    ("Spatial 3D", "3D 空間配置"),
    ("Reverb", "リバーブ"),
    ("SoundFont", "サウンドフォント"),
    ("Sampler", "サンプラー"),
    ("Drum Sampler", "ドラムサンプラー"),
    ("Physical Harpsichord", "ハープシコード（チェンバロ）"),
    ("Physical Handpan", "ハンドパン＆グラスハープ"),
    ("Physical Bamboo Flute", "尺八・東洋竹笛"),
    ("Physical Folk Bowed", "二胡・民族擦弦"),
    ("Physical Botanical Kit", "ボタニカル・フォーリーキット"),
    ("Botanica petal piano", "ボタニカ・ペタルピアノ"),
    ("Concert harpsichord", "コンサート・ハープシコード"),
    (
        "Full baroque harpsichord",
        "フルストップ・バロックチェンバロ",
    ),
    ("Virginal single 8'", "ヴァージナル（単列 8'）"),
    ("Lute stop harpsichord", "リュートストップ・チェンバロ"),
    ("Melodica", "メロディカ（鍵盤ハーモニカ）"),
    ("Direct melodica", "立奏ダイレクト・メロディカ"),
    ("Botanica crystal guitar", "ボタニカ・クリスタルギター"),
    ("Toy piano", "トイピアノ"),
    ("Handpan", "ハンドパン"),
    ("Steel tongue drum", "スティール・タングドラム"),
    ("Struck glass harp", "打奏グラスハープ"),
    ("Bowed glass harp", "擦奏グラスハープ"),
    ("Rubbed handpan", "擦奏ハンドパン"),
    ("Shakuhachi", "尺八"),
    ("Mura-iki shakuhachi", "ムラ息・尺八"),
    ("Bamboo dizi", "笛子（ディズ）"),
    ("Pan flute", "パンフルート"),
    ("Erhu", "二胡"),
    ("Morin khuur", "馬頭琴"),
    ("Hurdy-gurdy", "ハーディ・ガーディ"),
    ("Drone hurdy-gurdy", "ドローン・ハーディ・ガーディ"),
    ("Artcore drum kit", "アートコア・ドラムキット"),
    ("Breakbeat jungle kit", "ブレイクビーツ・ジャングルキット"),
    ("Botanical foley kit", "ボタニカル・フォーリーキット"),
    ("Water & glass kit", "水滴＆クリスタル・フォーリーキット"),
    (
        "Micro-glitch foley kit",
        "マイクログリッチ・フォーリーキット",
    ),
    ("Forest floor kit", "森の落ち葉・木の実キット"),
    ("Physical Vessel Flute", "オカリナ・閉空洞フルート"),
    ("Ocarina", "オカリナ"),
    ("Blown bottle", "ボトルブロー（吹き瓶）"),
    ("Clay xun", "陶塤（シュン）"),
    ("Chiff ocarina", "チフ・オカリナ"),
    ("Physical Sitar & Banjo", "シタール・バンジョー・ウード"),
    ("Concert sitar", "コンサート・シタール"),
    ("5-string banjo", "5弦バンジョー"),
    ("Fretless oud", "フレットレス・ウード"),
    ("Sitar tremolo", "シタールのトレモロ"),
    ("Physical Folk Reed", "バグパイプ・民族ダブルリード"),
    ("Highland bagpipe", "ハイランド・バグパイプ"),
    ("Shanai", "シャハナイ（シェナイ）"),
    ("Apricot duduk", "アプリコット・ドゥドゥク"),
    ("Physical Melodic Percussion", "和太鼓・メロディック打楽器"),
    ("Nagado taiko", "長胴太鼓"),
    ("Taiko roll", "和太鼓ロール"),
    ("Melodic tom", "メロディック・タム"),
    ("80s synth drum", "80年代シンセドラム"),
    ("Agogo bells", "アゴゴ・ベル"),
    ("Woodblock", "ウッドブロック"),
    ("Jazz brush kit", "ジャズ・ブラシキット"),
    ("Orchestral percussion kit", "オーケストラ打楽器キット"),
    ("Prism", "プリズム（ウェーブテーブルシンセ）"),
    ("Prism Synth", "プリズム・シンセ"),
    ("Prism Init", "プリズム・初期パッチ"),
    ("Prism Hyper Supersaw", "プリズム・ハイパースーパーソー"),
    ("Prism Wobble Reese", "プリズム・ウォブルリースベース"),
    ("Prism Future Chord", "プリズム・フューチャーコード"),
    ("Prism Cyber Pluck", "プリズム・サイバープラック"),
    ("Prism Liquid Acid", "プリズム・リキッドアシッド"),
    ("Prism Formant Growl", "プリズム・フォルマントグロウル"),
    ("Prism Glass Shimmer", "プリズム・グラスシマー"),
    ("Prism Deep Sub 808", "プリズム・ディープサブ808"),
    ("Prism Dreamscape Pad", "プリズム・ドリームスケープパッド"),
    ("Multiband Comp", "マルチバンド・コンプ（OTT）"),
    ("Hyper Dimension", "ハイパー・ディメンション"),
    ("Phaser", "フェイザー"),
    ("Flanger", "フランジャー"),
];

/// Japanese versions of the one-line descriptions shown in the plugin browser.
const PLUGIN_DESCRIPTIONS: &[(&str, &str)] = &[
    (
        "A pitched orchestral accent with a layered attack and tail",
        "複数の楽器の立ち上がりと余韻を重ねたオーケストラの一撃",
    ),
    (
        "A rising metallic swell that peaks before the cut",
        "金属的な響きが次第に強まり、頂点で切れる逆再生風シンバル",
    ),
    (
        "Finger friction across wound guitar strings",
        "ギターの巻弦を指で滑るときの摩擦音",
    ),
    (
        "An airy breath shaped by vocal tract resonances",
        "声道の共鳴を伴う息継ぎの音",
    ),
    (
        "Rolling surf and foaming water while the key is held",
        "鍵を押している間、波と泡の音が寄せては返る",
    ),
    (
        "Short bird calls with a sweeping pitch",
        "音程が滑らかに変わる短い鳥の声",
    ),
    (
        "A repeating telephone bell while the key is held",
        "鍵を押している間、繰り返し鳴る電話のベル",
    ),
    (
        "Pulsing rotor and engine noise while the key is held",
        "鍵を押している間、回転翼の脈動とエンジン音が続く",
    ),
    (
        "A crowd of overlapping hand claps while the key is held",
        "鍵を押している間、大勢の拍手が重なって響く",
    ),
    (
        "A sharp report followed by a fading rumble",
        "鋭い破裂音と低く響く余韻",
    ),
    (
        "Tine and reed electric pianos and a clavinet: struck steel, heard by its pickup",
        "タイン式・リード式エレピとクラビネット。打たれた鋼の振動をピックアップの非線形応答で拾う",
    ),
    (
        "Tonewheel organ, flue pipe organ, musette accordion and harmonica from modelled wheels, pipes and free reeds",
        "トーンホイール、フルーパイプ、ミュゼットアコーディオン、ハーモニカを歯車・管・フリーリードから再現",
    ),
    (
        "Physical guitar speaker enclosures with paper-cone breakup, spider compliance and mic placement",
        "紙コーンの分割振動と高域減衰、スパイダーの変位飽和、マイク位置を再現するギターキャビネット共鳴",
    ),
    (
        "A resonant low-pass, high-pass, band-pass or notch filter with a gliding cutoff",
        "カットオフが滑らかに動く、レゾナンス付きのローパス、ハイパス、バンドパス、ノッチのフィルター",
    ),
    (
        "Silences the signal below a threshold, with hold, release and a floor",
        "スレッショルドを下回った音を消す。ホールド、リリース、下限を設定できる",
    ),
    (
        "Chops audio rhythmically to the song tempo using step patterns",
        "曲のテンポに合わせてステップパターンで音をリズミカルに刻む",
    ),
    (
        "Places sound in 3D space around the listener using SADIE II HRTF binaural filtering",
        "SADIE II HRTF バイノーラルフィルタでリスナー周囲の 3D 空間に音を定位する",
    ),
    (
        "Multiplies the signal by a sine carrier, for metallic and robotic tones",
        "信号にサイン波のキャリアを掛け合わせ、金属的な音やロボットのような声を作る",
    ),
    (
        "Moves the pitch without changing the timing, with two crossfaded delay taps",
        "2つの遅延タップをクロスフェードして、タイミングを変えずに音程を動かす",
    ),
    (
        "Pitched micro-grain clouds, crystalline shimmer and tempo-synced micro-stutter",
        "ピッチ付きマイクログレインの雲、結晶のような倍音シマー、テンポ同期マイクロスタッター",
    ),
    (
        "Harpsichord: quilled jacks on two 8' choirs and a 4', a lute stop, a light soundboard",
        "羽軸のジャックで2列の 8' 弦と 4' 弦をはじくチェンバロ。リュートストップと薄い響板を再現",
    ),
    (
        "Handpan, steel tongue drum, glass harp: tuned steel and crystal, struck or rubbed",
        "ハンドパン・タングドラム・グラスハープ。調律された鋼ドームと水入りグラスの打奏・擦奏を再現",
    ),
    (
        "Shakuhachi, dizi, pan flute: breath across bamboo, a buzzing skin, a stopped pipe",
        "尺八・笛子・パンフルート。竹管を渡る息、非線形に鳴る笛膜、閉管の気柱を再現",
    ),
    (
        "Erhu, morin khuur, hurdy-gurdy: a bow on a skin, on hair, and a wheel with its drones",
        "二胡・馬頭琴・ハーディ・ガーディ。蛇皮胴、馬尾束弦、回転ホイールとドローン・バズ駒を再現",
    ),
    (
        "Water drops, logs, bamboo, twigs, seeds, leaves, pebbles and glass from their mechanics",
        "水滴、倒木、竹、小枝の破断、種子、落ち葉、小石、ガラスの衝突を物理機構から再現するフォーリーキット",
    ),
    (
        "Turns the attack and the sustain of each hit up or down, whatever its level",
        "音量にかかわらず、一打ごとのアタックとサステインを上げ下げする",
    ),
    (
        "Retro 8-bit game sound effects (sfxr style): one chiptune oscillator under a pitch program, sweeps and a crusher",
        "レトロな8ビットゲーム風（sfxr 型）の効果音。チップチューンの発振器1つにピッチの動き、スイープ、クラッシャーをかける",
    ),
    (
        "A steel sheet in a frame: a splash of bending waves, top first, then a bright field",
        "枠に吊った鋼板。曲げ波が高い音から先に届くしぶきの後、明るい残響が続きます",
    ),
    (
        "Three coiled springs in a tank: every echo a rising chirp, the drip of an amp's reverb",
        "タンクに張った3本のコイルばね。反射のたびに上昇するチャープが鳴る、アンプのリバーブの響き",
    ),
    (
        "A tape loop past three playback heads: wow, flutter, head bump and the oxide's loop",
        "3つの再生ヘッドを通るテープループ。ワウ・フラッター、ヘッドバンプ、磁性体のヒステリシス",
    ),
    (
        "One triode with its coupling and cathode capacitors, and an output transformer's iron",
        "結合コンデンサとカソードコンデンサを含む三極管1段と、出力トランスの鉄心",
    ),
    (
        "A turning horn over a turning drum: Doppler, sweep and the inertia between speeds",
        "回転するホーンとドラム。ドップラー効果、音の回り込み、速度切り替えの慣性",
    ),
    (
        "The box of a guitar, violin, cello, piano or speaker cabinet, as a bank of modes",
        "ギター・バイオリン・チェロ・ピアノ・スピーカーキャビネットの胴の共鳴をモードの集まりとして再現",
    ),
    (
        "Unplayed strings tuned to the song's chords or key, ringing with what is played in tune",
        "曲のコードやキーに調弦した弦が、同じ音程の音に共鳴して鳴り続ける",
    ),
    (
        "Bowed strings — violin, viola, cello, contrabass: stick-slip friction, a section",
        "弓と弦の摩擦で鳴らす弦楽器。奏者の人数、弓圧と位置、楽器ごとの胴を再現",
    ),
    (
        "Felt hammers on bridge-coupled unison strings, with dampers and a soundboard",
        "フェルトのハンマーで駒を共有する複弦を叩くピアノ。ダンパー、共鳴弦、響板を再現",
    ),
    (
        "Light hammers on courses of strings over a shallow box",
        "軽いハンマーで複弦を叩く打弦楽器。浅い箱の胴と弦同士のうなりを再現",
    ),
    (
        "Plucked strings in two polarisations on a resonant body",
        "弦をはじくギター。弦の二方向の振動と、胴の共鳴を再現",
    ),
    (
        "Steel strings under a magnetic pickup, before the amplifier",
        "マグネットピックアップで拾うスチール弦。アンプに入る前の素の信号",
    ),
    (
        "Plucked bass strings under a pickup or on an upright's body",
        "弦をはじくベース。ピックアップの音とアップライトの胴の音を切り替え可能",
    ),
    (
        "Marimba, vibraphone, xylophone, glockenspiel: tuned bars, struck",
        "共鳴管の上に並べた音板をマレットで叩く鍵盤打楽器。マリンバからオルゴールまで",
    ),
    (
        "Struck shells and tubes: paired modes that beat as they ring",
        "鐘や管を叩くベル。対になった振動がうなりながら鳴り続ける様子を再現",
    ),
    (
        "Clarinet, oboe, cor anglais, bassoon: a reed valve on a cylinder or a cone of air",
        "クラリネット・オーボエ・コーラングレ・ファゴット。リードの弁と円筒や円錐の気柱で鳴らす木管楽器",
    ),
    (
        "Alto, tenor, soprano, baritone: a single reed rolling shut on a wide cone of brass",
        "アルト・テナー・ソプラノ・バリトン。広い真鍮の円錐管と湾曲したフェイシングに閉じるシングルリードを再現",
    ),
    (
        "Tin whistle, flute, piccolo: an air jet across an open pipe",
        "ティンホイッスル・フルート・ピッコロ。開いた管の歌口を横切る空気ジェットで鳴らす笛",
    ),
    (
        "A concert harp: a gut string for every note, plucked by the fingertips",
        "音ごとに張ったガット弦を指先ではじくハープ",
    ),
    (
        "Koto, shamisen, ukulele: tsume, bachi and fingertip, and sawari's buzz",
        "箏・三味線・ウクレレ。爪・撥・指先の撥弦と、さわりの非線形な障りを再現",
    ),
    (
        "Timpani, kettledrums: a head over a kettle of air, felt sticks, rolls",
        "釜の空気の上に張った皮をフェルトのマレットで叩くティンパニ。ロールも可能",
    ),
    (
        "Trumpet, horn, trombone and tuba: buzzing lips into a flared tube",
        "トランペット・ホルン・トロンボーン・テューバ。唇の振動と朝顔に広がる管で鳴らす金管楽器",
    ),
    (
        "Hammer-excited coupled string courses with passive bridge coupling",
        "ハンマーで複数の弦を叩くダルシマー音源。弦同士の共鳴と調律差を再現",
    ),
    (
        "Fipple jet driving an open-open metal bore",
        "空気ジェットと管の共鳴で鳴らすティンホイッスル音源。息の圧力と雑音を調整",
    ),
    (
        "Wordless ensemble vowels from self-oscillating vocal folds and vocal-tract waveguides",
        "自ら振動する声帯と声道の共鳴で鳴らす合唱音源。母音や声の揺らぎ、広がりを調整",
    ),
    (
        "Hammer-excited stiff strings: hardness, strike position and soundboard",
        "弦の剛性を考慮したピアノ音源。打撃の硬さ、位置、響板の共鳴を調整",
    ),
    (
        "Plucked string: pick hardness, pluck position, damping and body",
        "弦をはじくギター音源。ピックの硬さ、位置、減衰、胴の共鳴を調整",
    ),
    (
        "Steel string DI: independent pick/pickup position and pickup resonance",
        "ピックとピックアップの位置、ピックアップの共振を調整できるエレキギター音源",
    ),
    (
        "Plucked bass string: finger/pick hardness, damping and body",
        "弦をはじくベース音源。指やピックの硬さ、減衰、胴の共鳴を調整",
    ),
    (
        "Struck bell: inharmonic shell modes, beater hardness and decay",
        "非整数倍の倍音を持つベル音源。打撃の硬さと減衰を調整",
    ),
    (
        "Tuned mallet bar: marimba overtones, beater hardness and damping",
        "マリンバと同じ倍音に調律した音板のマレット音源。打撃の硬さと減衰を調整",
    ),
    (
        "Bowed violin string: nonlinear friction, bow pressure, position and body",
        "弓と弦の摩擦で鳴らすバイオリン音源。弓圧、位置、胴の共鳴を調整",
    ),
    (
        "Closed-open cylindrical bore with nonlinear reed and breath noise",
        "リードと管の共鳴で鳴らすクラリネット音源。息の圧力、リードの硬さ、息の雑音を調整",
    ),
    (
        "Struck membranes, snappy wires and metal plates with shared hat choking",
        "膜、スナッピー、金属板の振動で鳴らすドラムキット。ハイハット同士の音止めにも対応",
    ),
    (
        "Cajon, hand drums, shakers, jingles, wood, bells and triangle from their mechanics",
        "カホン、ハンドドラム、シェイカー、タンバリン、木製打楽器、ベル、トライアングルを物理機構から再現",
    ),
    (
        "Band-limited pulse, saw, triangle and LFSR noise with unison and bit crushing",
        "帯域制限したパルス・ノコギリ・三角波と LFSR ノイズ。ユニゾンとビットクラッシュ付き",
    ),
    (
        "Seven detuned saws spread across the stereo field: trance leads and wide chords",
        "7 本のノコギリ波をデチューンして左右に広げた音。トランスのリードや厚いコード向き",
    ),
    (
        "Slow detuned saws behind a gently opening filter: warm sustained pads",
        "ゆっくり立ち上がるデチューン・ノコギリ波に、徐々に開くフィルター。暖かいパッド向き",
    ),
    (
        "Bright resonant saw lead with glide and wheel vibrato",
        "レゾナンスの効いた明るいノコギリ波リード。グライドとホイールのビブラート付き",
    ),
    (
        "Analogue drum machine from formulas: booming sine kick, snappy snare, clap, metallic hats",
        "数式だけで作るアナログ系ドラムマシン。ブーンと伸びるサイン波キック、歯切れのよいスネア、クラップ、金属的なハイハット",
    ),
    (
        "Club kit: hard clicky distorted kick, wide clap and crisp hats for EDM",
        "クラブ向けキット。アタックの硬い歪んだキック、広がるクラップ、シャープなハイハットで EDM に",
    ),
    (
        "Trap kit: long distorted sub-bass boom kick, tight snare, fast hats",
        "トラップ向けキット。長く歪んだ重低音のブームキック、締まったスネア、細かく刻むハイハット",
    ),
    (
        "Trap 808-style boom: a long distorted sine kick played as a bass, with glide",
        "トラップの 808 系ブーム。長く歪んだサイン波キックを鍵盤で弾く重低音ベース。グライド付き",
    ),
    (
        "Club kick bass: every note a hard, clicky, distorted kick tuned to the key",
        "クラブ系キックベース。1音ごとに音程の付いた硬く歪んだキックが鳴る",
    ),
    (
        "Clean sustained sine sub-bass, felt more than heard",
        "伸びるクリーンなサイン波サブベース。耳より体で感じる超低音",
    ),
    (
        "Saw over a sub-octave square with a punchy filter envelope",
        "ノコギリ波に 1 オクターブ下の矩形波を重ね、フィルターエンベロープでアタックを出すベース",
    ),
    (
        "Pulse-width-modulated stack: the lush string machine sound",
        "パルス幅を揺らしたパルス波の重なり。ストリングスマシンの厚い音",
    ),
    (
        "Saws behind a slowly opening filter: swelling synth brass",
        "ゆっくり開くフィルターを通したノコギリ波。膨らむシンセブラス",
    ),
    (
        "Short filter envelope over a percussive amp: plucks and arpeggios",
        "短いフィルターエンベロープと減衰する音量。プラックやアルペジオ向き",
    ),
    (
        "Driven saw stab with a snapping filter over a clean sine sub: bass house",
        "素早く閉じるフィルターを通した歪んだノコギリ波と、濁りのないサインのサブ。ベースハウス",
    ),
    (
        "FM saw through a driven, tempo-synced talking filter: growls",
        "FM をかけたノコギリ波を、歪ませてテンポに合わせてしゃべるフィルターに通す。グロウル",
    ),
    (
        "Detuned beating saws, driven, over a clean sine sub: reese bass",
        "デチューンでうなるノコギリ波を歪ませ、濁りのないサインのサブを重ねる。リースベース",
    ),
    (
        "Morphing wavetable stack with sync, folding and four-operator FM",
        "シンク、ウェーブフォールド、4オペレーターFMを備えたモーフィング・ウェーブテーブルシンセ",
    ),
    (
        "Seven wide wavetable copies that swell open: future bass chords",
        "7声のワイドなウェーブテーブルが膨らむように開く、フューチャーベース向けコード",
    ),
    (
        "Four-operator electric piano: a warm body under a crystal tine",
        "温かい胴鳴りと透き通ったタインを重ねた4オペレーターFMエレピ",
    ),
    (
        "Inharmonic FM bell over a glassy wavetable, with a long ring",
        "ガラス質のウェーブテーブルに非整数倍のFMベルを重ねた長い余韻の音",
    ),
    (
        "Punchy four-operator FM bass with a metallic edge, centred",
        "金属的なエッジを持つパンチの効いた4オペレーターFMベース",
    ),
    (
        "Gliding lead whose wavetable moves through the vowels",
        "ウェーブテーブルが母音をなめらかに移動するグライド付きリード",
    ),
    (
        "Two-operator phase modulation: bells, basses and electric pianos",
        "2 オペレーターの位相変調。ベル、ベース、エレピ向き",
    ),
    (
        "Pitch-swept band-passed LFSR noise: kicks, snares and hats without a sampler",
        "ピッチスイープとバンドパスを掛けた LFSR ノイズ。サンプラー無しでキック・スネア・ハット",
    ),
    (
        "A formant-filtered preview voice for singer tracks",
        "シンガートラック試聴用のフォルマントフィルター音声",
    ),
    (
        "Modulated delay that doubles and widens a voice",
        "音を二重にして広げるモジュレーションディレイ",
    ),
    (
        "Soft-knee compressor, stereo-linked and keyable from another track",
        "ソフトニー、ステレオリンクのコンプレッサー。他トラックでキー入力できる",
    ),
    (
        "Feedback delay with damping, tempo sync and a ping-pong mode",
        "ダンピング、テンポ同期、ピンポンモードを備えたフィードバックディレイ",
    ),
    (
        "Saturation, hard clipping, wave folding and bitcrushing",
        "サチュレーション、ハードクリップ、ウェーブフォールド、ビットクラッシュ",
    ),
    (
        "Oversampled amplifier, tone stack and open/closed speaker cabinet",
        "オーバーサンプリングで歪みを生成するギターアンプ。音域調整と開放型・密閉型キャビネット付き",
    ),
    (
        "Six band EQ: high-pass, low shelf, two bells, high shelf, low-pass",
        "6 バンド EQ。ハイパス、ローシェルフ、ベル 2 基、ハイシェルフ、ローパス",
    ),
    (
        "Level, stereo position, stereo width and polarity",
        "レベル、定位、ステレオ幅、位相",
    ),
    (
        "Look-ahead limiter with four-times oversampled peak detection",
        "4 倍オーバーサンプリングでピークを検出する先読み型リミッター",
    ),
    (
        "Schroeder reverb: eight damped combs into four all-passes per channel",
        "シュレーダー型リバーブ。1 チャンネルあたり減衰コム 8 基とオールパス 4 基",
    ),
    (
        "Plays a SoundFont, or recordings across the keyboard",
        "サウンドフォント、または鍵盤に割り当てた録音を鳴らします",
    ),
    (
        "Plays an audio file on each drum lane",
        "ドラムのレーンごとに音声ファイルを鳴らします",
    ),
    (
        "Ocarina, blown bottle, xun: breath across a hollow vessel, one resonance and no pipe",
        "オカリナ・吹き瓶・塤。閉空洞ヘルムホルツ共鳴器を渡る息で鳴る丸い単一共鳴の笛",
    ),
    (
        "Sitar, banjo, oud: a curved bridge's buzz over ringing strings, a drum head, paired gut",
        "シタール・バンジョー・ウード。湾曲ジャワリ駒の倍音と共鳴弦、張力ドラム皮膜、洋梨胴の複弦を再現",
    ),
    (
        "Bagpipe, shanai, duduk: folk double reeds, with a bag, a brass bell and drones",
        "バグパイプ・シャハナイ・ドゥドゥク。革袋定圧と3本ドローン管、真鍮フレアベル、杏材円筒管の民族ダブルリード",
    ),
    (
        "Taiko, melodic tom, synth drum, agogo, woodblock: tuned drums and blocks, struck",
        "長胴太鼓・メロディックタム・シンセドラム・アゴゴ・ウッドブロック。音程を持つ膜と胴・ブロックの打奏とロール",
    ),
    (
        "Multi-oscillator wavetable synthesiser with spectral/time warping, dual multi-mode filters, modulation matrix and FX rack",
        "スペクトル／時間ワープ、デュアルマルチモードフィルター、モジュレーションマトリクス、FX ラックを備えたウェーブテーブルシンセ",
    ),
    (
        "Multi-voice unison chorus paired with a short-delay stereo expander",
        "マルチボイス・ユニゾンコーラスとショートディレイのステレオエキスパンダー",
    ),
    (
        "Short modulated feedback delay for sweeping comb and jet effects",
        "短い変調フィードバックディレイによるコムフィルター／ジェット効果",
    ),
    (
        "Three-band OTT-style upward and downward dynamics processor",
        "3バンドの OTT 風アップワード／ダウンワード・ダイナミクスプロセッサ",
    ),
    (
        "Multi-stage all-pass phaser with stereo sweep and feedback",
        "ステレオスイープとフィードバックを備えた多段オールパス・フェイザー",
    ),
];

/// Japanese names for parameters. Shared across plugins on purpose — see the module note.
const PARAMETERS: &[(&str, &str)] = &[
    ("Transpose", "移調"),
    ("Pulse Sweep", "パルス幅の変化"),
    ("Pitch Slide", "ピッチスライド"),
    ("Slide Acceleration", "スライドの加速"),
    ("Pitch Jump", "ピッチジャンプ"),
    ("Jump Time", "ジャンプの時刻"),
    ("Retrigger Rate", "リトリガーの速さ"),
    ("Hold", "ホールド"),
    ("Frequency", "周波数"),
    ("Semitones", "半音"),
    ("Cents", "セント"),
    ("Window", "窓の長さ"),
    ("Range", "レンジ"),
    ("One Shot", "ワンショット"),
    ("Cutoff Sweep", "カットオフのスイープ"),
    ("High-pass", "ハイパス"),
    ("High-pass Sweep", "ハイパスのスイープ"),
    ("Flange", "フランジ"),
    ("Flange Sweep", "フランジのスイープ"),
    ("Crush Rate", "クラッシュのレート"),
    ("Seed", "シード"),
    ("Body", "胴"),
    ("Size", "大きさ"),
    ("Tuning", "調弦"),
    ("Root", "ルート"),
    ("Scale", "スケール"),
    ("Strings", "弦の本数"),
    ("Lowest Octave", "最低オクターブ"),
    ("Brightness", "明るさ"),
    ("Length", "長さ"),
    ("Dispersion", "分散"),
    ("Heads", "ヘッド"),
    ("Wow", "ワウ"),
    ("Flutter", "フラッター"),
    ("Age", "テープの劣化"),
    ("Valve", "真空管"),
    ("Bias", "バイアス"),
    ("Iron", "トランスの鉄心"),
    ("Speed", "回転速度"),
    ("Horn/Drum", "ホーン/ドラム"),
    ("Mic Distance", "マイク距離"),
    ("Mic Spread", "マイクの開き"),
    ("Vowel (Oo / Ah / Ee)", "母音（ウ／ア／イ）"),
    ("Voice Size", "声道サイズ"),
    ("Ensemble Variation", "合唱の揺らぎ"),
    ("Stereo Width", "ステレオ幅"),
    ("Contact Hardness", "励振の硬さ"),
    ("Mallet Hardness", "マレットの硬さ"),
    ("Roll Rate", "ロールの速さ"),
    ("Beater hardness", "打撃の硬さ"),
    ("Strike position", "打点"),
    ("Resonance decay", "共鳴の減衰"),
    ("Excitation Position", "励振位置"),
    ("Resonance Decay", "共鳴の減衰時間"),
    ("Body Resonance", "胴の共鳴"),
    ("String Stiffness", "弦の剛性"),
    ("Bow Pressure", "弓圧"),
    ("Breath Pressure", "息の圧力"),
    ("Reed Stiffness", "リードの硬さ"),
    ("Brassiness", "金管らしさ"),
    ("Breath Noise", "息の雑音"),
    ("Breathing", "息継ぎ"),
    ("Lung Capacity (L)", "肺活量（L）"),
    ("Key Noise", "キーノイズ"),
    ("Bow Changes", "弓の返し"),
    ("Hammer Hardness", "ハンマーの硬さ"),
    ("Strike Position", "打撃位置"),
    ("String Decay", "弦の減衰時間"),
    ("Bridge Damping", "ブリッジの減衰"),
    ("Course Detune", "弦の調律差"),
    ("Jet Shape", "ジェット形状"),
    ("Pickup blend", "ピックアップ比率"),
    ("Pickup Position", "ピックアップ位置"),
    ("Pickup Resonance", "ピックアップ共振"),
    ("Pickup Q", "ピックアップQ"),
    ("Coil Spacing (mm)", "コイル間隔 (mm)"),
    ("Palm Mute", "パームミュート"),
    ("Palm Velocity", "パームミュートの強さの境界"),
    ("String Spread (cents)", "弦ごとの音程差 (セント)"),
    ("Decay per Octave", "オクターブごとの減衰"),
    ("Notes Only", "記譜音のみ"),
    ("Finger Noise", "フィンガーノイズ"),
    ("Mute Velocity", "ミュートになるベロシティ"),
    ("Mute Length", "ミュートになる長さ"),
    ("Fret Buzz", "フレットのビビり"),
    ("Hand Noise", "手のノイズ"),
    ("Bass", "低域"),
    ("Middle", "中域"),
    ("Treble", "高域"),
    ("Cabinet", "キャビネット"),
    ("Bow speed", "運弓速度"),
    ("Bow response", "運弓の応答時間"),
    ("Quality", "演算精度"),
    ("Legato", "レガート"),
    ("Attack", "アタック"),
    ("Bit Depth", "ビット深度"),
    ("Breath", "ブレス"),
    ("Ceiling", "上限"),
    ("Damping", "ダンピング"),
    ("Decay", "ディケイ"),
    ("Depth", "深さ"),
    ("Detune", "デチューン"),
    ("Drive", "ドライブ"),
    ("Envelope", "エンベロープ"),
    ("Fine Tune", "微調整"),
    ("Key Tracking", "キー追従"),
    ("Loop", "ループ"),
    ("Loop End", "ループ終点"),
    ("Loop Start", "ループ始点"),
    ("Root Note", "ルートノート"),
    ("Feedback", "フィードバック"),
    ("Gain", "ゲイン"),
    ("Glide", "グライド"),
    ("Index", "変調指数"),
    ("Input", "入力"),
    ("Knee", "ニー"),
    ("Level", "レベル"),
    ("Makeup", "メイクアップ"),
    ("Mix", "ミックス"),
    ("Mod Decay", "変調ディケイ"),
    ("Mode", "モード"),
    ("Octave", "オクターブ"),
    ("Output", "出力"),
    ("Pan", "パン"),
    ("Phase Invert", "位相反転"),
    ("Ping-Pong", "ピンポン"),
    ("Pitch Sweep", "ピッチスイープ"),
    ("Punch", "パンチ"),
    ("Punch Time", "パンチの速さ"),
    ("Click", "クリック"),
    ("Kick Tune", "キックの音程"),
    ("Kick Decay", "キックの長さ"),
    ("Kick Punch", "キックのパンチ"),
    ("Kick Click", "キックのクリック"),
    ("Kick Drive", "キックの歪み"),
    ("Snare Tone", "スネアの音程"),
    ("Snare Snap", "スネアの響き線"),
    ("Snare Decay", "スネアの長さ"),
    ("Clap Decay", "クラップの長さ"),
    ("Hat Tone", "ハットの明るさ"),
    ("Hat Decay", "ハットの長さ"),
    ("Metal", "金属感"),
    ("Cymbal Decay", "シンバルの長さ"),
    ("Cymbal Level", "シンバルの音量"),
    ("Cymbal Choke", "シンバルのチョーク"),
    ("X (Left / Right)", "X（左右）"),
    ("Y (Back / Front)", "Y（前後）"),
    ("Z (Down / Up)", "Z（上下）"),
    ("Tom Tune", "タムの音程"),
    ("Tom Decay", "タムの長さ"),
    ("Room", "部屋の響き"),
    ("Pulse Width", "パルス幅"),
    ("Pattern", "パターン"),
    ("Rate", "レート"),
    ("Ratio", "レシオ"),
    ("Release", "リリース"),
    ("Room Size", "ルームサイズ"),
    ("Steps", "ステップ数"),
    ("Swing", "スウィング"),
    ("Sustain", "サステイン"),
    ("Sync", "同期"),
    ("Tone", "トーン"),
    ("Unison", "ユニゾン"),
    ("Vibrato", "ビブラート"),
    ("Vibrato Rate", "ビブラート速度"),
    ("Volume", "音量"),
    ("Mod Depth", "モジュレーション深さ"),
    ("PWM Depth", "PWM の深さ"),
    ("PWM Rate", "PWM の速度"),
    ("Sub Oscillator", "サブオシ"),
    ("Noise Level", "ノイズ量"),
    ("Cutoff", "カットオフ"),
    ("Resonance", "レゾナンス"),
    ("Filter Envelope", "Fエンベロープ"),
    ("Velocity to Filter", "Fベロシティ"),
    ("Filter Attack", "Fアタック"),
    ("Filter Decay", "Fディケイ"),
    ("Filter Sustain", "Fサステイン"),
    ("Filter Release", "Fリリース"),
    ("Low Cut", "ローカット"),
    ("Sine Sub", "サインサブ"),
    ("Pitch Envelope", "ピッチエンベロープ"),
    ("Pitch Decay", "ピッチディケイ"),
    ("FM Depth", "FM の深さ"),
    ("FM Ratio", "FM の比率"),
    ("Filter LFO", "フィルター LFO"),
    ("LFO Rate", "LFO の速度"),
    ("Unison Spread", "ユニゾン幅"),
    ("Waveform", "波形"),
    ("Width", "ステレオ幅"),
    ("Threshold", "スレッショルド"),
    ("Time", "タイム"),
    ("Pre-Delay", "プリディレイ"),
    // The equaliser names its bands by abbreviation, which stays an abbreviation in Japanese.
    // "Q" is "Q" in Japanese as well; the entries exist so the completeness test can tell the
    // difference between a term that was considered and one that was forgotten.
    ("HP Freq", "HP 周波数"),
    ("HP Gain", "HP ゲイン"),
    ("HP On", "HP 有効"),
    ("HP Q", "HP Q"),
    ("LS Freq", "LS 周波数"),
    ("LS Gain", "LS ゲイン"),
    ("LS On", "LS 有効"),
    ("LS Q", "LS Q"),
    ("P1 Freq", "P1 周波数"),
    ("P1 Gain", "P1 ゲイン"),
    ("P1 On", "P1 有効"),
    ("P1 Q", "P1 Q"),
    ("P2 Freq", "P2 周波数"),
    ("P2 Gain", "P2 ゲイン"),
    ("P2 On", "P2 有効"),
    ("P2 Q", "P2 Q"),
    ("HS Freq", "HS 周波数"),
    ("HS Gain", "HS ゲイン"),
    ("HS On", "HS 有効"),
    ("HS Q", "HS Q"),
    ("LP Freq", "LP 周波数"),
    ("LP Gain", "LP ゲイン"),
    ("LP On", "LP 有効"),
    ("LP Q", "LP Q"),
    ("Bar", "音板の種類"),
    ("Bell", "ベルの種類"),
    ("Bow Position", "弓の位置"),
    ("Instrument", "楽器"),
    ("Players", "奏者の人数"),
    ("Singers", "歌い手の人数"),
    ("Resonator Tubes", "共鳴管"),
    ("Sympathetic Resonance", "共鳴弦の響き"),
    ("Damper Noise", "ダンパーノイズ"),
    ("Pedal Noise", "ペダルノイズ"),
    ("Tremolo", "トレモロ"),
    ("Tremolo Rate", "トレモロ速度"),
    ("Motor Noise", "モーターノイズ"),
    ("Unison Detune", "ユニゾンの調律差"),
    ("Warble", "うなり"),
    ("Technique", "奏法"),
    ("Mute", "ミュート"),
    ("Mic Position", "マイク位置"),
    ("Speaker Drive", "スピーカードライブ"),
    ("Room Air", "ルームエアー"),
    ("Pickup Bark", "ピックアップの唸り"),
    ("Tine Bell", "タインのベル成分"),
    ("Wavetable", "ウェーブテーブル"),
    ("Synth Mode", "シンセモード"),
    ("Wave Position", "ウェーブ位置"),
    ("Wave Envelope", "ウェーブエンベロープ"),
    ("Wave LFO", "ウェーブ LFO"),
    ("Pluck Hardness", "撥弦の硬さ"),
    ("Pluck Position", "撥弦位置"),
    ("Sawari Buzz", "さわり"),
    ("Bachi & Pick Click", "撥・爪のアタック音"),
    ("Hardness", "硬さ"),
    ("Shaker Decay", "シェイカーの長さ"),
    ("Jingle Tone", "ジングルの明るさ"),
    ("Drum Tune", "太鼓の音程"),
    ("Drum Decay", "太鼓の長さ"),
    ("Wood Tone", "木の明るさ"),
    ("Sub Drawbars", "サブ・ドローバー"),
    ("Foundation", "基音ランク"),
    ("Upper Drawbars", "アッパー・ドローバー"),
    ("Mixture", "ミクスチュア"),
    ("Percussion", "パーカッション倍音"),
    ("Key Click", "キークリック"),
    ("Chorus", "コーラス"),
    ("Grain Size", "グレイン長"),
    ("Density", "密度"),
    ("Pitch", "ピッチ"),
    ("Shimmer", "シマー"),
    ("Time Spray", "時間スプレイ"),
    ("Reverse", "逆再生"),
    ("Registration", "レジストレーション"),
    ("Quill Stiffness", "プレクトラムの硬さ"),
    ("Choir Detune", "コース間の調律差"),
    ("Soundboard", "響板の共鳴"),
    ("Jack Noise", "ジャック機構音"),
    ("Water Chirp", "水滴チャープ"),
    ("Foliage Decay", "葉・種子の余韻"),
    ("Glass Tone", "ガラスの輝き"),
    ("Tune", "チューニング"),
    ("Close Air", "近接ルーム感"),
    ("Finger Hardness", "指先の硬さ"),
    ("Sympathetic Bloom", "共鳴ブルーム"),
    ("Shell Warble", "シェルのうなり"),
    ("Embouchure", "歌口アンブシュア"),
    ("Dimo & Buzz", "笛膜・エッジの鳴り"),
    ("Meri Scoop", "メリ・しゃくり"),
    ("Bow Speed", "運弓速度"),
    ("Body & Skin", "胴・蛇皮の共鳴"),
    ("Chien & Rosin Grit", "バズ駒・松脂の引っ掛かり"),
    ("Sympathetic & Drone", "共鳴弦・ドローン"),
    ("Slide Time", "滑音タイム"),
    ("Vessel Tone", "閉空洞の響き"),
    ("Breath Scoop", "吹き始めのしゃくり"),
    ("Jawari Buzz", "ジャワリ（駒の障り）"),
    ("Body & Head", "胴・皮膜の共鳴"),
    ("Mizrab & Pick Click", "ミズラブ・ピックのアタック音"),
    ("Bag & Shruti Drones", "バグ＆シュルティ・ドローン"),
    ("Bell & Wood", "ベル・木管の色付け"),
    ("Stick Hardness", "バチ・スティックの硬さ"),
    ("Shell & Noise", "胴鳴り・打撃ノイズ"),
    ("Kit Style", "キット奏法スタイル"),
    // Hyper Dimension, Flanger, Multiband Comp, Phaser, Prism Synth
    ("Hyper Rate", "ハイパー速度"),
    ("Hyper Detune", "ハイパーデチューン"),
    ("Hyper Mix", "ハイパーミックス"),
    ("Dimension Size", "ディメンションサイズ"),
    ("Dimension Mix", "ディメンションミックス"),
    ("Upward", "アップワード"),
    ("Downward", "ダウンワード"),
    ("Low", "低域"),
    ("Mid", "中域"),
    ("Center", "中心周波数"),
    ("Stages", "段数"),
    ("Stereo", "ステレオ"),
    ("Always Glide", "常時グライド"),
    ("Voice Mode", "ボイスモード"),
    ("Polyphony", "同時発音数"),
    ("Pitch Bend Range", "ピッチベンド幅"),
    ("Filter Routing", "フィルタールーティング"),
    ("Macro 1", "マクロ 1"),
    ("Macro 2", "マクロ 2"),
    ("Macro 3", "マクロ 3"),
    ("Macro 4", "マクロ 4"),
    ("Sub Enable", "サブ有効"),
    ("Sub Shape", "サブ波形"),
    ("Sub Octave", "サブオクターブ"),
    ("Sub Level", "サブ音量"),
    ("Sub Pan", "サブパン"),
    ("Sub Direct Out", "サブダイレクト出力"),
    ("Noise Enable", "ノイズ有効"),
    ("Noise Type", "ノイズ種別"),
    ("Noise Pitch", "ノイズ音高"),
    ("Noise Pan", "ノイズパン"),
    ("Osc 1 Enable", "オシレーター1 有効"),
    ("Osc 1 Wavetable", "オシレーター1 ウェーブテーブル"),
    ("Osc 1 Position", "オシレーター1 位置"),
    ("Osc 1 Octave", "オシレーター1 オクターブ"),
    ("Osc 1 Semitone", "オシレーター1 半音"),
    ("Osc 1 Fine Tune", "オシレーター1 微調整"),
    ("Osc 1 Level", "オシレーター1 音量"),
    ("Osc 1 Pan", "オシレーター1 パン"),
    ("Osc 1 Phase", "オシレーター1 位相"),
    ("Osc 1 Phase Random", "オシレーター1 位相ランダム"),
    ("Osc 1 Unison", "オシレーター1 ユニゾン数"),
    ("Osc 1 Detune", "オシレーター1 デチューン"),
    ("Osc 1 Unison Blend", "オシレーター1 ユニゾンバランス"),
    ("Osc 1 Unison Stack", "オシレーター1 ユニゾン構成"),
    ("Osc 1 Stereo Width", "オシレーター1 ステレオ幅"),
    ("Osc 1 Warp Mode", "オシレーター1 ワープ方式"),
    ("Osc 1 Warp Amount", "オシレーター1 ワープ量"),
    ("Osc 1 Spectral Mode", "オシレーター1 スペクトル方式"),
    ("Osc 1 Spectral Warp", "オシレーター1 スペクトルワープ"),
    ("Osc 2 Enable", "オシレーター2 有効"),
    ("Osc 2 Wavetable", "オシレーター2 ウェーブテーブル"),
    ("Osc 2 Position", "オシレーター2 位置"),
    ("Osc 2 Octave", "オシレーター2 オクターブ"),
    ("Osc 2 Semitone", "オシレーター2 半音"),
    ("Osc 2 Fine Tune", "オシレーター2 微調整"),
    ("Osc 2 Level", "オシレーター2 音量"),
    ("Osc 2 Pan", "オシレーター2 パン"),
    ("Osc 2 Phase", "オシレーター2 位相"),
    ("Osc 2 Phase Random", "オシレーター2 位相ランダム"),
    ("Osc 2 Unison", "オシレーター2 ユニゾン数"),
    ("Osc 2 Detune", "オシレーター2 デチューン"),
    ("Osc 2 Unison Blend", "オシレーター2 ユニゾンバランス"),
    ("Osc 2 Unison Stack", "オシレーター2 ユニゾン構成"),
    ("Osc 2 Stereo Width", "オシレーター2 ステレオ幅"),
    ("Osc 2 Warp Mode", "オシレーター2 ワープ方式"),
    ("Osc 2 Warp Amount", "オシレーター2 ワープ量"),
    ("Osc 2 Spectral Mode", "オシレーター2 スペクトル方式"),
    ("Osc 2 Spectral Warp", "オシレーター2 スペクトルワープ"),
    ("Osc 3 Enable", "オシレーター3 有効"),
    ("Osc 3 Wavetable", "オシレーター3 ウェーブテーブル"),
    ("Osc 3 Position", "オシレーター3 位置"),
    ("Osc 3 Octave", "オシレーター3 オクターブ"),
    ("Osc 3 Semitone", "オシレーター3 半音"),
    ("Osc 3 Fine Tune", "オシレーター3 微調整"),
    ("Osc 3 Level", "オシレーター3 音量"),
    ("Osc 3 Pan", "オシレーター3 パン"),
    ("Osc 3 Phase", "オシレーター3 位相"),
    ("Osc 3 Phase Random", "オシレーター3 位相ランダム"),
    ("Osc 3 Unison", "オシレーター3 ユニゾン数"),
    ("Osc 3 Detune", "オシレーター3 デチューン"),
    ("Osc 3 Unison Blend", "オシレーター3 ユニゾンバランス"),
    ("Osc 3 Unison Stack", "オシレーター3 ユニゾン構成"),
    ("Osc 3 Stereo Width", "オシレーター3 ステレオ幅"),
    ("Osc 3 Warp Mode", "オシレーター3 ワープ方式"),
    ("Osc 3 Warp Amount", "オシレーター3 ワープ量"),
    ("Osc 3 Spectral Mode", "オシレーター3 スペクトル方式"),
    ("Osc 3 Spectral Warp", "オシレーター3 スペクトルワープ"),
    ("Filter 1 Enable", "フィルター1 有効"),
    ("Filter 1 Model", "フィルター1 モデル"),
    ("Filter 1 Slope", "フィルター1 スロープ"),
    ("Filter 1 Cutoff", "フィルター1 カットオフ"),
    ("Filter 1 Resonance", "フィルター1 レゾナンス"),
    ("Filter 1 Drive", "フィルター1 ドライブ"),
    ("Filter 1 Morph", "フィルター1 モーフ"),
    ("Filter 1 Key Track", "フィルター1 キートラック"),
    ("Filter 1 Mix", "フィルター1 ミックス"),
    ("Filter 2 Enable", "フィルター2 有効"),
    ("Filter 2 Model", "フィルター2 モデル"),
    ("Filter 2 Slope", "フィルター2 スロープ"),
    ("Filter 2 Cutoff", "フィルター2 カットオフ"),
    ("Filter 2 Resonance", "フィルター2 レゾナンス"),
    ("Filter 2 Drive", "フィルター2 ドライブ"),
    ("Filter 2 Morph", "フィルター2 モーフ"),
    ("Filter 2 Key Track", "フィルター2 キートラック"),
    ("Filter 2 Mix", "フィルター2 ミックス"),
    ("Env 1 Delay", "エンベロープ1 遅延"),
    ("Env 1 Attack", "エンベロープ1 アタック"),
    ("Env 1 Hold", "エンベロープ1 ホールド"),
    ("Env 1 Decay", "エンベロープ1 ディケイ"),
    ("Env 1 Sustain", "エンベロープ1 サステイン"),
    ("Env 1 Release", "エンベロープ1 リリース"),
    ("Env 1 Attack Curve", "エンベロープ1 アタックカーブ"),
    ("Env 1 Decay Curve", "エンベロープ1 ディケイカーブ"),
    ("Env 1 Release Curve", "エンベロープ1 リリースカーブ"),
    ("Env 2 Delay", "エンベロープ2 遅延"),
    ("Env 2 Attack", "エンベロープ2 アタック"),
    ("Env 2 Hold", "エンベロープ2 ホールド"),
    ("Env 2 Decay", "エンベロープ2 ディケイ"),
    ("Env 2 Sustain", "エンベロープ2 サステイン"),
    ("Env 2 Release", "エンベロープ2 リリース"),
    ("Env 2 Attack Curve", "エンベロープ2 アタックカーブ"),
    ("Env 2 Decay Curve", "エンベロープ2 ディケイカーブ"),
    ("Env 2 Release Curve", "エンベロープ2 リリースカーブ"),
    ("Env 3 Delay", "エンベロープ3 遅延"),
    ("Env 3 Attack", "エンベロープ3 アタック"),
    ("Env 3 Hold", "エンベロープ3 ホールド"),
    ("Env 3 Decay", "エンベロープ3 ディケイ"),
    ("Env 3 Sustain", "エンベロープ3 サステイン"),
    ("Env 3 Release", "エンベロープ3 リリース"),
    ("Env 3 Attack Curve", "エンベロープ3 アタックカーブ"),
    ("Env 3 Decay Curve", "エンベロープ3 ディケイカーブ"),
    ("Env 3 Release Curve", "エンベロープ3 リリースカーブ"),
    ("LFO 1 Mode", "LFO 1 モード"),
    ("LFO 1 Rate", "LFO 1 速度"),
    ("LFO 1 Sync", "LFO 1 テンポ同期"),
    ("LFO 1 Smooth", "LFO 1 スムース"),
    ("LFO 2 Mode", "LFO 2 モード"),
    ("LFO 2 Rate", "LFO 2 速度"),
    ("LFO 2 Sync", "LFO 2 テンポ同期"),
    ("LFO 2 Smooth", "LFO 2 スムース"),
    ("LFO 3 Mode", "LFO 3 モード"),
    ("LFO 3 Rate", "LFO 3 速度"),
    ("LFO 3 Sync", "LFO 3 テンポ同期"),
    ("LFO 3 Smooth", "LFO 3 スムース"),
    ("LFO 4 Mode", "LFO 4 モード"),
    ("LFO 4 Rate", "LFO 4 速度"),
    ("LFO 4 Sync", "LFO 4 テンポ同期"),
    ("LFO 4 Smooth", "LFO 4 スムース"),
    ("Random 1 Mode", "ランダム1 モード"),
    ("Random 1 Rate", "ランダム1 速度"),
    ("Random 1 Sync", "ランダム1 テンポ同期"),
    ("Random 2 Mode", "ランダム2 モード"),
    ("Random 2 Rate", "ランダム2 速度"),
    ("Random 2 Sync", "ランダム2 テンポ同期"),
    ("FX Distortion", "FX ディストーション"),
    ("FX Dist Mode", "FX ディストーション方式"),
    ("FX Dist Drive", "FX ディストーション・ドライブ"),
    ("FX Dist Mix", "FX ディストーション・ミックス"),
    ("FX Hyper Dimension", "FX ハイパー・ディメンション"),
    ("FX Hyper Detune", "FX ハイパー・デチューン"),
    ("FX Hyper Mix", "FX ハイパー・ミックス"),
    ("FX Dimension Size", "FX ディメンション・サイズ"),
    ("FX Dimension Mix", "FX ディメンション・ミックス"),
    ("FX Phaser", "FX フェイザー"),
    ("FX Phaser Rate", "FX フェイザー速度"),
    ("FX Phaser Depth", "FX フェイザー深さ"),
    ("FX Phaser Center", "FX フェイザー中心周波数"),
    ("FX Phaser Feedback", "FX フェイザー・フィードバック"),
    ("FX Phaser Mix", "FX フェイザー・ミックス"),
    ("FX Flanger", "FX フランジャー"),
    ("FX Flanger Rate", "FX フランジャー速度"),
    ("FX Flanger Depth", "FX フランジャー深さ"),
    ("FX Flanger Feedback", "FX フランジャー・フィードバック"),
    ("FX Flanger Mix", "FX フランジャー・ミックス"),
    ("FX Chorus", "FX コーラス"),
    ("FX Chorus Rate", "FX コーラス速度"),
    ("FX Chorus Depth", "FX コーラス深さ"),
    ("FX Chorus Mix", "FX コーラス・ミックス"),
    ("FX Delay", "FX ディレイ"),
    ("FX Delay Time", "FX ディレイ時間"),
    ("FX Delay Feedback", "FX ディレイ・フィードバック"),
    ("FX Delay Mix", "FX ディレイ・ミックス"),
    ("FX Reverb", "FX リバーブ"),
    ("FX Reverb Size", "FX リバーブ・サイズ"),
    ("FX Reverb Damping", "FX リバーブ減衰"),
    ("FX Reverb Mix", "FX リバーブ・ミックス"),
    ("FX Multiband OTT", "FX マルチバンド OTT"),
    ("FX OTT Depth", "FX OTT 深さ"),
    ("FX OTT Upward", "FX OTT アップワード"),
    ("FX OTT Downward", "FX OTT ダウンワード"),
    ("FX OTT Time", "FX OTT タイム"),
];

/// The short names the progression pickers show, keyed on the catalogue's own name.
///
/// `(catalogue name, English, Japanese)`. See [`theory_name`] for why the English column exists at
/// all, and for why more than half of these are the same in both.
const THEORY_NAMES: &[(&str, &str, &str)] = &[
    ("axis", "Axis", "アクシス進行"),
    (
        "axis-minor",
        "Axis from the sixth",
        "アクシス進行（vi 始まり）",
    ),
    ("epic", "Minor axis", "短調のアクシス"),
    ("komuro", "小室進行", "小室進行"),
    ("marusa", "丸サ進行", "丸サ進行"),
    ("marusa5", "丸サ進行 (ii–V)", "丸サ進行（ii-V 入り）"),
    ("royal-road", "王道進行", "王道進行"),
    ("koakuma", "小悪魔進行", "小悪魔進行"),
    ("naki", "泣きの進行", "泣きの進行"),
    ("canon", "カノン進行", "カノン進行"),
    ("junjo", "純情進行", "純情進行"),
    ("doo-wop", "Doo-wop", "ドゥーワップ進行"),
    ("ii-v-i", "ii–V–I", "ツーファイブワン"),
    ("blues", "Twelve-bar blues", "12 小節ブルース"),
    ("andalusian", "Andalusian cadence", "アンダルシア終止"),
    ("sad-loop", "Sad loop", "哀しい循環"),
];

/// Japanese versions of the one-line descriptions the progression and groove pickers show.
///
/// The progressions with Japanese names keep them: 王道進行 is what the thing is called, and a
/// picker that said "the J-pop staple" instead would be naming it worse in either language.
const THEORY_DESCRIPTIONS: &[(&str, &str)] = &[
    (
        "The four chords of a thousand pop songs",
        "ポップスで千曲は書かれた 4 つのコード",
    ),
    (
        "The same four chords starting from the relative minor",
        "同じ 4 つのコードを平行短調から始めたもの",
    ),
    (
        "The minor axis: dark, modal, and everywhere in game music",
        "短調のアクシス。暗く、モーダルで、ゲーム音楽の定番",
    ),
    (
        "小室進行: minor start resolving to major",
        "小室進行: 短調で始まり長調に解決する",
    ),
    (
        "丸サ進行: the Just-the-Two-of-Us loop that never lands on a tonic",
        "丸サ進行: トニックに着地しない Just the Two of Us ループ",
    ),
    (
        "丸サ進行 with the ii-V into the subdominant spelled out",
        "丸サ進行。下属和音への ii-V を明示したもの",
    ),
    (
        "王道進行 (4536): the J-pop staple",
        "王道進行 (4536): J-POP の定番",
    ),
    (
        "小悪魔進行: 王道進行 with the dominant over a subdominant pedal",
        "小悪魔進行: 王道進行の属和音を下属和音のペダル上に置いたもの",
    ),
    (
        "泣きの進行: the royal road with a secondary dominant in its third bar",
        "泣きの進行: 王道進行の 3 小節目をセカンダリードミナントにしたもの",
    ),
    (
        "カノン進行, after Pachelbel",
        "カノン進行。パッヘルベルに由来",
    ),
    (
        "純情進行: the canon over a stepwise descending bass",
        "純情進行: カノン進行を順次下行するベースの上に置いたもの",
    ),
    ("The fifties progression", "50 年代進行"),
    (
        "The cadence jazz is built on",
        "ジャズの土台となるケーデンス",
    ),
    (
        "Twelve-bar blues with a quick change and a turnaround",
        "クイックチェンジとターンアラウンドを備えた 12 小節ブルース",
    ),
    (
        "The descending tetrachord: i bVII bVI V",
        "下行テトラコルド: i bVII bVI V",
    ),
    (
        "A four-bar loop that keeps turning back on itself",
        "同じところへ戻り続ける 4 小節ループ",
    ),
    (
        "Four on the snare's two and four, eighths on the hat",
        "スネアは 2・4 拍、ハットは 8 分",
    ),
    (
        "The straight eight-beat every J-rock song is built on",
        "J-ROCK の土台となる素直な 8 ビート",
    ),
    (
        "Busier hats and a syncopated kick",
        "細かいハットとシンコペーションしたキック",
    ),
    (
        "A kick on every beat, for house and its descendants",
        "全拍にキック。ハウスとその系譜向け",
    ),
    ("A swung eight-beat", "スウィングした 8 ビート"),
    (
        "A broken kick and a snare that lands early, with ghosts around it",
        "崩したキックと食い気味のスネア、まわりにゴーストノート",
    ),
    (
        "The clave on the rim over a surdo on every beat",
        "リムのクラーベと全拍のスルド",
    ),
    (
        "The backbeat moved to bar's centre, which halves the felt tempo",
        "バックビートを小節の中央へ移し、体感テンポを半分にしたもの",
    ),
    (
        "A rock beat under a hat left open on every beat, for a chorus played loud",
        "ハイハットを開けたまま毎拍で刻むロックのビート。強く演奏するサビ向け",
    ),
    (
        "Almost nothing: for intros and ambient sections",
        "ほとんど何も鳴らさない。イントロやアンビエントな場面に",
    ),
    (
        "A kick on every beat, the backbeat, and the open hat on every offbeat",
        "毎拍のキックとバックビートに、裏拍ごとのオープンハット",
    ),
    (
        "A kick on every beat under a snare roll that doubles towards the section's end",
        "毎拍のキックの上で、スネアのロールがセクションの終わりに向けて倍々に細かくなる",
    ),
    (
        "Two dotted beats, with the hat counting the eighths between them",
        "付点 2 拍。あいだの 8 分をハットが刻む",
    ),
    (
        "The 12/8 shuffle: a backbeat under a ride that skips",
        "12/8 のシャッフル。跳ねるライドの下にバックビート",
    ),
    (
        "A lazy hip-hop beat: a kick that drags into the and of three, ghosts behind the backbeat",
        "ゆったりとしたヒップホップビート。3 拍目の裏に食い込むキックとバックビートのゴースト",
    ),
    (
        "The swung ride pattern over a feathered kick, with hardly any snare",
        "スウィングするライドパターンと軽いキック、スネアは控えめ",
    ),
    (
        "A tight sixteenth-note funk beat: crisp hats over a kick that leaves the bass room",
        "タイトな 16 ビートのファンク。歯切れよいハットとベースに余白を残すキック",
    ),
    (
        "The fast J-rock two-beat: kick and snare trading eighths under a driving hat",
        "疾走感のある J-ROCK の 2 ビート。刻むハットの下でキックとスネアが 8 分で交互に鳴る",
    ),
    (
        "House led by its open hat: every offbeat accented over a kick on every beat",
        "オープンハット主体のハウス。毎拍のキックの上で裏拍ごとにアクセント",
    ),
];

/// Japanese names for the browser's category headings.
const CATEGORIES: &[(&str, &str)] = &[
    ("Synth", "シンセ"),
    ("Sampler", "サンプラー"),
    ("Drum", "ドラム"),
    ("Equalizer", "イコライザー"),
    ("Dynamics", "ダイナミクス"),
    ("Delay", "ディレイ"),
    ("Reverb", "リバーブ"),
    ("Distortion", "ディストーション"),
    ("Modulation", "モジュレーション"),
    ("Utility", "ユーティリティ"),
    ("Other", "その他"),
];

/// Japanese labels for the options of choice parameters.
const CHOICES: &[(&str, &str)] = &[
    ("Low-pass", "ローパス"),
    ("High-pass", "ハイパス"),
    ("Band-pass", "バンドパス"),
    ("Notch", "ノッチ"),
    ("Sine", "サイン波"),
    ("Square", "矩形波"),
    ("Saw", "ノコギリ波"),
    ("Triangle", "三角波"),
    ("Noise", "ノイズ"),
    ("Soft (tanh)", "ソフト (tanh)"),
    ("Bypass", "バイパス"),
    ("Open", "開放型"),
    ("Closed", "密閉型"),
    ("Hard clip", "ハードクリップ"),
    ("Fold", "フォールド"),
    ("Bitcrush", "ビットクラッシュ"),
    ("Free", "フリー"),
    ("Draft", "軽量"),
    ("Standard", "標準"),
    ("High", "高精度"),
    // The delay's note values read the same in any language; the entries exist so the
    // completeness test can tell a considered label from a forgotten one.
    ("1/1", "1/1"),
    ("1/2.", "1/2."),
    ("1/2", "1/2"),
    ("1/4.", "1/4."),
    ("1/4", "1/4"),
    ("1/8.", "1/8."),
    ("1/8", "1/8"),
    ("1/4T", "1/4T"),
    ("1/8T", "1/8T"),
    ("1/16", "1/16"),
    ("1/16T", "1/16T"),
    ("1/32", "1/32"),
    ("1/64", "1/64"),
    ("Petal Cloud", "ペタルクラウド"),
    ("Crystal Shimmer", "クリスタルシマー"),
    ("Micro Glitch", "マイクログリッチ"),
    ("Melodica", "メロディカ"),
    ("Toy Piano", "トイピアノ"),
    ("Double 8' + 8'", "二列 8' + 8'"),
    ("Full 8' + 8' + 4'", "フル 8' + 8' + 4'"),
    ("Single 8'", "単列 8'"),
    ("Lute Stop", "リュートストップ"),
    ("Handpan", "ハンドパン"),
    ("Tongue Drum", "タングドラム"),
    ("Glass Harp", "グラスハープ"),
    ("Shakuhachi", "尺八"),
    ("Dizi", "笛子"),
    ("Pan Flute", "パンフルート"),
    ("Mura-iki", "ムラ息"),
    ("Flutter", "フラッター"),
    ("Erhu", "二胡"),
    ("Morin Khuur", "馬頭琴"),
    ("Hurdy-Gurdy", "ハーディ・ガーディ"),
    ("Bowed", "擦奏（弓・ホイール）"),
    ("Section", "セクション"),
    ("Violin", "バイオリン"),
    ("Viola", "ビオラ"),
    ("Cello", "チェロ"),
    ("Contrabass", "コントラバス"),
    ("Marimba", "マリンバ"),
    ("Vibraphone", "ビブラフォン"),
    ("Xylophone", "シロフォン"),
    ("Glockenspiel", "グロッケンシュピール"),
    ("Celesta", "チェレスタ"),
    ("Tine", "タイン（金属の舌）"),
    ("Reed", "リード（金属片）"),
    ("Clavinet", "クラビネット"),
    ("Classic", "クラシック"),
    ("Formant", "フォルマント"),
    ("Glass", "グラス"),
    ("Metallic", "メタリック"),
    ("Wavetable", "ウェーブテーブル"),
    ("Warp Sync", "ワープシンク"),
    ("Wavefold", "ウェーブフォールド"),
    ("FM 2x2", "FM 2x2"),
    ("FM 4-Op", "FM 4オペレーター"),
    ("Koto", "箏"),
    ("Shamisen", "三味線"),
    ("Ukulele", "ウクレレ"),
    ("Normal", "通常"),
    ("Alto", "アルト"),
    ("Tenor", "テナー"),
    ("Soprano", "ソプラノ"),
    ("Baritone", "バリトン"),
    ("Growl", "グロウル"),
    ("Subtone", "サブトーン"),
    ("Tonewheel", "トーンホイール"),
    ("Pipe", "パイプオルガン"),
    ("Cathedral", "大聖堂オルガン"),
    ("Combo", "コンボオルガン"),
    ("House", "ハウスオルガン"),
    ("Accordion", "アコーディオン"),
    ("Harmonica", "ハーモニカ"),
    ("Off", "オフ"),
    ("2nd Harmonic", "第2倍音"),
    ("3rd Harmonic", "第3倍音"),
    ("Pluck", "指・ピック弾き"),
    ("Slap", "スラップ（サムとプル）"),
    ("Thumb", "サムピング"),
    ("Pop", "プル"),
    ("Harmonics", "ハーモニクス"),
    ("Arco", "アルコ（弓で弾く）"),
    ("Pizzicato", "ピチカート"),
    ("Bowed tremolo", "弓のトレモロ"),
    ("Ordinary", "通常"),
    ("Flutter-tongue", "フラッタータンギング"),
    ("Trumpet", "トランペット"),
    ("Horn", "ホルン"),
    ("Trombone", "トロンボーン"),
    ("Tuba", "テューバ"),
    ("Whistle", "ホイッスル"),
    ("Flute", "フルート"),
    ("Piccolo", "ピッコロ"),
    ("Clarinet", "クラリネット"),
    ("Oboe", "オーボエ"),
    ("Cor anglais", "コーラングレ"),
    ("Bassoon", "ファゴット"),
    ("Physical Saxophone", "サックス"),
    ("Alto saxophone", "アルトサックス"),
    ("Tenor saxophone", "テナーサックス"),
    ("Soprano saxophone", "ソプラノサックス"),
    ("Baritone saxophone", "バリトンサックス"),
    ("Growl tenor sax", "グロウル・テナーサックス"),
    ("Subtone alto sax", "サブトーン・アルトサックス"),
    ("Single", "単打"),
    ("Roll", "ロール"),
    ("Struck", "打奏"),
    ("Rubbed", "擦奏"),
    ("Straight", "ストレート"),
    ("Offbeat", "裏拍"),
    ("Tresillo", "トレシージョ"),
    ("Gallop", "ギャロップ"),
    ("Syncopated", "シンコペーション"),
    ("Stutter", "スタッター"),
    ("Pulse", "パルス"),
    ("Cup", "カップ"),
    ("Harmon", "ハーモン"),
    ("Cast bell", "鋳造ベル"),
    ("Tubular bell", "チューブラーベル"),
    ("Handbell", "ハンドベル"),
    ("Singing bowl", "シンギングボウル"),
    ("Rubbed singing bowl", "擦奏シンギングボウル"),
    ("Guitar", "ギター"),
    ("Piano soundboard", "ピアノの響板"),
    ("Dulcimer", "ダルシマー"),
    ("Speaker cabinet", "スピーカーキャビネット"),
    ("1x12 Open", "1x12 オープン"),
    ("2x12 Open", "2x12 オープン"),
    ("4x12 Closed", "4x12 クローズド"),
    ("1x10 Vintage", "1x10 ヴィンテージ"),
    ("Song chords", "曲のコード"),
    ("Song key", "曲のキー"),
    ("Fixed", "固定"),
    ("Drone", "ドローン（主音と5度）"),
    ("Major", "メジャー"),
    ("Minor", "マイナー"),
    ("Pentatonic", "ペンタトニック"),
    ("Head 1", "ヘッド1"),
    ("Heads 1+2", "ヘッド1+2"),
    ("Heads 1+3", "ヘッド1+3"),
    ("Heads 1+2+3", "ヘッド1+2+3"),
    // Valve type numbers read the same in either language.
    ("12AX7", "12AX7"),
    ("12AT7", "12AT7"),
    ("12AU7", "12AU7"),
    ("Stop", "停止"),
    ("Chorale", "コラール（低速）"),
    ("Tremolo", "トレモロ（高速）"),
    ("Ocarina", "オカリナ"),
    ("Blown Bottle", "ボトルブロー"),
    ("Xun", "塤（シュン）"),
    ("Overblown Chiff", "強息チフ"),
    ("Sitar", "シタール"),
    ("Banjo", "バンジョー"),
    ("Oud", "ウード"),
    ("Bagpipe", "バグパイプ"),
    ("Shanai", "シャハナイ"),
    ("Duduk", "ドゥドゥク"),
    ("Grace Cut", "グレースカット装飾"),
    ("Taiko", "和太鼓"),
    ("Melodic Tom", "メロディックタム"),
    ("Synth Drum", "シンセドラム"),
    ("Agogo", "アゴゴ"),
    ("Woodblock", "ウッドブロック"),
    ("Stick", "スティック"),
    ("Brush", "ワイヤーブラシ"),
    ("Orchestra", "オーケストラ打楽器"),
    // Prism Synth choices
    ("1/4D", "付点4分"),
    ("1/8D", "付点8分"),
    ("2/1", "2小節"),
    ("4/1", "4小節"),
    ("12 dB", "12 dB/oct"),
    ("24 dB", "24 dB/oct"),
    ("Free (Hz)", "フリー (Hz)"),
    ("Poly", "ポリフォニック"),
    ("Mono", "モノフォニック"),
    ("Serial", "直列"),
    ("Parallel", "並列"),
    ("Split", "スプリット"),
    ("White", "ホワイトノイズ"),
    ("Pink", "ピンクノイズ"),
    ("Crackle", "クラックル"),
    ("Basic Shapes", "基本波形"),
    ("Analog Saw-Pulse", "アナログ・ソー／パルス"),
    ("Digital PWM", "デジタル PWM"),
    ("FM Pluck", "FM プラック"),
    ("Formant Vowel", "フォルマント母音"),
    ("Harmonic Series", "倍音列"),
    ("Monster Growl", "モンスターグロウル"),
    ("Metallic Comb", "メタリックコム"),
    ("Organ Drawbar", "オルガンドローバー"),
    ("Choir Pad", "クワイアパッド"),
    ("Folded Sine", "フォールドサイン"),
    ("Acid 303", "アシッド 303"),
    ("Sync Sweep", "シンクスイープ"),
    ("Center Drop", "センタードロップ"),
    ("Sub Octave", "サブオクターブ"),
    ("Fifth", "5度"),
    ("Power Chord", "パワーコード"),
    ("Harmonic", "倍音"),
    ("Shepard", "シェパード"),
    ("Sync (1/2 Win)", "シンク (半窓)"),
    ("Sync (Full Win)", "シンク (全窓)"),
    ("Bend +", "ベンド＋"),
    ("Bend -", "ベンド−"),
    ("Bend +/-", "ベンド±"),
    ("PWM", "パルス幅変調"),
    ("Asym", "非対称"),
    ("Mirror", "ミラー"),
    ("Flip", "フリップ"),
    ("Quantize", "クオンタイズ"),
    ("FM (Next Osc)", "FM (次オシレーター)"),
    ("FM (Sub)", "FM (サブ)"),
    ("FM (Noise)", "FM (ノイズ)"),
    ("RM (Next Osc)", "RM (次オシレーター)"),
    ("AM (Next Osc)", "AM (次オシレーター)"),
    ("Spectral LP", "スペクトル LP"),
    ("Spectral HP", "スペクトル HP"),
    ("Spectral Comb", "スペクトルコム"),
    ("Spectral Shimmer", "スペクトルシマー"),
    ("Formant Shift", "フォルマントシフト"),
    ("Harmonic Stretch", "倍音ストレッチ"),
    ("Smear", "スメア"),
    ("Analog SVF", "アナログ SVF"),
    ("Dirty SVF", "ダーティ SVF"),
    ("Ladder", "ラダー"),
    ("Diode", "ダイオード"),
    ("Notch SVF", "ノッチ SVF"),
    ("Comb", "コム"),
    ("Trigger", "トリガー"),
    ("Perlin", "パーリンノイズ"),
    ("Sample & Hold", "サンプル＆ホールド"),
    ("Sine Interp", "サイン補間"),
    ("Lorenz Chaos", "ローレンツカオス"),
    ("Hard Clip", "ハードクリップ"),
    ("Bright", "ブライト"),
    // Pitch names read the same in either language.
    ("C", "C"),
    ("C#", "C#"),
    ("D", "D"),
    ("D#", "D#"),
    ("E", "E"),
    ("F", "F"),
    ("F#", "F#"),
    ("G", "G"),
    ("G#", "G#"),
    ("A", "A"),
    ("A#", "A#"),
    ("B", "B"),
];

const PARAMETER_DESCRIPTIONS: &[(&str, &str)] = &[
    // Performance processor kinds (auris_core::PerformanceKind::description)
    (
        "Delays offbeat notes to give a straight rhythm a swung groove.",
        "裏拍を遅らせて、イーブンなリズムにスイング感（跳ね）を加えます。",
    ),
    (
        "Shortens every note proportionally to make playing tighter or more staccato.",
        "すべての音の長さを一定の割合で短くし、歯切れのよい演奏にします。",
    ),
    (
        "Extends each note toward the next onset, filling gaps and rests without shortening already overlapping notes.",
        "各音を次の発音タイミングまで伸ばして隙間や休符を埋めます。すでに重なっている音は短くしません。",
    ),
    (
        "Reads the written score deterministically to add melodic contour, chord voicing balance, pitch-register tilt, and contextual articulation.",
        "楽譜の並びから旋律の抑揚・和音の声部バランス・音域バランス・音のつながりを自動的に読み取って演奏します。",
    ),
    (
        "Applies score dynamic markings (pp to ff, sfz, fp, and crescendo/decrescendo hairpins) placed on the piano roll.",
        "ピアノロール上に配置した強弱記号（pp〜ff・sfz・fp・クレッシェンド／デクレッシェンド）に従って強弱をつけます。",
    ),
    (
        "Adds human timing and velocity wander, phrase swell, beat accents, push/lay-back, and ensemble sync.",
        "人間らしいタイミングや強弱のゆらぎ、フレーズの抑揚、拍アクセント、前ノリ／後ノリ、アンサンブル同期を加えます。",
    ),
    (
        "Spreads chord notes across strings like a strumming hand, with up/down direction and rhythmic hand motion.",
        "和音の各音を少しずつずらして、ギターなどのストロークやアルペジオのような弾き方にします。",
    ),
    (
        "Inserts quiet auxiliary ghost notes on empty grid positions to add rhythmic texture.",
        "空いているグリッド位置に小さなゴーストノートを自動挿入し、リズムにニュアンスを加えます。",
    ),
    (
        "Adds a harmony voice at a chosen interval following the song's scale, active chord, or fixed semitones.",
        "曲のスケールやコード進行、または固定半音に沿って、指定した度数のハモリ音を追加します。",
    ),
    (
        "Turns held chords into rhythmic arpeggio patterns on a step grid with full note-level control.",
        "同時に鳴らしている和音をステップグリッドに沿ってアルペジオに変換します。元のノート単位で細かく制御できます。",
    ),
    (
        "Subdivides sustained notes into rhythmic repetitions, tremolos, or drum rolls.",
        "一定以上の長さで鳴らしている音を、指定した間隔の連打やロールに変換します。",
    ),
    (
        "Generates pitch-bend and brightness gestures such as scoops, vibrato, falls, glides, and intonation drift.",
        "しゃくり・ビブラート・フォール・グライド・音色の明るさ・音程のゆらぎなど、単旋律の表情を自動生成します。",
    ),
    // Performance parameters (auris_core::PerformanceKind::descriptors)
    (
        "How far offbeat notes are delayed. 50% is straight; around 67% gives a triplet swing feel.",
        "裏拍をどれだけ遅らせるかを設定します。50%でイーブン、67%前後で3連符に近い跳ねになります。",
    ),
    (
        "The rhythmic grid whose offbeats are delayed (eighth notes or sixteenth notes).",
        "スイングを適用するリズムの単位（8分音符または16分音符）を選びます。",
    ),
    (
        "Fraction of each note's written length that is held. Lower values produce shorter, more detached notes.",
        "元の音価に対して音を伸ばす割合です。下げるほど短く歯切れのよいスタッカートになります。",
    ),
    (
        "Fraction of the gap to the next note onset that is filled. 100% connects notes seamlessly.",
        "次の発音までの隙間のうち何割を埋めるかを設定します。100%で次の音までぴったり繋ぎます。",
    ),
    (
        "Random micro-timing wander around the written beat, giving the part a looser human feel.",
        "発音タイミングに自然な微細なゆらぎを加え、機械的な揃い方を和らげます。",
    ),
    (
        "Random variation in note velocity so repeated strikes do not sound identical.",
        "音の強弱（ベロシティ）に自然なばらつきを加え、同じ強さが続く単調さを和らげます。",
    ),
    (
        "Adds a gentle crescendo and decrescendo arch across each phrase.",
        "フレーズ全体にかけて山なりのクレッシェンド／デクレッシェンドをつけます。",
    ),
    (
        "Shifts emphasis between on-beats (+) and off-beats (−). Zero leaves written dynamics unchanged.",
        "プラスで表拍を、マイナスで裏拍を強調します。0%で強調なしになります。",
    ),
    (
        "Pushes notes slightly ahead of the beat (−) for urgency or lays them back (+) for a relaxed groove.",
        "マイナスで拍よりわずかに前（前ノリ）、プラスで後ろ（後ろノリ）に発音をずらします。",
    ),
    (
        "Blends this clip's timing and velocity wander with other clips in the same ensemble group so parts breathe together.",
        "同じアンサンブルグループ内の他トラックとタイミング・強弱のゆらぎを連動させ、一体感を出します。",
    ),
    (
        "Shapes dynamics from the melody: higher and longer notes play stronger, while phrase endings arrive slightly later and softer.",
        "メロディーの形に合わせて強弱をつけます。高い音や長い音を強調し、フレーズ末尾をわずかに弱く遅らせます。",
    ),
    (
        "Balances chords so the top melody note stands out slightly ahead while inner and bass voices step back.",
        "和音の中で最上声のメロディーをわずかに前に出して際立たせ、内声や低音を抑えてバランスを整えます。",
    ),
    (
        "Adjusts note connections by context: stepwise legato overlaps slightly, leaps breathe, and repeated notes lift cleanly.",
        "音のつながりを文脈に応じて調整します。順次進行は滑らかに重ね、跳躍は息継ぎを入れ、同音連打は歯切れよく切ります。",
    ),
    (
        "Tilts velocity by pitch relative to the clip's median note: positive (+) plays higher pitches stronger and lower pitches softer; negative (−) emphasizes lower pitches.",
        "クリップの中央音高を基準に音高ごとの強さを傾けます。プラスで高い音ほど強く・低い音ほど弱く、マイナスで低い音を強調して弾きます。",
    ),
    (
        "How strongly the clip's dynamic markings (pp..ff, sfz, fp, hairpins) shape note velocity and expression.",
        "クリップ上の強弱記号（pp〜ff・sfz・fp・松葉）をベロシティや表情にどれだけ反映するかを調整します。",
    ),
    (
        "Dynamic range between softest (ppp) and loudest (fff) markings. 60% matches standard notation steps.",
        "最弱（ppp）から最強（fff）までの強弱差の広さです。60% が標準的な楽譜の段階幅になります。",
    ),
    (
        "Also derives a smooth MIDI Expression (CC11) curve so sustained instruments swell and fade across hairpins during held notes.",
        "オンにすると MIDI Expression（CC11）カーブも自動生成し、弦楽器や管楽器の伸ばした音の途中でも滑らかにクレッシェンド／デクレッシェンドさせます。",
    ),
    (
        "Total time from the first to the last note in a chord stroke. Higher values create a slower roll.",
        "和音の最初の音から最後の音までのずらし幅です。大きいほどゆったりとしたストロークになります。",
    ),
    (
        "Order in which chord pitches are struck: low to high (downstroke), high to low (upstroke), or alternating.",
        "和音を鳴らす順番（低音からダウン、高音からアップ、または交互のオルタネイト）を選びます。",
    ),
    (
        "Relative loudness of upstrokes compared to the written chord velocity.",
        "アップストローク時の強さ（ベロシティ）の割合です。",
    ),
    (
        "Adds extra emphasis to the lowest pitches on downstrokes, tapering toward the top.",
        "ダウンストローク時に低音側の弦ほど強く弾くアクセントを加えます。",
    ),
    (
        "Fixed time between adjacent strings. When above 0 ms, replaces total spread so larger chords take longer to sweep.",
        "隣り合う弦ごとの発音間隔です。0 ms より大きくすると、ストローク幅の代わりに音数に応じた時間で弾きます。",
    ),
    (
        "Adds natural variation to stroke speed and string spacing so each strum sounds slightly different.",
        "ストロークの速さや弦間隔に自然なばらつきを加え、毎回同じ機械的な鳴り方になるのを防ぎます。",
    ),
    (
        "What advances alternating down/up direction: every played chord, or a continuous 8th/16th hand motion including rests.",
        "ダウン／アップを切り替える基準です。打鍵ごと、または休符も含めた8分・16分の空振りリズムで切り替えます。",
    ),
    (
        "Limits upstrokes to only the highest N pitches of a chord, or strikes all pitches.",
        "アップストローク時に鳴らす高音側の音数を制限します。「すべての音」で全音を鳴らします。",
    ),
    (
        "Probability of inserting a ghost note at each eligible empty grid position.",
        "条件に合う空きグリッド位置にゴーストノートを挿入する確率です。",
    ),
    (
        "Loudness of inserted ghost notes relative to the preceding written note or chord.",
        "直前のノートや和音に対するゴーストノートの強さ（音量）の割合です。",
    ),
    (
        "Duration of each inserted ghost note in milliseconds.",
        "挿入されるゴーストノート1音あたりの長さ（ミリ秒）です。",
    ),
    (
        "Which empty grid positions are eligible for ghost notes: 16ths, offbeats, pickups before the next hit, or a repeating bar pattern.",
        "ゴーストノートを置く候補位置（16分音符の空き、裏拍、次の音の直前、1小節の繰り返しパターン）を選びます。",
    ),
    (
        "How often a repeating ghost pattern varies from bar to bar.",
        "繰り返しパターン使用時に、小節ごとに配置を変化させる度合いです。",
    ),
    (
        "Avoids placing ghost notes after the final note or across long rests.",
        "オンにすると、フレーズ末尾の余韻や長い休符にはゴーストノートを入れないようにします。",
    ),
    (
        "Maximum gap in beats still considered active when preserving rests; longer gaps stay silent.",
        "「休符を守る」がオンのとき、この拍数より長い空白にはゴーストノートを入れません。",
    ),
    (
        "How the harmony pitch is chosen: diatonic scale degrees, active chord tones, or fixed semitones.",
        "ハモリ音の選び方（曲のスケール、現在のコード構成音、または固定半音）を選びます。",
    ),
    (
        "Musical interval of the added harmony voice above (+) or below (−) each note.",
        "元の音から上（＋）または下（−）にどれだけの度数でハモリ音を加えるかを設定します。",
    ),
    (
        "Loudness of the harmony voice relative to the original note.",
        "元の音に対するハモリ音の強さ（音量）の割合です。",
    ),
    (
        "Keep the original notes alongside the harmony voice. Turn off to output only the harmony voice.",
        "オンで原音とハモリを重ねます。オフにするとハモリ声部だけを出力します。",
    ),
    (
        "Delays the harmony voice slightly in milliseconds for a wider ensemble feel.",
        "ハモリ音の発音をわずかに遅らせて（ミリ秒）、重なりや厚みを出します。",
    ),
    (
        "Rhythmic step duration of each arpeggiated note.",
        "アルペジオで1音ずつ鳴らすリズムの細かさ（ステップ幅）を設定します。",
    ),
    (
        "Order in which held pitches are stepped through.",
        "押さえている和音を鳴らす順番（上昇・下降・往復・ランダム）を選びます。",
    ),
    (
        "Number of octaves the arpeggio spans upward from the held notes.",
        "元の和音から上方向に何オクターブ分まで展開するかを設定します。",
    ),
    (
        "Fraction of each arpeggio step that is held.",
        "アルペジオの1ステップに対して音を伸ばす長さの割合です。",
    ),
    (
        "Keep stepping locked to the beat grid, or restart from step 1 whenever the held chord changes.",
        "拍グリッドに同期して進めるか、押さえている和音が変わるたびに先頭から弾き直すかを選びます。",
    ),
    (
        "Rhythmic interval between repeated strikes.",
        "連打する音の間隔（リズムの細かさ）を設定します。",
    ),
    (
        "Minimum written note length to subdivide; shorter notes play once unchanged.",
        "連打に変換する元のノートの最小の長さです。これより短い音はそのまま1回だけ鳴ります。",
    ),
    (
        "Fraction of each repetition step that is held.",
        "連打1発あたりの音の長さの割合です。",
    ),
    (
        "Dynamic contour across the repetitions: flat, crescendo, decrescendo, or beat accents.",
        "連打中の強弱の変化（一定・だんだん強く・だんだん弱く・拍頭アクセント）を選びます。",
    ),
    (
        "Align repeated hits to the clip's beat grid rather than spacing from each note's start.",
        "オンにすると、各ノートの開始位置ではなくクリップの拍グリッドに合わせて連打します。",
    ),
    (
        "How many semitones below the target pitch a note bends up from at its attack.",
        "音の出だしを目標音程よりどれだけ低い位置からしゃくり上げるか（半音単位）を設定します。",
    ),
    (
        "Duration of the attack scoop in milliseconds (capped at half the note length).",
        "しゃくり上げにかける時間（ミリ秒）です。音の長さの半分までが上限になります。",
    ),
    (
        "Depth of pitch vibrato on sustained notes, in semitones.",
        "伸ばした音にかけるビブラートの深さ（音程の揺れ幅・半音単位）です。",
    ),
    (
        "Speed of the vibrato oscillation in cycles per second (Hz).",
        "ビブラートの揺れる速さ（1秒あたりの回数・Hz）です。",
    ),
    (
        "Delay in milliseconds after a note starts before vibrato fades in.",
        "発音してからビブラートがかかり始めるまでの待ち時間（ミリ秒）です。",
    ),
    (
        "Adds natural irregularity to vibrato depth and rate so it sounds less mechanical.",
        "ビブラートの深さや速さに自然な揺らぎを加え、機械的な周期感を和らげます。",
    ),
    (
        "How many semitones the pitch drops off at the end of a note.",
        "音の終わり際に音程をどれだけ下げるか（フォールの深さ・半音単位）を設定します。",
    ),
    (
        "Duration of the release fall in milliseconds (capped at half the note length).",
        "フォールにかける時間（ミリ秒）です。音の長さの半分までが上限になります。",
    ),
    (
        "Smoothly slides pitch across connected melodic notes. Zero disables pitch glides.",
        "連続するメロディー音の境目を滑らかに音程移動（グライド）でつなぐ時間です。0 ms でオフになります。",
    ),
    (
        "Darkens softer notes via the brightness controller (CC74), mirroring how acoustic instruments lose upper harmonics when played softly.",
        "弱く弾いた音ほど音色を暗くする度合い（CC74）です。生楽器が弱奏時に高次倍音を失う変化を再現します。",
    ),
    (
        "Adds subtle, player-like pitch drift off strict equal temperament on each note.",
        "各音の音程に平均律からのわずかな揺らぎを加え、生演奏らしいニュアンスを出します。",
    ),
    // Physical instrument parameters (auris-synth)
    (
        "Playing technique: Pluck, Slap (thumb low, pop high), Thumb, Pop, or Harmonics.",
        "奏法を切り替えます（通常ピッキング、低音サム／高音プルのスラップ、サム固定、プル固定、ハーモニクス）。",
    ),
    (
        "Playing technique such as normal pluck or harmonics.",
        "通常ピッキングやハーモニクスなどの奏法を切り替えます。",
    ),
    (
        "Fretboard slide and string squeak level. Lower to 0 under high-gain guitar amps so squeaks do not overpower the tone.",
        "フレット上の指移動や弦こすれノイズの音量です。ハイゲインのアンプを使うときは 0 に下げるとノイズを抑えられます。",
    ),
    (
        "Velocity threshold below which short notes sound as muted dead notes (cutting scratches).",
        "この強さより弱く短いノートを、カッティングのブラッシング（デッドノート）として鳴らします。",
    ),
    (
        "Maximum duration in seconds for a soft note to trigger a muted dead-note sound.",
        "弱いノートをデッドノート（ミュート音）として扱う最大の長さ（秒）です。",
    ),
    (
        "Number of simultaneous string players (1 for solo, higher for ensemble section).",
        "同時に演奏する弦楽器の人数です（1 でソロ、増やすとアンサンブル編成になります）。",
    ),
    (
        "Bowed string body model (Auto by register, Violin, Viola, Cello, or Contrabass).",
        "擦弦楽器のボディモデルを選びます（音域自動・ヴァイオリン・ヴィオラ・チェロ・コントラバス）。",
    ),
    (
        "Playing technique: Arco (bowed), Pizzicato (plucked), or Tremolo.",
        "奏法を切り替えます（アルコ／弓弾き、ピッツィカート／指弾き、トレモロ）。",
    ),
    (
        "Adds realistic bow-direction reversals on held or repeated notes.",
        "伸ばす音や同音連打に自然な弓の返し（ボウチェンジ）を加えます。",
    ),
    (
        "Left-hand finger tap and string contact noise on slurred note changes.",
        "スラーで音程が変わる際の左指の押弦ノイズの音量です。",
    ),
    // Built-in effects (auris-dsp and auris-synth/resonators)
    (
        "Built-in 16-step rhythmic pattern that controls which steps open the gate.",
        "ゲートを開くステップを決める内蔵の16ステップ・リズムパターンです。",
    ),
    (
        "Note value of each step in the pattern, locked to the song tempo.",
        "曲のテンポに同期する、パターン内1ステップあたりの音価です。",
    ),
    (
        "Portion of each active step that stays open; lower values sound more staccato, 100% ties consecutive steps.",
        "有効なステップでゲートが開いたままになる割合です。小さいほどスタッカートになり、100%で連続するステップがつながります。",
    ),
    (
        "Fade-in time in milliseconds when a step opens, preventing clicks or creating swells.",
        "ステップが開くときのフェードイン時間（ミリ秒）です。クリック音を防いだり、立ち上がりを滑らかにしたりします。",
    ),
    (
        "Fade-out time in milliseconds when a step closes.",
        "ステップが閉じるときのフェードアウト時間（ミリ秒）です。",
    ),
    (
        "Delays every second step for a shuffled groove; 0% is straight.",
        "2ステップごとに裏側のステップを遅らせてシャッフル感を出します（0%でストレート）。",
    ),
    (
        "How deeply closed steps attenuate the signal; 100% mutes completely, lower values create rhythmic tremolo.",
        "閉じたステップで音をどれだけ減衰させるかです。100%で完全に無音になり、下げるとリズミカルなトレモロになります。",
    ),
    (
        "Listener-relative horizontal position in metres; negative is left, positive is right.",
        "リスナーから見た左右の位置（m）。負が左、正が右です。",
    ),
    (
        "Listener-relative depth in metres; positive is in front, negative is behind.",
        "リスナーから見た前後の位置（m）。正が前方、負が後方です。",
    ),
    (
        "Listener-relative height in metres; positive is above, negative is below.",
        "リスナーから見た上下の高さ（m）。正が上方、負が下方です。",
    ),
    (
        "Balance between the dry input and the binaurally spatialized output.",
        "原音とバイノーラル立体音響出力のバランスです。",
    ),
    (
        "Speed of the chorus modulation LFO in cycles per second (Hz).",
        "コーラスの揺れを生み出す LFO の速さ（1秒あたりの回数・Hz）です。",
    ),
    (
        "Delay sweep width in milliseconds; higher values create richer pitch movement.",
        "ディレイ時間の揺れ幅（ミリ秒）です。大きいほど豊かな音程の揺らぎと厚みが出ます。",
    ),
    (
        "Dry/wet balance between the original signal (0%) and the modulated chorus voices (100%).",
        "原音（0%）とコーラス音（100%）の混ぜ具合です。",
    ),
    (
        "Input level in dBFS above which gain reduction begins (also applies to the sidechain key when connected).",
        "圧縮（ゲインリダクション）が始まる入力レベル（dBFS）です。サイドチェイン接続時はキー信号に適用されます。",
    ),
    (
        "Amount of compression above threshold; 4:1 reduces 4 dB of excess input to 1 dB.",
        "スレッショルドを超えた音量をどれだけ圧縮するかの比率です。4:1 なら超過分 4 dB を 1 dB に抑えます。",
    ),
    (
        "How quickly gain reduction engages after the signal crosses the threshold.",
        "スレッショルドを超えてから圧縮がかかるまでの速さ（ミリ秒）です。",
    ),
    (
        "How quickly gain recovers once the signal falls back below the threshold.",
        "スレッショルドを下回ってから圧縮が解除されるまでの速さ（ミリ秒）です。",
    ),
    (
        "Transition width around the threshold; 0 dB is a hard knee, higher values smooth the onset.",
        "スレッショルド付近の圧縮のかかり始めの滑らかさです。0 dB でハードニー、上げるほど自然なソフトニーになります。",
    ),
    (
        "Output gain applied after compression to compensate for loudness reduction.",
        "圧縮で下がった音量を補うための出力ゲイン（dB）です。",
    ),
    (
        "Dry/wet blend; lower values create parallel compression while keeping dry transients.",
        "原音と圧縮音のミックス比率です。下げると原音のアタックを残したパラレルコンプレッションになります。",
    ),
    (
        "Delay time in milliseconds when Sync is set to Free.",
        "同期（Sync）が「フリー」のときのディレイ時間（ミリ秒）です。",
    ),
    (
        "Fraction of each echo fed back into the delay line; higher values create longer repeat trails.",
        "やまびこを再び入力へ戻す割合です。上げるほど繰り返しが長く続きます。",
    ),
    (
        "Low-pass cutoff inside the feedback loop; lower frequencies make each repeat darker.",
        "フィードバック経路内のローパス周波数です。下げるほど繰り返すたびに高域が丸く暗くなります。",
    ),
    (
        "Dry/wet balance; set to 100% when using the delay on a dedicated return bus.",
        "原音とディレイ音のバランスです。センド先の専用バスに挿す場合は 100% にします。",
    ),
    (
        "Alternates echoes between the left and right stereo channels.",
        "やまびこを左右チャンネル交互に跳ね返らせるピンポンディレイを切り替えます。",
    ),
    (
        "Locks the delay time to a rhythmic note division of the song tempo, or Free for milliseconds.",
        "曲のテンポの音価（4分・付点8分など）にディレイ時間を同期させるか、ミリ秒指定（フリー）を選びます。",
    ),
    (
        "Pre-shaper input gain in dB; higher drive pushes the signal harder into saturation or clipping.",
        "歪み回路の手前の入力ゲイン（dB）です。上げるほど強く歪みます。",
    ),
    (
        "Waveshaping circuit: Soft Clip, Hard Clip, Wavefold, or Bitcrush.",
        "歪み方の種類（ソフトクリップ・ハードクリップ・ウェーブフォールド・ビットクラッシュ）を選びます。",
    ),
    (
        "Quantisation resolution used in Bitcrush mode; lower values add lo-fi digital grit.",
        "ビットクラッシュ時の量子化ビット深度です。下げるほどローファイなデジタル歪みになります。",
    ),
    (
        "Post-distortion output trim in dB.",
        "歪み処理後の出力音量調整（dB）です。",
    ),
    (
        "Dry/wet balance between the clean signal (0%) and distorted output (100%).",
        "クリーンな原音（0%）と歪ませた音（100%）の混ぜ具合です。",
    ),
    (
        "Enables or bypasses this EQ band.",
        "この EQ バンドの有効／バイパスを切り替えます。",
    ),
    (
        "Centre or cutoff frequency of this EQ band in Hz.",
        "この EQ バンドの中心周波数またはカットオフ周波数（Hz）です。",
    ),
    (
        "Boost (+) or cut (−) in dB for shelf and bell bands (unused on high-pass/low-pass).",
        "シェルフ／ベル帯域のブースト（+）またはカット（−）量（dB）です（ハイパス／ローパスでは使用しません）。",
    ),
    (
        "Bandwidth or resonance Q; higher Q narrows bell bands and sharpens filter knees.",
        "帯域幅や共振の鋭さ（Q）です。高いほどベルが狭く、フィルターの肩が鋭くなります。",
    ),
    (
        "Filter response type: Low-Pass, High-Pass, Band-Pass, or Notch.",
        "フィルターの特性（ローパス・ハイパス・バンドパス・ノッチ）を選びます。",
    ),
    (
        "Filter cutoff or centre frequency in Hz; smoothed for clean automation sweeps.",
        "カットオフまたは中心周波数（Hz）です。滑らかに補間されるためオートメーションのスイープに適しています。",
    ),
    (
        "Emphasis peak around the cutoff frequency; 0.707 is flat Butterworth response.",
        "カットオフ付近の共振ピーク（レゾナンス）です。0.707 で癖のない平坦な特性になります。",
    ),
    (
        "Post-filter output gain in dB.",
        "フィルター通過後の出力ゲイン（dB）です。",
    ),
    (
        "Output level adjustment in dB; useful for trim automation without moving the main fader.",
        "出力音量の調整（dB）です。トラックのメインフェーダーを動かさずに音量オートメーションを書く用途にも使えます。",
    ),
    (
        "Stereo balance from hard left (−1) through centre (0) to hard right (+1).",
        "左右の定位バランスです。−1 で左端、0 で中央、+1 で右端になります。",
    ),
    (
        "Stereo spread: 0% collapses to mono, 100% is unchanged, up to 200% widens the sides.",
        "ステレオの広がり幅です。0% でモノラル、100% で変化なし、200% までサイド成分を広げられます。",
    ),
    (
        "Flips signal polarity by 180 degrees to resolve phase cancellation between layered tracks.",
        "信号の位相を 180 度反転します。重ねたトラック同士の位相打ち消しを直すときに使います。",
    ),
    (
        "Input level in dBFS above which the gate opens to let audio through.",
        "ゲートが開いて音を通す入力レベル（dBFS）です。これを下回ると減衰します。",
    ),
    (
        "How quickly the gate opens once the signal exceeds the threshold (ms).",
        "スレッショルドを超えてからゲートが開ききるまでの時間（ミリ秒）です。",
    ),
    (
        "Minimum time in milliseconds the gate stays open after falling below threshold.",
        "スレッショルドを下回ったあともゲートを開いたまま保つ最小時間（ミリ秒）です。",
    ),
    (
        "How smoothly the gate closes back down after the hold time expires (ms).",
        "ホールド時間経過後にゲートが閉じていく速さ（ミリ秒）です。",
    ),
    (
        "Maximum attenuation applied when closed; −80 dB silences completely, gentler values act as an expander.",
        "ゲートが閉じたときの最大減衰量（dB）です。−80 dB で完全無音、浅めなら自然なエキスパンダーになります。",
    ),
    (
        "Preamp input gain driving tube-style saturation (0-6 clean, 18-24 rhythm, 28-34 lead).",
        "プリアンプ入力ゲインです。0〜6 でクリーン、18〜24 でバッキング歪み、28〜34 でリード向けハイゲインになります。",
    ),
    (
        "Low-shelf tone control around 150 Hz.",
        "150 Hz 付近を調整する低域トーン（ローシェルフ）です。",
    ),
    (
        "Midrange peaking tone control around 750 Hz.",
        "750 Hz 付近を調整する中域トーン（ピーキング）です。",
    ),
    (
        "High-shelf tone control around 3 kHz.",
        "3 kHz 付近を調整する高域トーン（ハイシェルフ）です。",
    ),
    (
        "Speaker cabinet filter: Off (direct), Open (brighter), or Closed (tighter low end).",
        "スピーカーキャビネット特性です。バイパス（直結）、開放型（明るめ）、密閉型（締まった低域）を選びます。",
    ),
    (
        "Post-cabinet output level trim.",
        "キャビネット処理後の最終出力レベル調整（dB）です。",
    ),
    (
        "Input gain pushing the signal into the limiter ceiling.",
        "リミッターの上限に向けて信号を押し上げる入力ゲイン（dB）です。",
    ),
    (
        "Maximum true-peak output level allowed through the limiter.",
        "リミッターが出力を許可する最大トゥルーピーク上限（dBFS）です。",
    ),
    (
        "How quickly gain recovers after a peak is limited.",
        "ピークを抑え込んだあとに音量が元へ戻るまでの時間（ミリ秒）です。",
    ),
    (
        "Coarse pitch shift in whole semitones (−24 to +24) without changing timing.",
        "再生速度を変えずに音程を半音単位（−24〜+24）で上下させます。",
    ),
    (
        "Fine pitch shift in cents (100 cents = 1 semitone); small values create thick detuned doubling.",
        "セント単位（100 セント＝半音）の微細な音程調整です。わずかにずらして混ぜると厚いダブリングになります。",
    ),
    (
        "Crossfade grain window length in milliseconds; shorter preserves transients, longer smooths sustained tones.",
        "クロスフェードするグレイン窓の長さ（ミリ秒）です。短いとアタックを保ち、長いと伸びる音が滑らかになります。",
    ),
    (
        "Dry/wet balance between the original pitch (0%) and shifted voice (100%).",
        "元の音程（0%）とピッチシフト音（100%）のバランスです。",
    ),
    (
        "Length and scale of the simulated space; higher values produce longer reverb decay.",
        "仮想空間の広さと残響の長さです。上げるほど長いリバーブテイルになります。",
    ),
    (
        "High-frequency absorption in the reverb tail; higher damping yields a warmer, darker decay.",
        "残響の高域吸収（ダンピング）です。上げるほど高域が早く減衰し、温かく落ち着いた響きになります。",
    ),
    (
        "Stereo spread of the reverb tail from mono (0%) to full stereo (100%).",
        "残響のステレオ広がりです。0% でモノラル、100% で最大限のステレオ感になります。",
    ),
    (
        "Dry/wet balance; set to 100% when placing the reverb on a shared return bus.",
        "原音と残響のバランスです。共有リバーブバスに挿すときは 100% にします。",
    ),
    (
        "Gap in milliseconds before the reverb tail enters, keeping dry attacks clear and upfront.",
        "原音から残響が始まるまでのわずかな間（ミリ秒）です。設定するとボーカルや楽器の輪郭が前に残ります。",
    ),
    (
        "Sine carrier frequency in Hz; low rates give tremolo, audio rates create metallic sidebands.",
        "掛け合わせるサイン波キャリアの周波数（Hz）です。低速でトレモロ風、可聴域で金属的な倍音になります。",
    ),
    (
        "Dry/wet balance between the original signal (0%) and ring-modulated output (100%).",
        "原音（0%）とリング変調音（100%）のバランスです。",
    ),
    (
        "Boosts (+) or softens (−) the initial percussive transient of each hit in dB.",
        "一打ごとの立ち上がり（アタック）を強調（+）または和らげる（−）量（dB）です。",
    ),
    (
        "Boosts (+) or tightens (−) the body and decay tail following each transient in dB.",
        "アタックに続く余韻（サステイン）を伸ばす（+）または引き締める（−）量（dB）です。",
    ),
    (
        "Post-shaper output trim in dB.",
        "トランジェント処理後の出力音量調整（dB）です。",
    ),
    (
        "Resonant enclosure model: guitar, violin, cello, piano soundboard, dulcimer, or speaker cabinet.",
        "共鳴させる胴・箱のモデル（ギター・バイオリン・チェロ・ピアノ響板・ダルシマー・スピーカーキャビネット）を選びます。",
    ),
    (
        "Scales the enclosure size; larger values shift resonant body modes lower in pitch.",
        "胴の大きさの倍率です。大きくするほど共鳴周波数が低い音域へ下がります。",
    ),
    (
        "Dry/wet balance between the direct input (0%) and the resonant body output (100%).",
        "入力原音（0%）と胴共鳴音（100%）のバランスです。",
    ),
    (
        "Stereo spread of the radiated body modes from mono (0%) to wide stereo (100%).",
        "胴から放射される共鳴音のステレオ幅です（0% モノラル〜100% ワイド）。",
    ),
    (
        "Post-resonance output level trim in dB.",
        "共鳴処理後の出力レベル調整（dB）です。",
    ),
    (
        "Reverb tail decay time (RT60) of the vibrating steel plate in seconds.",
        "鋼板リバーブの残響減衰時間（RT60・秒）です。",
    ),
    (
        "High-frequency absorption across the plate; higher values tame bright shimmer.",
        "鋼板上の高域減衰です。上げるほど明るいシマー感を抑えて丸みを出します。",
    ),
    (
        "Relative dimensions of the steel plate; larger values lengthen and deepen the reflection field.",
        "鋼板の相対サイズです。大きくするほど反射が長く深い響きになります。",
    ),
    (
        "Gap in milliseconds before the plate splash enters, keeping dry attacks clear.",
        "原音からプレート残響が立ち上がるまでの待ち時間（ミリ秒）です。アタックの明瞭さを保ちます。",
    ),
    (
        "Dry/wet balance; set to 100% when using the plate reverb on a shared return bus.",
        "原音とプレート残響のバランスです。共有リターンバスでは 100% にします。",
    ),
    (
        "Stereo spread of the plate reverb tail from mono (0%) to full stereo (100%).",
        "プレート残響のステレオ広がりです（0% モノラル〜100% フルステレオ）。",
    ),
    (
        "Rotor speed target: Stop (brake), Chorale (slow), or Tremolo (fast), with mechanical ramp inertia.",
        "ローターの目標回転速度です。停止・コラール（低速）・トレモロ（高速）を慣性つきで切り替えます。",
    ),
    (
        "Level balance between the low-frequency drum rotor (−1) and the high-frequency horn (+1).",
        "低域ドラムローター（−1）と高域ホーン（+1）の音量バランスです。",
    ),
    (
        "Distance of the virtual microphones from the cabinet; closer mics intensify Doppler and sweep.",
        "キャビネットと仮想マイクの距離です。近づけるほどドップラー効果とうねりが強くなります。",
    ),
    (
        "Angle in degrees between the left and right microphones around the cabinet.",
        "キャビネット周囲の左右マイクの開き角度（度）です。",
    ),
    (
        "Cabinet amplifier overdrive feeding the horn and drum rotors.",
        "ホーンとドラムを駆動するキャビネットアンプのオーバードライブ量です。",
    ),
    (
        "Dry/wet balance between the direct signal (0%) and the rotary cabinet (100%).",
        "原音（0%）とロータリーキャビネット音（100%）のバランスです。",
    ),
    (
        "Reverb tail decay time of the three coiled springs in seconds.",
        "3本のコイルばねによる残響の減衰時間（秒）です。",
    ),
    (
        "Relative spring length; longer springs widen reflection spacing and deepen the tank tone.",
        "ばねの相対的な長さです。長いほど反射の間隔が広がり、深いタンクの響きになります。",
    ),
    (
        "Amount of dispersive chirp on each spring reflection, producing classic amp-reverb drip.",
        "ばね特有のチャープ分散の強さです。上げるほどアンプのリバーブらしい「ピチャン」とした跳ね返りが増します。",
    ),
    (
        "Input gain driving the spring tank into warm saturation.",
        "スプリングタンクへ送る入力ゲインです。上げると温かく飽和したドライブ感が加わります。",
    ),
    (
        "Low-pass cutoff shaping the brightness of the spring tank output in Hz.",
        "スプリングタンク出力の明るさを整えるローパス周波数（Hz）です。",
    ),
    (
        "Dry/wet balance; set to 100% when using the spring reverb on a shared return bus.",
        "原音とスプリング残響のバランスです。共有リターンバスでは 100% にします。",
    ),
    (
        "Stereo spread of the spring reflections from mono (0%) to wide stereo (100%).",
        "スプリング反射音のステレオ幅です（0% モノラル〜100% ワイド）。",
    ),
    (
        "How the unplayed strings are tuned: following Song Chords, Song Key, or Fixed root and scale.",
        "共鳴弦の調弦方式です。曲のコード追従・曲のキー追従・固定ルート＆スケールから選びます。",
    ),
    (
        "Root pitch class used when Tuning is set to Fixed (or when no song harmony is present).",
        "調弦が「固定」のとき（または曲のハーモニー未設定時）のルート音です。",
    ),
    (
        "Scale or drone intervals used when Tuning is set to Fixed.",
        "調弦が「固定」のときに共鳴弦へ割り当てるスケールまたはドローン音程です。",
    ),
    (
        "Number of sympathetic strings vibrating in parallel.",
        "同時に張られて共鳴する弦の本数です。",
    ),
    (
        "Starting octave of the lowest sympathetic string.",
        "最も低い共鳴弦を張り始めるオクターブです。",
    ),
    (
        "Ring-out time of excited sympathetic strings in seconds.",
        "共鳴して鳴り出した弦が減衰するまでの時間（秒）です。",
    ),
    (
        "Upper-harmonic shimmer and persistence of the resonating strings.",
        "共鳴弦の高次倍音のきらめきと伸びやすさを調整します。",
    ),
    (
        "Dry/wet balance between the direct input (0%) and the sympathetic string bloom (100%).",
        "原音（0%）と共鳴弦の響き（100%）のバランスです。",
    ),
    (
        "Stereo spread of the sympathetic string array across the stereo field.",
        "共鳴弦の配列をステレオ空間へ広げる幅です。",
    ),
    (
        "Base tape delay time in milliseconds, setting tape speed and low-end head bump.",
        "基本テープディレイ時間（ミリ秒）です。テープ速度と低域のヘッドバンプ特性も連動します。",
    ),
    (
        "Active playback head combination, creating single or multi-tap rhythmic echoes.",
        "使用する再生ヘッドの組み合わせです。単発またはマルチタップのリズミカルなエコーを作れます。",
    ),
    (
        "Amount of delayed tape signal fed back into the record head; above 100% self-oscillates.",
        "再生ヘッドから録音ヘッドへ戻すフィードバック量です。100% を超えると自己発振します。",
    ),
    (
        "Slow pitch drift from mechanical tape-transport speed variation.",
        "テープ走行系のゆっくりした速度ムラによる音程のうねり（ワウ）です。",
    ),
    (
        "Faster pitch warble from capstan and tape-tension irregularities.",
        "キャプスタンや張力変動による細かい音程の揺れ（フラッター）です。",
    ),
    (
        "Record-head input gain in dB pushing the magnetic oxide into warm hysteresis saturation.",
        "録音ヘッドへの入力ゲイン（dB）です。磁性体のヒステリシスによる温かいテープ飽和を生み出します。",
    ),
    (
        "Tape wear and head-gap loss; higher values roll off high frequencies and soften repeats.",
        "テープの経年劣化とヘッドギャップ損失です。上げるほど高域が落ちて柔らかいリピートになります。",
    ),
    (
        "Dry/wet balance; set to 100% when using the tape echo on a shared return bus.",
        "原音とテープエコーのバランスです。共有リターンバスでは 100% にします。",
    ),
    (
        "Triode tube model: 12AX7 (highest gain), 12AT7 (medium), or 12AU7 (warmest low gain).",
        "三極管のモデルを選びます。12AX7（高ゲイン）、12AT7（中ゲイン）、12AU7（温かく低ゲイン）。",
    ),
    (
        "Input gain in dB pushing the triode stage into asymmetric harmonic saturation.",
        "三極管ステージを非対称な倍音飽和へ押し込む入力ゲイン（dB）です。",
    ),
    (
        "Cathode bias operating point, shifting symmetry and even-order harmonic warmth.",
        "カソードバイアスの動作点です。波形の対称性と偶数次倍音の温かみを変化させます。",
    ),
    (
        "Output transformer core saturation adding low-frequency weight and gentle rounding.",
        "出力トランスの鉄心飽和です。低域の重みと高域の穏やかな丸みを加えます。",
    ),
    (
        "Post-tube output level trim in dB.",
        "真空管ステージ通過後の出力レベル調整（dB）です。",
    ),
    (
        "Guitar speaker enclosure model: 1x12 Open, 2x12 Open, 4x12 Closed, or 1x10 Vintage.",
        "ギター用スピーカー筐体の種類（1x12 オープン、2x12 オープン、4x12 クローズド、1x10 ヴィンテージ）を選びます。",
    ),
    (
        "Radial microphone placement from the bright dust cap (0%) to the warmer cone edge (100%).",
        "明るい中心のダストキャップ（0%）から温かみのあるコーン外周（100%）までのマイク位置を調整します。",
    ),
    (
        "Voice-coil spider excursion compression and subtle paper-cone edge breakup under heavy attack.",
        "強いピッキング時のスパイダー支持系の変位圧縮とコーン紙のわずかな歪みを加えます。",
    ),
    (
        "Scales the cabinet baffle and air volume; larger values shift resonances lower.",
        "キャビネットのバッフルと容積を拡大縮小します。大きくすると共鳴周波数が低くなります。",
    ),
    (
        "Short studio-room early reflections around the speaker cabinet.",
        "キャビネット周囲の短いスタジオ初期反射（空気感）を加えます。",
    ),
    (
        "Dry/wet balance between direct amp signal (0%) and speaker cabinet output (100%).",
        "アンプ直結音（0%）とキャビネット通過音（100%）のミックスバランスです。",
    ),
    (
        "Stereo spread of baffle modes and early room reflections from mono (0%) to wide stereo (100%).",
        "バッフル共鳴と初期反射のステレオ幅をモノラル（0%）からワイド（100%）まで調整します。",
    ),
    (
        "Post-cabinet output level trim in dB.",
        "キャビネット通過後の出力レベル調整（dB）です。",
    ),
    (
        "How closely the string grazes the ridge at the nut. The shamisen's own buzz; above 65% it is added to the koto and the ukulele too.",
        "上駒（糸巻側）の山の高さを調整し、弦が触れて生まれる「さわり」の倍音を加えます。三味線では全域で効き、65%を超えると箏やウクレレにも加わります。",
    ),
    (
        "Normal plucks once, Harmonics touches the middle of a string an octave lower, Tremolo picks back and forth for as long as the key is held.",
        "通常は1回撥弦し、ハーモニクスは1オクターブ下の弦の中央に触れて倍音を鳴らし、トレモロは鍵盤を押している間往復弾きを続けます。",
    ),
    (
        "Tonewheel organ, flue pipe organ, musette accordion, harmonica, melodica, cathedral reed tutti, 60s transistor combo organ or 90s house organ. Changing it stops the notes that are sounding.",
        "トーンホイール、フルーパイプ、ミュゼット・アコーディオン、ハーモニカ、メロディカ、大聖堂リード・トゥッティ、60年代コンボオルガン、90年代ハウスオルガンを切り替えます（変更時に発音中の音は停止します）。",
    ),
    (
        "Tonewheel: the 16' and 5 1/3' drawbars. Pipe: Bourdon 16'. Accordion: the low reed. Harmonica: an octave reed under the note.",
        "トーンホイールでは 16' と 5 1/3' ドローバー、パイプではブルドン 16'、アコーディオンとハーモニカでは低音側オクターブリードの量です。",
    ),
    (
        "Tonewheel: the 8' and 4' drawbars. Pipe: Principal and Gedackt 8'. Accordion and harmonica: the reeds at the played pitch.",
        "トーンホイールでは 8' と 4' ドローバー、パイプではプリンシパル／ゲダクト 8'、アコーディオンとハーモニカでは実音リードの量です。",
    ),
    (
        "Tonewheel: the 2 2/3' and 2' drawbars. Pipe: Octave 4'. Accordion: the high reed. Harmonica: how far the cupped hands are open.",
        "トーンホイールでは 2 2/3' と 2' ドローバー、パイプではオクターブ 4'、アコーディオンでは高音リード、ハーモニカでは手で作る共鳴室の開き具合です。",
    ),
    (
        "Tonewheel: the 1 3/5', 1 1/3' and 1' drawbars. Pipe: Quint and Superoctave. Accordion and harmonica: how bright the reeds are.",
        "トーンホイールでは 1 3/5'・1 1/3'・1' ドローバー、パイプではクイントとスーパーオクターブ、フリーリードではリードの倍音の明るさです。",
    ),
    (
        "Tonewheel only: a decaying second or third harmonic on the first key of a phrase. It sounds again once every key has been let go.",
        "トーンホイール専用：フレーズ最初の打鍵に減衰する第2または第3倍音を加えます（すべての鍵を離すと再装填されます）。",
    ),
    (
        "Tonewheel: the click of the key contacts. Pipe: chiff. Accordion and harmonica: the air that starts the reed.",
        "トーンホイールでは接点のキークリック、パイプでは発音時のチフ音、フリーリードではリードが鳴り始める風切り音です。",
    ),
    (
        "Tonewheel: preamp warmth. Harmonica: an overdriven microphone. Pipe and accordion: wind pressure, which brightens the tone.",
        "トーンホイールではプリアンプの温かみ、ハーモニカではマイクの歪み、パイプとアコーディオンでは風圧と明るさです。",
    ),
    (
        "Tonewheel: scanner chorus. Pipe: how far the ranks are tuned apart. Accordion: musette detuning. Harmonica: fluttering hands.",
        "トーンホイールではスキャナーコーラス、パイプではランク間の調律差、アコーディオンではミュゼットのデチューン、ハーモニカではハンドフラッターです。",
    ),
    (
        "Petal Cloud scatters overlapping grains around the sound, Crystal Shimmer blooms in octaves and fifths, Micro Glitch repeats short slices rhythmically.",
        "ペタルクラウドは重なり合う音の粒を周囲に散らし、クリスタルシマーはオクターブと5度の倍音粒子を咲かせ、マイクログリッチは短い断片をリズミカルに繰り返します。",
    ),
    (
        "Length of each grain; short is sparkling and textural, long is smooth. Sets the slice length in Micro Glitch when Sync is Free.",
        "1粒ごとの長さ（ミリ秒）です。短いときらびやかな粒子感になり、長いと滑らかに溶け合います（同期がフリーのときはマイクログリッチのスライス長になります）。",
    ),
    (
        "Grains started per second in the two cloud modes when Sync is Free; higher values overlap into a continuous texture.",
        "同期がフリーのときにクラウド系モードで1秒間に発音するグレイン数です。上げるほど重なり合って連続的なテクスチャになります。",
    ),
    (
        "Transposition of every grain in whole semitones, without changing the timing.",
        "タイミングを変えずに各グレインを半音単位で移調します。",
    ),
    (
        "How many grains jump a further octave, fifth or two octaves above Pitch.",
        "設定したピッチからさらに1オクターブ・完全5度・2オクターブ上へ跳躍する倍音グレインの割合です。",
    ),
    (
        "How far back in the recent sound grains are randomly picked from; in Micro Glitch it moves back by whole slices to stay in time.",
        "直近の録音からどれだけ遡ってランダムにグレインを拾うかを設定します（マイクログリッチでは拍を保つためスライス単位で遡ります）。",
    ),
    (
        "Probability that a grain plays backwards.",
        "各グレインが逆再生される確率です。",
    ),
    (
        "Amount of the grains recorded again and granulated in turn; with a raised Pitch each pass climbs higher.",
        "再生したグレインを再びバッファへ戻して重ねる量です。ピッチを上げていると循環するたびにさらに高い倍音へ昇ります。",
    ),
    (
        "Low-pass cutoff on the grains and their feedback; lower values make a darker cloud that fades sooner.",
        "グレインとフィードバック経路にかけるローパスのカットオフ周波数です。下げると落ち着いた柔らかい雲になり早く減衰します。",
    ),
    (
        "Locks grain triggers, and the slice length in Micro Glitch, to a note division of the song tempo; Free uses Density or Grain Size.",
        "グレインの発音間隔（およびマイクログリッチのスライス長）を曲のテンポの音符単位に同期します。フリーでは密度とグレイン長に従います。",
    ),
    (
        "How far grains scatter between left and right; 0% leaves the stereo image as it was.",
        "グレインを左右のステレオ空間に散らす幅です。0% では元の定位を保ちます。",
    ),
    (
        "Dry/wet balance; set to 100% when using the effect on a dedicated return bus.",
        "原音とエフェクト音のバランスです。専用リターンバスで使うときは 100% にします。",
    ),
    (
        "Which strings a key plucks: two at the written pitch, those and one an octave up, one alone, or one with a felt pad laid against it.",
        "鍵盤がはじく弦の組み合わせを選びます（二列 8'+8'、4' オクターブ弦を加えたフル編成、単列 8'、またはフェルトを当てたリュートストップ）。",
    ),
    (
        "Cents between the two eight-foot choirs, which beat by it.",
        "2列の 8' 弦コース間の調律差（セント）です。わずかなうなりを生みます。",
    ),
    (
        "Erhu (python-skin fiddle), Morin Khuur (horsehead fiddle), or Hurdy-Gurdy (wheel fiddle with drones and a buzzing bridge).",
        "二胡（蛇皮の擦弦楽器）、馬頭琴、またはハーディ・ガーディ（回転ホイール・ドローン弦・バズ駒付き）を切り替えます。",
    ),
    (
        "How fast the bow is drawn, or the hurdy-gurdy's crank turned.",
        "弓を引く速さ、またはハーディ・ガーディのクランクを回す速さです。",
    ),
    (
        "Hurdy-Gurdy: how readily the buzzing bridge lifts on a crank burst (velocity or the modulation wheel). Erhu and Morin Khuur: the bite of the rosin.",
        "ハーディ・ガーディではクランク加速時（強打やモジュレーションホイール）に可動駒（シアン）が響板を叩いて鳴る感度、二胡と馬頭琴では松脂の引っ掛かりです。",
    ),
    (
        "Strings that answer the bowed one. On the Hurdy-Gurdy, above a quarter the wheel also sounds drones on the root and fifth of the first note of a slurred phrase.",
        "擦弦に共鳴して鳴る弦の量です。ハーディ・ガーディでは 25% を超えるとフレーズ開始音のルートと5度のドローン弦も同時に鳴り始めます。",
    ),
    (
        "How long a finger takes to slide to a slurred note. A hurdy-gurdy's keys do not slide.",
        "スラーで次の音へ指を滑らせる時間（滑音タイム）です。ハーディ・ガーディのタンジェント鍵はスライドしません。",
    ),
    (
        "Bowed, Pizzicato (plucked), or Tremolo: a shaken bow, or on the Hurdy-Gurdy wrist strokes on the crank that pulse the buzzing bridge.",
        "擦奏、ピチカート（指弾き）、またはトレモロ（小刻みな運弓、ハーディ・ガーディでは手首のクランク操作によるリズミカルなバズ）を選びます。",
    ),
    (
        "How closely the string lies along the curved bridge. The sitar's own buzz; above 70% it is added to the banjo and the oud too.",
        "湾曲した広幅の駒（ジャワリ）に弦がどれだけ沿って触れるかを調整します。シタールでは全域で効き、70%を超えるとバンジョーやウードにも加わります。",
    ),
    (
        "How strongly the bridge drives the strings that are not played: the sitar's taraf, and the chikari a hard stroke catches; the banjo's fifth string; the oud's open courses.",
        "駒を介して共鳴弦（シタールのタラフや強打時のチカリ弦、バンジョーの第5弦、ウードの開放複弦）が鳴り響く強さです。",
    ),
    (
        "How hard the reed is blown, by the lungs or by the arm on the bag.",
        "肺からの息、または脇で抱えた革袋（バグ）の圧力によってリードを吹き鳴らす強さです。",
    ),
    (
        "Bagpipe: a bass and two tenor drones on the first note of the phrase. Shanai: above a quarter, a soft tonic drone an octave below. The Duduk has none.",
        "バグパイプではフレーズ開始音のバス1本・テナー2本のドローン管、シャハナイでは25%以上で1オクターブ下の主音シュルティが鳴ります（ドゥドゥクにはドローンはありません）。",
    ),
    (
        "How strongly the chanter, the shanai's brass bell or the duduk's apricot wood colours the sound.",
        "チャンター管、シャハナイの真鍮フレアベル、またはドゥドゥクの杏材木管が音色を色付ける強さです。",
    ),
    (
        "How long the lips and fingers take to slide to a slurred note. A bagpipe's fingers leave their holes much faster.",
        "スラー時に唇と指が次の音へ滑る時間です。バグパイプの運指はこれより素早く切り替わります。",
    ),
    (
        "How far a held note sways. A piper's comes from a finger shaken over a hole, and goes a third as far.",
        "伸ばした音の音程の揺れ幅です。バグパイプではトーンホール上の指の揺らしによる控えめな揺れになります。",
    ),
    (
        "Play only the written notes, without drones or grace cuts.",
        "ドローンやグレースカット装飾を加えず、楽譜に書かれた音だけを鳴らします。",
    ),
    (
        "Grace Cut flicks an upper finger at the head of every note; a bagpipe does so between slurred notes unless Notes Only is on. Flutter rolls the breath.",
        "グレースカット装飾は各音の頭に上指の素早い装飾音を刻みます（バグパイプでは「記譜音のみ」がオフのとき、スラーでつないだ音の間にも入ります）。フラッターは舌で息を震わせます。",
    ),
    (
        "Stick plays the standard drum kit, Brush excites coated heads and cymbals with fanned wire bristles and snare sweeps, Orchestra voices a concert bass drum, concert snare, hand piatti and timpani-tuned toms.",
        "スティックは標準ドラムキット、ワイヤーブラシは散開した金属線のアタックとスネア擦りスウィッシュ、オーケストラ打楽器はコンサートバスドラム（グランカッサ）・コンサートスネア・合わせシンバル（ピアッティ）・ティンパニ調律タムに切り替えます。",
    ),
    (
        "Lets a crash or ride ring only as long as its note: the end of the note is a hand closing on the cymbal. Off, every hit rings out whatever its length.",
        "クラッシュとライドを音符の長さだけ鳴らし、音符の終わりでシンバルを手でつかんで止めます。オフでは、音符の長さに関係なく最後まで鳴ります。",
    ),
    // Electric guitar (PR #505)
    (
        "Distance between the two coils of a humbucker. Zero selects a single coil.",
        "ハムバッカーの2つのコイル間の距離です。0 にするとシングルコイルになります。",
    ),
    (
        "Minimum palm pressure at the bridge. Performance controls can press harder.",
        "ブリッジに当てる手のひら（パームミュート）の最小の押さえ具合です。演奏表現でさらに強く押さえることもできます。",
    ),
    (
        "Pick harder than this threshold to play an open accent. The first pick sets the whole strum.",
        "このしきい値より強く弾くとオープンアクセントとして鳴ります。ストロークでは最初のピッキングで全体が決まります。",
    ),
    (
        "Small tuning offsets fixed per string, with the high E kept in tune.",
        "1弦（高音E）を基準に、各弦ごとに固定で加えるわずかなチューニングのずれです。",
    ),
    // Hyper Dimension, Flanger, Multiband Comp, Phaser (PR #506)
    (
        "Modulation speed of the four Hyper chorus voices in Hz.",
        "4声の Hyper コーラスを変調する速さ（Hz）です。",
    ),
    (
        "Pitch-sweep depth across the four Hyper delay voices.",
        "4声の Hyper ディレイにかかるピッチ揺れの深さです。",
    ),
    (
        "Dry/wet blend of the Hyper unison chorus stage.",
        "Hyper ユニゾンコーラス段の原音とエフェクト音の割合です。",
    ),
    (
        "Delay spread of the Dimension stereo expander taps.",
        "Dimension ステレオエキスパンダーの各タップの遅延幅です。",
    ),
    (
        "Amount of decorrelated Dimension width added to the signal.",
        "信号に加える Dimension のステレオ広がりの量です。",
    ),
    (
        "Speed of the flanger delay sweep LFO in Hz.",
        "フランジャーのディレイを揺らす LFO の速さ（Hz）です。",
    ),
    (
        "Modulation sweep amplitude around the base delay in milliseconds.",
        "基準ディレイを中心に揺らす変調幅（ミリ秒）です。",
    ),
    (
        "Centre comb delay time in milliseconds.",
        "コムフィルターの中心となるディレイ時間（ミリ秒）です。",
    ),
    (
        "Bipolar feedback creating metallic positive or hollow negative jet sweeps.",
        "正で金属的、負で空洞感のあるジェットスイープを作る双極フィードバック量です。",
    ),
    (
        "LFO phase offset between left and right channels.",
        "左右チャンネル間の LFO 位相差です。",
    ),
    (
        "Dry/wet blend between the direct signal and flanged copy.",
        "原音とフランジ処理音のミックス割合です。",
    ),
    (
        "Overall dry/wet blend of the multiband compression.",
        "マルチバンドコンプレッサー全体の原音と処理音のミックス割合です。",
    ),
    (
        "Upward compression intensity lifting quiet detail in each band.",
        "各帯域の小さな音を持ち上げるアップワードコンプレッションの強さです。",
    ),
    (
        "Downward compression intensity taming loud peaks in each band.",
        "各帯域の大きなピークを抑えるダウンワードコンプレッションの強さです。",
    ),
    (
        "Attack and release time multiplier; lower values pump faster.",
        "アタック・リリースの時間倍率です。小さくするほど素早く反応します。",
    ),
    (
        "Post-compression low band trim (< 160 Hz) in dB.",
        "コンプ後の低域（160 Hz 未満）の音量調整（dB）です。",
    ),
    (
        "Post-compression mid band trim (160 Hz – 2.5 kHz) in dB.",
        "コンプ後の中域（160 Hz〜2.5 kHz）の音量調整（dB）です。",
    ),
    (
        "Post-compression high band trim (> 2.5 kHz) in dB.",
        "コンプ後の高域（2.5 kHz 超）の音量調整（dB）です。",
    ),
    ("Final output trim in dB.", "最終出力の音量調整（dB）です。"),
    (
        "Speed of the phaser sweep LFO in Hz.",
        "フェイザーを揺らす LFO の速さ（Hz）です。",
    ),
    (
        "Octave sweep range of the all-pass notches.",
        "オールパスフィルターのノッチが移動するオクターブ幅です。",
    ),
    (
        "Centre frequency around which the phase notches sweep.",
        "フェイズノッチが揺れる中心周波数です。",
    ),
    (
        "Resonant feedback returning phased output into the input.",
        "フェイザー出力を入力へ戻してうねりを強調するフィードバック量です。",
    ),
    (
        "Number of cascaded all-pass stages (2 to 12, even steps).",
        "直列に並べるオールパスフィルターの段数（2〜12の偶数）です。",
    ),
    (
        "Dry/wet balance (50% gives maximum notch cancellation).",
        "原音とフェイズ音のバランスです（50%でノッチの打ち消しが最大になります）。",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_term_is_translated_and_an_unknown_one_is_not() {
        assert_eq!(parameter("Attack", Language::Japanese), "アタック");
        assert_eq!(
            parameter("Bow response", Language::Japanese),
            "運弓の応答時間"
        );
        assert_eq!(parameter("Attack", Language::English), "Attack");
        assert_eq!(
            parameter("Warp Factor", Language::Japanese),
            "Warp Factor",
            "a plugin we have never heard of must still show its own label"
        );
    }

    #[test]
    fn a_key_is_named_in_the_readers_language() {
        assert_eq!(key_name("C major", Language::Japanese), "C メジャー");
        assert_eq!(key_name("F# dorian", Language::Japanese), "F# ドリアン");
        assert_eq!(
            key_name("A harmonic-minor", Language::English),
            "A harmonic minor"
        );
        assert_eq!(
            key_name("C weird", Language::Japanese),
            "C weird",
            "a scale nobody told this table about is shown as it came"
        );
    }

    #[test]
    fn mixer_parameters_match_the_japanese_console_and_keep_full_english_names() {
        let lang = Language::Japanese;
        assert_eq!(parameter("Volume", lang), crate::Key::Volume.get(lang));
        assert_eq!(parameter("Pan", lang), crate::Key::Pan.get(lang));
        assert_eq!(parameter("Volume", Language::English), "Volume");
    }

    #[test]
    fn every_table_entry_says_something() {
        for table in [
            PLUGIN_NAMES,
            PLUGIN_DESCRIPTIONS,
            PARAMETERS,
            PARAMETER_DESCRIPTIONS,
            CHOICES,
            CATEGORIES,
        ] {
            for (english, japanese) in table {
                assert!(!english.is_empty() && !japanese.is_empty());
                assert!(is_known(english));
            }
        }
    }

    #[test]
    fn only_abbreviations_are_left_as_they_are() {
        // An entry identical in both languages is nearly always a forgotten translation, so the
        // ones that are genuinely the same word are the ones ending in an abbreviation.
        for (english, japanese) in PARAMETERS {
            if english == japanese {
                assert!(
                    english.ends_with(" Q"),
                    "`{english}` is identical in both languages"
                );
            }
        }
    }

    #[test]
    fn no_english_term_appears_twice() {
        // A second entry for a term would be dead: the lookup stops at the first match, so the
        // duplicate silently never applies.
        for table in [
            PLUGIN_NAMES,
            PLUGIN_DESCRIPTIONS,
            PARAMETERS,
            PARAMETER_DESCRIPTIONS,
            CHOICES,
            CATEGORIES,
        ] {
            let mut terms: Vec<&str> = table.iter().map(|(english, _)| *english).collect();
            terms.sort_unstable();
            let before = terms.len();
            terms.dedup();
            assert_eq!(before, terms.len(), "a term is listed twice");
        }
    }
}
