//! What a web browser gets when it opens the address of the old browser remote: why there is none,
//! and what to use. A fixed page over plain HTTP that reads nothing and runs nothing.

const WORDS: &[(&str, &str, &str)] = &[
    ("en", "The browser remote is gone", "A web page can't check that it is really talking to your computer, so SnapEye's remote now works only in the SnapEye app for iPhone, iPad and Android. Get the app, then on the computer choose Pair a phone and scan the code with it."),
    ("de", "Die Browser-Fernsteuerung gibt es nicht mehr", "Eine Webseite kann nicht prüfen, ob sie wirklich mit Ihrem Computer spricht. Die Fernsteuerung von SnapEye funktioniert deshalb nur noch in der SnapEye-App für iPhone, iPad und Android. Laden Sie die App, wählen Sie am Computer „Telefon koppeln“ und scannen Sie den Code mit der App."),
    ("es", "El control desde el navegador ya no existe", "Una página web no puede comprobar que de verdad habla con tu equipo, así que el control remoto de SnapEye funciona solo en la app SnapEye para iPhone, iPad y Android. Instala la app, elige «Vincular un teléfono» en el equipo y escanea el código con ella."),
    ("fr", "La télécommande dans le navigateur n’existe plus", "Une page web ne peut pas vérifier qu’elle parle bien à votre ordinateur : la télécommande SnapEye fonctionne désormais uniquement dans l’app SnapEye pour iPhone, iPad et Android. Installez l’app, choisissez « Associer un téléphone » sur l’ordinateur et scannez le code avec elle."),
    ("it", "Il telecomando nel browser non c’è più", "Una pagina web non può verificare di parlare davvero con il tuo computer, quindi il telecomando di SnapEye funziona solo nell’app SnapEye per iPhone, iPad e Android. Scarica l’app, scegli «Abbina un telefono» sul computer e scansiona il codice con l’app."),
    ("ja", "ブラウザーのリモコンは廃止されました", "ウェブページは、本当にあなたのコンピューターと通信しているかを確認できません。そのため SnapEye のリモコンは、iPhone、iPad、Android 用の SnapEye アプリだけで使えます。アプリを入手し、コンピューターで「スマートフォンをペアリング」を選んで、アプリでコードを読み取ってください。"),
    ("ko", "브라우저 리모컨은 없어졌습니다", "웹 페이지는 정말 내 컴퓨터와 통신하는지 확인할 수 없습니다. 그래서 SnapEye 리모컨은 이제 iPhone, iPad, Android용 SnapEye 앱에서만 작동합니다. 앱을 받은 뒤 컴퓨터에서 ‘휴대전화 연결’을 선택하고 앱으로 코드를 스캔하세요."),
    ("pt", "O controle remoto no navegador não existe mais", "Uma página web não consegue verificar se está mesmo falando com o seu computador, por isso o controle remoto do SnapEye agora funciona só no app SnapEye para iPhone, iPad e Android. Baixe o app, escolha “Emparelhar um telefone” no computador e escaneie o código com ele."),
    ("zh", "浏览器遥控已取消", "网页无法确认自己连接的确实是你的电脑，因此 SnapEye 遥控现在只能在 iPhone、iPad 和 Android 版 SnapEye 应用中使用。安装应用后，在电脑上选择“配对手机”，再用应用扫描代码。"),
];

/// The page in the first language of `accept` that SnapEye has, else English.
fn page(accept: Option<&str>) -> String {
    let (lang, title, text) = accept
        .into_iter()
        .flat_map(|a| a.split(','))
        .filter_map(|tag| {
            let primary = tag.trim().split([';', '-']).next()?.to_ascii_lowercase();
            WORDS.iter().find(|w| w.0 == primary)
        })
        .next()
        .unwrap_or(&WORDS[0]);
    format!(
        "<!doctype html><html lang=\"{lang}\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>SnapEye</title><style>body{{font:17px/1.5 system-ui,sans-serif;margin:0 auto;max-width:34em;padding:32px 20px;background:#0f172a;color:#e2e8f0}}h1{{font-size:1.4em}}</style><h1>{title}</h1><p>{text}</p></html>"
    )
}

/// The whole reply for a plain request that asks for a page.
pub(crate) fn reply(accept: Option<&str>) -> Vec<u8> {
    let body = page(accept);
    format!(
        "HTTP/1.1 410 Gone\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_speaks_the_browsers_language() {
        assert!(page(Some("de-DE,de;q=0.9,en;q=0.8")).contains("Telefon koppeln"));
        assert!(page(Some("zh-CN")).contains("浏览器遥控已取消"));
        assert!(page(Some("sv,fr;q=0.5")).contains("Associer un téléphone"));
        assert!(page(None).contains("Pair a phone"));
        assert_eq!(WORDS.len(), 9);
    }
}
