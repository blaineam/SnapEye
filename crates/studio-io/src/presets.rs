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

/// Splits a pasted full RTMP address that already ends in the stream key
/// (`rtmps://host:443/app/KEY?x=y`) into the server address and the key. `None` when it does not look
/// like that (a bare server address `rtmp://host/app/` has one path part, so it is left alone).
pub fn split_pasted_url(pasted: &str) -> Option<(String, String)> {
    let t = pasted.trim();
    let rest = t
        .strip_prefix("rtmps://")
        .or_else(|| t.strip_prefix("rtmp://"))?;
    let scheme_len = t.len() - rest.len();
    let q = t.find('?').unwrap_or(t.len());
    let path_part = &t[..q];
    let path_start = scheme_len + rest.find('/')?;
    let body = path_part[path_start..].trim_end_matches('/');
    let segments = body.split('/').filter(|s| !s.is_empty()).count();
    if segments < 2 {
        return None;
    }
    let last = body.rfind('/')?;
    let key_start = path_start + last + 1;
    let key = &t[key_start..];
    let server = t[..key_start].trim_end_matches('/');
    (!key.is_empty()).then(|| (server.to_owned(), key.to_owned()))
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
            en: "Copy the Stream URL and the Stream key from YouTube Studio, Create, Go live, Stream (the lock beside the URL shows the secure address).",
            de: "Stream-URL und Streamschlüssel kopieren aus YouTube Studio, Erstellen, Livestream starten, Stream (das Schloss neben der URL zeigt die gesicherte Adresse).",
            es: "Copia la URL de la transmisión y la clave de transmisión desde YouTube Studio, Crear, Emitir en directo, Transmisión (el candado junto a la URL muestra la dirección segura).",
            fr: "Copiez l'URL du stream et la clé de stream depuis YouTube Studio, Créer, Passer en direct, Stream (le cadenas à côté de l'URL affiche l'adresse sécurisée).",
            it: "Copia l'URL dello stream e la chiave di streaming da YouTube Studio, Crea, Vai in diretta, Stream (il lucchetto accanto all'URL mostra l'indirizzo sicuro).",
            ja: "YouTube Studio の「作成」「ライブ配信を開始」「ストリーム」から、ストリームURLとストリームキーをコピーします（URLの横の鍵のアイコンで安全なアドレスが表示されます）。",
            ko: "YouTube 스튜디오의 만들기, 라이브 스트리밍 시작, 스트림에서 스트림 URL과 스트림 키를 복사하세요(URL 옆 자물쇠 아이콘이 보안 주소를 보여 줍니다).",
            pt_br: "Copie o URL da transmissão e a chave de transmissão em YouTube Studio, Criar, Transmitir ao vivo, Transmissão (o cadeado ao lado do URL mostra o endereço seguro).",
            zh_hans: "从 YouTube 工作室的“创建”“直播”“直播”页面复制直播网址和直播密钥（网址旁的锁形图标会显示加密地址）。",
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
            en: "Copy the Server URL and the Stream key that Facebook shows when you go live with streaming software (each live video has its own).",
            de: "Server-URL und Streamschlüssel kopieren, die Facebook beim Livegang mit Streaming-Software anzeigt (jedes Live-Video hat eigene).",
            es: "Copia la URL del servidor y la clave de transmisión que Facebook muestra al emitir con software de transmisión (cada vídeo en directo tiene las suyas).",
            fr: "Copiez l'URL du serveur et la clé de stream que Facebook affiche quand vous lancez un direct avec un logiciel de streaming (chaque vidéo en direct a les siennes).",
            it: "Copia l'URL del server e la chiave di streaming che Facebook mostra quando vai in diretta con un software di streaming (ogni video live ha le sue).",
            ja: "Facebookでストリーミングソフトを使ってライブ配信するときに表示される、サーバーURLとストリームキーをコピーします（ライブ動画ごとに異なります）。",
            ko: "Facebook에서 스트리밍 소프트웨어로 라이브를 시작할 때 표시되는 서버 URL과 스트림 키를 복사하세요(라이브 영상마다 다릅니다).",
            pt_br: "Copie a URL do servidor e a chave de transmissão que o Facebook mostra ao transmitir com software de streaming (cada vídeo ao vivo tem as suas).",
            zh_hans: "复制 Facebook 在你用直播软件开播时显示的服务器网址和直播密钥（每个直播视频各不相同）。",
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
            en: "Copy the Stream URL and the Stream key from LinkedIn Live Studio, Manage streams (they open shortly before your event starts).",
            de: "Stream-URL und Streamschlüssel kopieren aus LinkedIn Live Studio, Streams verwalten (sie sind kurz vor dem Start der Veranstaltung verfügbar).",
            es: "Copia la URL de la transmisión y la clave de transmisión desde LinkedIn Live Studio, Administrar transmisiones (aparecen poco antes de que empiece tu evento).",
            fr: "Copiez l'URL du stream et la clé de stream depuis LinkedIn Live Studio, Gérer les streams (disponibles peu avant le début de votre événement).",
            it: "Copia l'URL dello stream e la chiave di streaming da LinkedIn Live Studio, Gestisci stream (compaiono poco prima dell'inizio dell'evento).",
            ja: "LinkedIn Live Studio の「ストリームの管理」から、ストリームURLとストリームキーをコピーします（イベント開始の少し前に表示されます）。",
            ko: "LinkedIn Live Studio의 스트림 관리에서 스트림 URL과 스트림 키를 복사하세요(이벤트 시작 직전에 표시됩니다).",
            pt_br: "Copie a URL do stream e a chave do stream em LinkedIn Live Studio, Gerenciar streams (aparecem pouco antes do início do evento).",
            zh_hans: "从 LinkedIn Live Studio 的“管理直播流”复制推流网址和推流密钥（活动开始前不久才会出现）。",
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
            en: "Copy the Server URL and the Stream key from your Kick creator dashboard: Channel, Stream URL and Key.",
            de: "Server-URL und Streamschlüssel kopieren aus dem Kick-Creator-Dashboard: Kanal, Stream-URL und Schlüssel.",
            es: "Copia la URL del servidor y la clave de transmisión desde tu panel de creador de Kick: Canal, URL y clave de transmisión.",
            fr: "Copiez l'URL du serveur et la clé de stream depuis votre tableau de bord créateur Kick : Chaîne, URL et clé de stream.",
            it: "Copia l'URL del server e la chiave di streaming dalla tua dashboard creator di Kick: Canale, URL e chiave dello stream.",
            ja: "Kickクリエイターダッシュボードの「チャンネル」「ストリームURLとキー」から、サーバーURLとストリームキーをコピーします。",
            ko: "Kick 크리에이터 대시보드의 채널, 스트림 URL 및 키에서 서버 URL과 스트림 키를 복사하세요.",
            pt_br: "Copie a URL do servidor e a chave de transmissão no painel do criador da Kick: Canal, URL e chave de transmissão.",
            zh_hans: "从 Kick 创作者后台的“频道”“推流网址和密钥”复制服务器网址和推流密钥。",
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
            en: "Copy the RTMPS URL and the Stream key from the Stream panel of your Vimeo live event (create it with an external encoder).",
            de: "RTMPS-URL und Streamschlüssel kopieren aus dem Bereich Stream des Vimeo-Live-Events (mit externem Encoder angelegt).",
            es: "Copia la URL RTMPS y la clave de transmisión desde el panel Stream de tu evento en directo de Vimeo (créalo con un codificador externo).",
            fr: "Copiez l'URL RTMPS et la clé de stream depuis le panneau Stream de votre événement en direct Vimeo (créé avec un encodeur externe).",
            it: "Copia l'URL RTMPS e la chiave di streaming dal pannello Stream del tuo evento live Vimeo (crealo con un encoder esterno).",
            ja: "Vimeoのライブイベント（外部エンコーダーで作成）の Stream パネルから、RTMPS URL とストリームキーをコピーします。",
            ko: "Vimeo 라이브 이벤트(외부 인코더로 생성)의 Stream 패널에서 RTMPS URL과 스트림 키를 복사하세요.",
            pt_br: "Copie a URL RTMPS e a chave de transmissão no painel Stream do seu evento ao vivo do Vimeo (criado com codificador externo).",
            zh_hans: "从 Vimeo 直播活动（使用外部编码器创建）的“Stream”面板复制 RTMPS 网址和推流密钥。",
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
            en: "Copy the server address and the Stream key from Restream: New Stream, Encoder | RTMP.",
            de: "Server-Adresse und Streamschlüssel kopieren aus Restream: Neuer Stream, Encoder | RTMP.",
            es: "Copia la dirección del servidor y la clave de transmisión desde Restream: New Stream, Encoder | RTMP.",
            fr: "Copiez l'adresse du serveur et la clé de stream depuis Restream : New Stream, Encoder | RTMP.",
            it: "Copia l'indirizzo del server e la chiave di streaming da Restream: New Stream, Encoder | RTMP.",
            ja: "Restream の New Stream、Encoder | RTMP から、サーバーのアドレスとストリームキーをコピーします。",
            ko: "Restream의 New Stream, Encoder | RTMP에서 서버 주소와 스트림 키를 복사하세요.",
            pt_br: "Copie o endereço do servidor e a chave de transmissão em Restream: New Stream, Encoder | RTMP.",
            zh_hans: "从 Restream 的 New Stream、Encoder | RTMP 复制服务器地址和推流密钥。",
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
