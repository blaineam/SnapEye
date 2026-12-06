//! Streaming presets: the one table every platform shows. Choosing a service fills the name, the
//! protocol, the ingest address (with a region choice where the service documents one) and the
//! recommended picture and sound settings, so the person only pastes the stream key.
//!
//! **Where the facts come from.** Each service has the pages it was taken from in `sources`, with the
//! date the page was read and how (`page`: the page was opened; `search excerpt`: the official page
//! as quoted by a search engine, because the page itself could not be opened from the build machine).
//! Nothing here comes from memory. Where a service does not publish one address for everybody (it is
//! issued per event, per channel or per account after signing in, or the docs read do not state it),
//! `url` is empty: the preset then fills only the settings and says where to find the address and key.
//! The settings are chosen inside the ranges the pages give. Every preset sends a keyframe every
//! 2 seconds (what every page asks for or allows) and AAC audio.
//!
//! Left out because no current, readable official page gave a fixed address or settings: X,
//! Instagram, TikTok, Dailymotion (per-livestream address from its API) and Rumble. They still work
//! as Custom.

use crate::broadcast::{DestKind, DestSpec};
use serde::Serialize;

/// A sentence in the nine languages the apps ship in.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Loc {
    pub en: &'static str,
    pub de: &'static str,
    pub es: &'static str,
    pub fr: &'static str,
    pub it: &'static str,
    pub ja: &'static str,
    pub ko: &'static str,
    #[serde(rename = "pt-BR")]
    pub pt_br: &'static str,
    #[serde(rename = "zh-Hans")]
    pub zh_hans: &'static str,
}

impl Loc {
    /// The text for a language tag such as `de`, `pt-BR` or `zh-Hans-CN`; English when unknown.
    pub fn get(&self, lang: &str) -> &'static str {
        let l = lang.to_ascii_lowercase().replace('_', "-");
        if l.starts_with("pt") {
            self.pt_br
        } else if l.starts_with("zh") {
            self.zh_hans
        } else {
            match l.split('-').next().unwrap_or("") {
                "de" => self.de,
                "es" => self.es,
                "fr" => self.fr,
                "it" => self.it,
                "ja" => self.ja,
                "ko" => self.ko,
                _ => self.en,
            }
        }
    }

    /// All nine, for tests.
    pub fn all(&self) -> [&'static str; 9] {
        [
            self.en,
            self.de,
            self.es,
            self.fr,
            self.it,
            self.ja,
            self.ko,
            self.pt_br,
            self.zh_hans,
        ]
    }
}

/// A page a preset's facts were taken from.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Source {
    pub url: &'static str,
    /// The day the page was read (`YYYY-MM-DD`).
    pub read: &'static str,
    /// `page` or `search excerpt` (see the module notes).
    pub how: &'static str,
}

/// A server choice some services document (a region).
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Region {
    pub id: &'static str,
    pub name: Loc,
    pub url: &'static str,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: DestKind,
    /// The ingest address, or empty when the service gives one per event or account.
    pub url: &'static str,
    /// Server choices; the first is the default and equals `url`. Empty when there is one server.
    pub regions: &'static [Region],
    /// Where the key (and the address, when it is not filled in) comes from.
    pub where_to_find: Loc,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    /// Seconds between keyframes. Always 2 here, which every service accepts.
    pub keyframe_secs: u32,
    /// Where each fact came from. Empty only for the three custom entries.
    pub sources: &'static [Source],
}

const READ: &str = "2026-12-06";

const fn src(url: &'static str) -> Source {
    Source {
        url,
        read: READ,
        how: "page",
    }
}
const fn excerpt(url: &'static str) -> Source {
    Source {
        url,
        read: READ,
        how: "search excerpt",
    }
}

/// Said under a preset whose address is not filled in.
pub const PASTE_ADDRESS: Loc = Loc {
    en: "This service gives you its server address too: paste it with the key.",
    de: "Dieser Dienst nennt auch die Server-Adresse: Mit dem Schlüssel einfügen.",
    es: "Este servicio también te da la dirección del servidor: pégala junto con la clave.",
    fr: "Ce service fournit aussi l'adresse du serveur : collez-la avec la clé.",
    it: "Questo servizio fornisce anche l'indirizzo del server: incollalo insieme alla chiave.",
    ja: "このサービスはサーバーのアドレスも示します。キーと一緒に貼り付けてください。",
    ko: "이 서비스는 서버 주소도 알려 줍니다. 키와 함께 붙여 넣으세요.",
    pt_br: "Este serviço também informa o endereço do servidor: cole-o junto com a chave.",
    zh_hans: "该服务也会给出服务器地址：请与密钥一起粘贴。",
};

const MUX_REGIONS: &[Region] = &[
    Region {
        id: "global",
        name: Loc {
            en: "Automatic",
            de: "Automatisch",
            es: "Automática",
            fr: "Automatique",
            it: "Automatica",
            ja: "自動",
            ko: "자동",
            pt_br: "Automática",
            zh_hans: "自动",
        },
        url: "rtmps://global-live.mux.com:443/app",
    },
    Region {
        id: "us-east",
        name: Loc {
            en: "US East",
            de: "USA Ost",
            es: "EE. UU. este",
            fr: "États-Unis Est",
            it: "USA Est",
            ja: "米国東部",
            ko: "미국 동부",
            pt_br: "EUA Leste",
            zh_hans: "美国东部",
        },
        url: "rtmps://us-east.live.mux.com/app",
    },
    Region {
        id: "us-west",
        name: Loc {
            en: "US West",
            de: "USA West",
            es: "EE. UU. oeste",
            fr: "États-Unis Ouest",
            it: "USA Ovest",
            ja: "米国西部",
            ko: "미국 서부",
            pt_br: "EUA Oeste",
            zh_hans: "美国西部",
        },
        url: "rtmps://us-west.live.mux.com/app",
    },
    Region {
        id: "eu-west",
        name: Loc {
            en: "Europe West",
            de: "Europa West",
            es: "Europa occidental",
            fr: "Europe de l'Ouest",
            it: "Europa occidentale",
            ja: "西ヨーロッパ",
            ko: "서유럽",
            pt_br: "Europa Ocidental",
            zh_hans: "西欧",
        },
        url: "rtmps://eu-west.live.mux.com/app",
    },
];

const ALL: &[Preset] = &[
    Preset {
        id: "youtube",
        name: "YouTube Live",
        kind: DestKind::Rtmp,
        url: "",
        regions: &[],
        where_to_find: Loc {
            en: "YouTube Studio, Create, Go live, Stream: copy the server address (the lock shows the secure one) and the stream key.",
            de: "YouTube Studio, Erstellen, Livestream starten, Stream: Server-Adresse (das Schloss zeigt die gesicherte) und Streamschlüssel kopieren.",
            es: "YouTube Studio, Crear, Emitir en directo, Transmisión: copia la dirección del servidor (el candado muestra la segura) y la clave de transmisión.",
            fr: "YouTube Studio, Créer, Passer en direct, Stream : copiez l'adresse du serveur (le cadenas affiche l'adresse sécurisée) et la clé de stream.",
            it: "YouTube Studio, Crea, Vai in diretta, Stream: copia l'indirizzo del server (il lucchetto mostra quello sicuro) e la chiave di streaming.",
            ja: "YouTube Studio、作成、ライブ配信を開始、ストリーム：サーバーのアドレス（鍵のアイコンで安全な方が表示されます）とストリームキーをコピーします。",
            ko: "YouTube 스튜디오, 만들기, 라이브 스트리밍 시작, 스트림: 서버 주소(자물쇠 아이콘이 보안 주소를 보여 줍니다)와 스트림 키를 복사하세요.",
            pt_br: "YouTube Studio, Criar, Transmitir ao vivo, Transmissão: copie o endereço do servidor (o cadeado mostra o seguro) e a chave de transmissão.",
            zh_hans: "YouTube 工作室，创建，直播，直播：复制服务器地址（点击锁形图标显示加密地址）和直播密钥。",
        },
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 6000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[
            src("https://support.google.com/youtube/answer/2907883"),
            src("https://support.google.com/youtube/answer/2853702"),
            src("https://support.google.com/youtube/answer/10364924"),
        ],
    },
    Preset {
        id: "twitch",
        name: "Twitch",
        kind: DestKind::Rtmp,
        url: "rtmp://ingest.global-contribute.live-video.net/app",
        regions: &[],
        where_to_find: Loc {
            en: "Your Twitch creator dashboard shows the stream key: copy it (the server address is filled in).",
            de: "Das Twitch-Creator-Dashboard zeigt den Streamschlüssel: kopieren (die Server-Adresse ist eingetragen).",
            es: "El panel de creador de Twitch muestra la clave de transmisión: cópiala (la dirección del servidor ya está rellenada).",
            fr: "Le tableau de bord créateur Twitch affiche la clé de stream : copiez-la (l'adresse du serveur est déjà remplie).",
            it: "La dashboard creator di Twitch mostra la chiave di streaming: copiala (l'indirizzo del server è già inserito).",
            ja: "Twitchクリエイターダッシュボードにストリームキーが表示されます。コピーしてください（サーバーのアドレスは入力済みです）。",
            ko: "Twitch 크리에이터 대시보드에 스트림 키가 표시됩니다. 복사하세요(서버 주소는 이미 채워져 있습니다).",
            pt_br: "O painel do criador da Twitch mostra a chave de transmissão: copie-a (o endereço do servidor já vem preenchido).",
            zh_hans: "Twitch 创作者控制台会显示直播密钥：复制即可（服务器地址已填好）。",
        },
        width: 1280,
        height: 720,
        fps: 30,
        video_kbps: 3000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[
            excerpt("https://help.twitch.tv/s/article/broadcasting-guidelines"),
            excerpt("https://dev.twitch.tv/docs/video-broadcast/reference/ingest/"),
            excerpt("https://help.twitch.tv/s/twitch-ingest-recommendation"),
        ],
    },
    Preset {
        id: "facebook",
        name: "Facebook Live",
        kind: DestKind::Rtmp,
        url: "",
        regions: &[],
        where_to_find: Loc {
            en: "Go live with streaming software on Facebook: copy the server URL and the stream key it shows (each live video has its own).",
            de: "Auf Facebook mit Streaming-Software live gehen: Server-URL und den angezeigten Streamschlüssel kopieren (jedes Live-Video hat einen eigenen).",
            es: "Emite en Facebook con software de transmisión: copia la URL del servidor y la clave de transmisión que se muestra (cada vídeo en directo tiene la suya).",
            fr: "Lancez un direct Facebook avec un logiciel de streaming : copiez l'URL du serveur et la clé de stream affichée (chaque vidéo en direct a la sienne).",
            it: "Vai in diretta su Facebook con un software di streaming: copia l'URL del server e la chiave di streaming mostrata (ogni video live ha la sua).",
            ja: "Facebookでストリーミングソフトを使ってライブ配信：表示されるサーバーURLとストリームキーをコピーします（ライブ動画ごとに異なります）。",
            ko: "Facebook에서 스트리밍 소프트웨어로 라이브 시작: 표시되는 서버 URL과 스트림 키를 복사하세요(라이브 영상마다 다릅니다).",
            pt_br: "Transmita no Facebook com software de streaming: copie a URL do servidor e a chave de transmissão exibida (cada vídeo ao vivo tem a sua).",
            zh_hans: "在 Facebook 用直播软件开播：复制显示的服务器网址和直播密钥（每个直播视频各不相同）。",
        },
        width: 1280,
        height: 720,
        fps: 30,
        video_kbps: 3000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[
            excerpt("https://developers.facebook.com/documentation/live-video-api/guides/streaming"),
            excerpt("https://www.facebook.com/business/help/162540111070395"),
            excerpt("https://www.facebook.com/help/www/587160588142067"),
        ],
    },
    Preset {
        id: "linkedin",
        name: "LinkedIn Live",
        kind: DestKind::Rtmp,
        url: "",
        regions: &[],
        where_to_find: Loc {
            en: "LinkedIn Live Studio, Manage streams: copy the stream URL and key for your event (they open shortly before it starts).",
            de: "LinkedIn Live Studio, Streams verwalten: Stream-URL und Schlüssel für die Veranstaltung kopieren (sie sind kurz vor dem Start verfügbar).",
            es: "LinkedIn Live Studio, Administrar transmisiones: copia la URL y la clave de tu evento (aparecen poco antes de que empiece).",
            fr: "LinkedIn Live Studio, Gérer les streams : copiez l'URL et la clé de votre événement (disponibles peu avant le début).",
            it: "LinkedIn Live Studio, Gestisci stream: copia l'URL e la chiave del tuo evento (compaiono poco prima dell'inizio).",
            ja: "LinkedIn Live Studio、ストリームの管理：イベントのストリームURLとキーをコピーします（開始の少し前に表示されます）。",
            ko: "LinkedIn Live Studio, 스트림 관리: 이벤트의 스트림 URL과 키를 복사하세요(시작 직전에 표시됩니다).",
            pt_br: "LinkedIn Live Studio, Gerenciar streams: copie a URL e a chave do seu evento (aparecem pouco antes do início).",
            zh_hans: "LinkedIn Live Studio，管理直播流：复制活动的推流网址和密钥（开始前不久才会出现）。",
        },
        width: 1280,
        height: 720,
        fps: 30,
        video_kbps: 3500,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[
            excerpt("https://www.linkedin.com/help/linkedin/answer/a567498/"),
            excerpt("https://www.linkedin.com/help/linkedin/answer/a564446"),
        ],
    },
    Preset {
        id: "kick",
        name: "Kick",
        kind: DestKind::Rtmp,
        url: "",
        regions: &[],
        where_to_find: Loc {
            en: "Kick creator dashboard, Channel, Stream URL and Key: copy the server URL and the key.",
            de: "Kick-Creator-Dashboard, Kanal, Stream-URL und Schlüssel: Server-URL und Schlüssel kopieren.",
            es: "Panel de creador de Kick, Canal, URL y clave de transmisión: copia la URL del servidor y la clave.",
            fr: "Tableau de bord créateur Kick, Chaîne, URL et clé de stream : copiez l'URL du serveur et la clé.",
            it: "Dashboard creator di Kick, Canale, URL e chiave dello stream: copia l'URL del server e la chiave.",
            ja: "Kickクリエイターダッシュボード、チャンネル、ストリームURLとキー：サーバーURLとキーをコピーします。",
            ko: "Kick 크리에이터 대시보드, 채널, 스트림 URL 및 키: 서버 URL과 키를 복사하세요.",
            pt_br: "Painel do criador da Kick, Canal, URL e chave de transmissão: copie a URL do servidor e a chave.",
            zh_hans: "Kick 创作者后台，频道，推流网址和密钥：复制服务器网址和密钥。",
        },
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 6000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[src("https://help.kick.com/en/articles/7066931-how-to-stream-on-kick-com")],
    },
    Preset {
        id: "vimeo",
        name: "Vimeo",
        kind: DestKind::Rtmp,
        url: "",
        regions: &[],
        where_to_find: Loc {
            en: "Vimeo: create a live event with an external encoder, then copy the RTMPS URL and stream key from its Stream panel.",
            de: "Vimeo: Live-Event mit externem Encoder anlegen, dann RTMPS-URL und Streamschlüssel aus dem Bereich Stream kopieren.",
            es: "Vimeo: crea un evento en directo con un codificador externo y copia la URL RTMPS y la clave del panel Stream.",
            fr: "Vimeo : créez un événement en direct avec un encodeur externe, puis copiez l'URL RTMPS et la clé du panneau Stream.",
            it: "Vimeo: crea un evento live con un encoder esterno, poi copia l'URL RTMPS e la chiave dal pannello Stream.",
            ja: "Vimeo：外部エンコーダー用のライブイベントを作成し、Streamパネルから RTMPS URL とストリームキーをコピーします。",
            ko: "Vimeo: 외부 인코더로 라이브 이벤트를 만든 뒤 Stream 패널에서 RTMPS URL과 스트림 키를 복사하세요.",
            pt_br: "Vimeo: crie um evento ao vivo com codificador externo e copie a URL RTMPS e a chave do painel Stream.",
            zh_hans: "Vimeo：创建使用外部编码器的直播活动，然后从“Stream”面板复制 RTMPS 网址和推流密钥。",
        },
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 4500,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[
            src("https://help.vimeo.com/hc/en-us/articles/12426923921681-FAQ-Live-events"),
            src("https://help.vimeo.com/hc/en-us/articles/12426932399889-Introduction-How-to-go-live-using-Vimeo"),
        ],
    },
    Preset {
        id: "restream",
        name: "Restream",
        kind: DestKind::Rtmp,
        url: "",
        regions: &[],
        where_to_find: Loc {
            en: "Restream: New Stream, choose Encoder | RTMP, then copy the server address and the stream key.",
            de: "Restream: Neuer Stream, Encoder | RTMP wählen, dann Server-Adresse und Streamschlüssel kopieren.",
            es: "Restream: New Stream, elige Encoder | RTMP y copia la dirección del servidor y la clave de transmisión.",
            fr: "Restream : New Stream, choisissez Encoder | RTMP, puis copiez l'adresse du serveur et la clé de stream.",
            it: "Restream: New Stream, scegli Encoder | RTMP, poi copia l'indirizzo del server e la chiave di streaming.",
            ja: "Restream：New Stream で Encoder | RTMP を選び、サーバーのアドレスとストリームキーをコピーします。",
            ko: "Restream: New Stream에서 Encoder | RTMP를 선택한 뒤 서버 주소와 스트림 키를 복사하세요.",
            pt_br: "Restream: New Stream, escolha Encoder | RTMP e copie o endereço do servidor e a chave de transmissão.",
            zh_hans: "Restream：点击 New Stream，选择 Encoder | RTMP，然后复制服务器地址和推流密钥。",
        },
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 5000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[
            src("https://support.restream.io/en/articles/73108-best-settings-for-your-streaming-software"),
            src("https://support.restream.io/en/articles/111656-connect-obs-to-restream"),
        ],
    },
    Preset {
        id: "cloudflare",
        name: "Cloudflare Stream",
        kind: DestKind::Rtmp,
        url: "rtmps://live.cloudflare.com:443/live/",
        regions: &[],
        where_to_find: Loc {
            en: "Cloudflare dashboard, Stream, Live inputs: create a live input, then copy its RTMPS key (the server address is filled in).",
            de: "Cloudflare-Dashboard, Stream, Live-Eingänge: Live-Eingang anlegen, dann den RTMPS-Schlüssel kopieren (die Server-Adresse ist eingetragen).",
            es: "Panel de Cloudflare, Stream, Live inputs: crea una entrada en directo y copia su clave RTMPS (la dirección del servidor ya está rellenada).",
            fr: "Tableau de bord Cloudflare, Stream, Live inputs : créez une entrée live et copiez sa clé RTMPS (l'adresse du serveur est déjà remplie).",
            it: "Dashboard Cloudflare, Stream, Live inputs: crea un input live e copia la sua chiave RTMPS (l'indirizzo del server è già inserito).",
            ja: "Cloudflareダッシュボード、Stream、Live inputs：ライブ入力を作成し、RTMPSキーをコピーします（サーバーのアドレスは入力済みです）。",
            ko: "Cloudflare 대시보드, Stream, Live inputs: 라이브 입력을 만든 뒤 RTMPS 키를 복사하세요(서버 주소는 이미 채워져 있습니다).",
            pt_br: "Painel da Cloudflare, Stream, Live inputs: crie uma entrada ao vivo e copie a chave RTMPS (o endereço do servidor já vem preenchido).",
            zh_hans: "Cloudflare 控制台，Stream，Live inputs：创建直播输入，然后复制其 RTMPS 密钥（服务器地址已填好）。",
        },
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 5000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[
            src("https://developers.cloudflare.com/stream/stream-live/start-stream-live/"),
            src("https://developers.cloudflare.com/stream/stream-live/custom-domains/"),
        ],
    },
    Preset {
        id: "mux",
        name: "Mux",
        kind: DestKind::Rtmp,
        url: "rtmps://global-live.mux.com:443/app",
        regions: MUX_REGIONS,
        where_to_find: Loc {
            en: "Mux: create a live stream, then copy its stream key (the server address is filled in; pick the closest region).",
            de: "Mux: Livestream anlegen, dann den Streamschlüssel kopieren (die Server-Adresse ist eingetragen; nächstgelegene Region wählen).",
            es: "Mux: crea un live stream y copia su clave de transmisión (la dirección del servidor ya está rellenada; elige la región más cercana).",
            fr: "Mux : créez un live stream et copiez sa clé de stream (l'adresse du serveur est déjà remplie ; choisissez la région la plus proche).",
            it: "Mux: crea un live stream e copia la sua chiave di streaming (l'indirizzo del server è già inserito; scegli la regione più vicina).",
            ja: "Mux：ライブストリームを作成し、ストリームキーをコピーします（サーバーのアドレスは入力済みです。最も近いリージョンを選びます）。",
            ko: "Mux: 라이브 스트림을 만든 뒤 스트림 키를 복사하세요(서버 주소는 채워져 있으며 가장 가까운 지역을 고르세요).",
            pt_br: "Mux: crie um live stream e copie a chave de transmissão (o endereço do servidor já vem preenchido; escolha a região mais próxima).",
            zh_hans: "Mux：创建直播流，然后复制其推流密钥（服务器地址已填好，请选择最近的区域）。",
        },
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 5000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[
            src("https://www.mux.com/docs/guides/start-live-streaming"),
            src("https://www.mux.com/docs/guides/configure-broadcast-software"),
        ],
    },
    Preset {
        id: "rtmp",
        name: "Custom RTMP or RTMPS",
        kind: DestKind::Rtmp,
        url: "",
        regions: &[],
        where_to_find: Loc {
            en: "The address (rtmp:// or rtmps://) and the key your streaming service or server gives you.",
            de: "Adresse (rtmp:// oder rtmps://) und Schlüssel vom Streaming-Dienst oder Server.",
            es: "La dirección (rtmp:// o rtmps://) y la clave que te da tu servicio o servidor de streaming.",
            fr: "L'adresse (rtmp:// ou rtmps://) et la clé fournies par votre service ou serveur de streaming.",
            it: "L'indirizzo (rtmp:// o rtmps://) e la chiave forniti dal tuo servizio o server di streaming.",
            ja: "配信サービスまたはサーバーが示すアドレス（rtmp:// または rtmps://）とキー。",
            ko: "스트리밍 서비스나 서버가 알려 주는 주소(rtmp:// 또는 rtmps://)와 키.",
            pt_br: "O endereço (rtmp:// ou rtmps://) e a chave fornecidos pelo seu serviço ou servidor de streaming.",
            zh_hans: "流媒体服务或服务器提供的地址（rtmp:// 或 rtmps://）和密钥。",
        },
        width: 1280,
        height: 720,
        fps: 30,
        video_kbps: 3000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[],
    },
    Preset {
        id: "srt",
        name: "Custom SRT",
        kind: DestKind::Srt,
        url: "",
        regions: &[],
        where_to_find: Loc {
            en: "The receiver's address as host:port; the key is the stream ID if it uses one.",
            de: "Adresse des Empfängers als Host:Port; der Schlüssel ist die Stream-ID, falls verwendet.",
            es: "La dirección del receptor como host:puerto; la clave es el ID de transmisión si lo usa.",
            fr: "L'adresse du récepteur au format hôte:port ; la clé est l'identifiant de stream s'il en utilise un.",
            it: "L'indirizzo del ricevitore come host:porta; la chiave è l'ID dello stream, se lo usa.",
            ja: "受信側のアドレス（ホスト:ポート）。使う場合、キーはストリームIDです。",
            ko: "수신 측 주소(호스트:포트). 사용하는 경우 키는 스트림 ID입니다.",
            pt_br: "O endereço do receptor como host:porta; a chave é o ID do stream, se ele usar um.",
            zh_hans: "接收端地址（主机:端口）；如使用流 ID，则密钥即为流 ID。",
        },
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 6000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[],
    },
    Preset {
        id: "whip",
        name: "Custom WHIP",
        kind: DestKind::Whip,
        url: "",
        regions: &[],
        where_to_find: Loc {
            en: "The service's WHIP address; the key is the bearer token if it asks for one.",
            de: "WHIP-Adresse des Dienstes; der Schlüssel ist das Bearer-Token, falls verlangt.",
            es: "La dirección WHIP del servicio; la clave es el token de portador si lo pide.",
            fr: "L'adresse WHIP du service ; la clé est le jeton d'accès (bearer) s'il en demande un.",
            it: "L'indirizzo WHIP del servizio; la chiave è il bearer token, se richiesto.",
            ja: "サービスのWHIPアドレス。必要な場合、キーはBearerトークンです。",
            ko: "서비스의 WHIP 주소. 요구하는 경우 키는 Bearer 토큰입니다.",
            pt_br: "O endereço WHIP do serviço; a chave é o token bearer, se ele pedir.",
            zh_hans: "服务的 WHIP 地址；如需要，密钥即为 Bearer 令牌。",
        },
        width: 1280,
        height: 720,
        fps: 30,
        video_kbps: 3000,
        audio_kbps: 128,
        keyframe_secs: 2,
        sources: &[],
    },
];

pub fn all() -> &'static [Preset] {
    ALL
}

pub fn find(id: &str) -> Option<&'static Preset> {
    ALL.iter().find(|p| p.id == id)
}

impl Preset {
    /// True for the three custom entries (no service behind them).
    pub fn is_custom(&self) -> bool {
        self.sources.is_empty()
    }

    /// The address for a region (`None` or an unknown id gives the preset's own address).
    pub fn url_for(&self, region: Option<&str>) -> &'static str {
        region
            .and_then(|r| self.regions.iter().find(|x| x.id == r))
            .map(|r| r.url)
            .unwrap_or(self.url)
    }

    /// A destination made from this preset (no key); `url` overrides the preset's address.
    pub fn spec(&self, dest_id: &str, name: Option<&str>, url: Option<&str>) -> DestSpec {
        let mut s = DestSpec::new(
            dest_id,
            name.unwrap_or(self.name),
            self.kind,
            url.unwrap_or(self.url),
        );
        s.width = self.width;
        s.height = self.height;
        s.fps = self.fps;
        s.video_kbps = self.video_kbps;
        s.audio_kbps = self.audio_kbps;
        s
    }
}
