// Settings › Support: the same rows as MillerKit's SupportSection / LoveThisAppSection, in the same
// words and the same nine languages (en de es fr it ja ko pt-BR zh-Hans), for the apps that are
// not Swift. Links go to the system browser (the desktop app opens them itself; a browser tab
// opens a new tab). The funding row is left out of builds whose store forbids outside funding links.
import { esc } from "./ui-lib.js";

export const SUPPORT_LINKS = {
  support: "https://wemiller.com/support/",
  faq: "https://wemiller.com/tools/snapeye/faq/",
  issues: "https://github.com/blaineam/SnapEye/issues/new",
  repo: "https://github.com/blaineam/SnapEye",
  page: "https://wemiller.com/tools/snapeye/",
  apps: "https://wemiller.com/apps/",
};
const L = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"];
// Each row: English first, then the other eight in L order. %@ is the app name.
const T = {
  header_feedback: ["Feedback & Support", "Feedback & Support", "Comentarios y soporte", "Commentaires et assistance", "Feedback e assistenza", "フィードバックとサポート", "피드백 및 지원", "Feedback e suporte", "反馈与支持"],
  bug: ["Report an Issue", "Problem melden", "Informar de un problema", "Signaler un problème", "Segnala un problema", "問題を報告", "문제 신고하기", "Relatar um problema", "报告问题"],
  feature: ["Suggest a Feature", "Funktion vorschlagen", "Sugerir una función", "Proposer une fonctionnalité", "Proponi una funzionalità", "機能を提案", "기능 제안하기", "Sugerir um recurso", "建议新功能"],
  question: ["Ask a Question", "Frage stellen", "Hacer una pregunta", "Poser une question", "Fai una domanda", "質問する", "질문하기", "Fazer uma pergunta", "提问"],
  why_write: ["I can't fix what I don't know about. If something is broken, confusing, or missing, tell me — one person reads every message, and a fix for you is a fix for everyone.",
    "Ich kann nichts beheben, wovon ich nichts weiß. Wenn etwas kaputt, verwirrend oder gar nicht vorhanden ist, sag es mir – eine Person liest jede Nachricht, und was für dich behoben wird, ist für alle behoben.",
    "No puedo arreglar lo que no sé. Si algo no funciona, confunde o falta, dímelo: una sola persona lee todos los mensajes, y arreglarlo para ti es arreglarlo para todos.",
    "Je ne peux pas corriger ce que j'ignore. Si quelque chose ne fonctionne pas, prête à confusion ou manque, dites-le-moi : une seule personne lit chaque message, et une correction pour vous en est une pour tout le monde.",
    "Non posso risolvere ciò di cui non so nulla. Se qualcosa non funziona, non è chiaro o manca, dimmelo: ogni messaggio lo legge una persona sola, e una correzione per te è una correzione per tutti.",
    "知らない問題は直せません。動かない、分かりにくい、足りない——そんなときは教えてください。すべてのメッセージに開発者本人が目を通します。あなたのための修正は、みんなのための修正になります。",
    "모르는 문제는 고칠 수 없습니다. 무언가 잘못되었거나, 헷갈리거나, 빠져 있다면 알려주세요. 모든 메시지를 한 사람이 직접 읽으며, 한 분을 위한 수정은 모두를 위한 수정이 됩니다.",
    "Não posso consertar o que não sei que existe. Se algo estiver quebrado, confuso ou faltando, me avise — uma só pessoa lê todas as mensagens, e um conserto para você é um conserto para todo mundo.",
    "我不知道的问题，就没法修复。如果有什么出错了、让人困惑或者缺失了，请告诉我——每条消息都由我一个人阅读，为你修好的问题，也就为所有人修好了。"],
  enjoying: ["Enjoying %@?", "Gefällt dir %@?", "¿Te gusta %@?", "Vous aimez %@ ?", "Ti piace %@?", "%@ はいかがですか？", "%@이(가) 마음에 드시나요?", "Gostando de %@?", "喜欢 %@ 吗？"],
  // Neutral wording (design/STUDIO-POLISH.md 7.7): the row does not name the site the link opens.
  star: ["Give %@ a star", "%@ einen Stern geben", "Dar una estrella a %@", "Mettre une étoile à %@", "Metti una stella a %@", "%@ にスターを付ける", "%@에 별표 주기", "Dar uma estrela ao %@", "为 %@ 加星"],
  star_sub: ["Ratings are how people find it", "Über Bewertungen finden Leute die App", "Las valoraciones son lo que hace que la gente descubra la app", "C'est grâce aux notes qu'on découvre l'app", "Le valutazioni sono il modo in cui le persone la scoprono", "評価が見つけてもらう手段です", "평가가 있어야 사람들이 앱을 발견합니다", "As avaliações são o que faz as pessoas encontrarem o app", "人们靠评分找到它"],
  share: ["Share %@", "%@ teilen", "Compartir %@", "Partager %@", "Condividi %@", "%@ を共有", "%@ 공유하기", "Compartilhar %@", "分享 %@"],
  copied: ["Link copied", "Link kopiert", "Enlace copiado", "Lien copié", "Link copiato", "リンクをコピーしました", "링크를 복사했습니다", "Link copiado", "链接已复制"],
  apps: ["My Other Apps", "Meine anderen Apps", "Mis otras apps", "Mes autres apps", "Le mie altre app", "ほかのApp", "제가 만든 다른 앱", "Meus outros apps", "我的其他 App"],
  apps_sub: ["Built by one person, same care", "Von einer Person entwickelt, mit derselben Sorgfalt", "Hechas por una persona, con el mismo cuidado", "Développé par une seule personne, avec le même soin", "Sviluppate da una sola persona, con la stessa cura", "どれも個人が同じこだわりで開発", "한 사람이, 같은 정성으로 만듭니다", "Feito por uma só pessoa, com o mesmo cuidado", "一个人开发，同样用心"],
  why_rate: ["%@ is made by one person, with no ads, no tracking, and no venture money behind it. A rating takes ten seconds and genuinely decides whether anyone else ever sees it.",
    "%@ wird von einer einzelnen Person entwickelt – ohne Werbung, ohne Tracking und ohne Risikokapital im Hintergrund. Eine Bewertung dauert zehn Sekunden und entscheidet ganz real darüber, ob die App jemals von jemand anderem gesehen wird.",
    "%@ lo hace una sola persona, sin anuncios, sin seguimiento y sin capital de riesgo detrás. Dejar una valoración lleva diez segundos y es lo que de verdad decide si alguien más llega a conocer la app.",
    "%@ est développé par une seule personne, sans publicité, sans suivi et sans capital-risque. Une note prend dix secondes et détermine vraiment si quelqu'un d'autre le découvrira un jour.",
    "%@ è realizzato da una sola persona, senza pubblicità, senza tracciamento e senza capitali di rischio alle spalle. Lasciare una valutazione richiede dieci secondi e decide davvero se qualcun altro lo scoprirà.",
    "%@ は個人が開発しており、広告もトラッキングもベンチャー資金もありません。評価は10秒で終わりますが、ほかの誰かの目に触れるかどうかを本当に左右します。",
    "%@은(는) 광고도, 추적도, 투자금도 없이 한 사람이 만드는 앱입니다. 평가는 10초면 끝나지만, 다른 사람이 이 앱을 발견할 수 있을지를 실제로 좌우합니다.",
    "%@ é feito por uma só pessoa, sem anúncios, sem rastreamento e sem capital de risco por trás. Uma avaliação leva dez segundos e realmente decide se mais alguém vai conhecê-lo.",
    "%@ 由一个人独立开发，没有广告，没有跟踪，背后也没有风险投资。评分只需十秒，却真的决定了还有没有别人能看到它。"],
  fund: ["Support Future Development", "Weiterentwicklung unterstützen", "Apoyar el desarrollo futuro", "Soutenir le développement", "Sostieni lo sviluppo futuro", "今後の開発を支援する", "향후 개발 지원하기", "Apoiar o desenvolvimento futuro", "支持未来开发"],
  fund_sub: ["Free, no ads — help fund what comes next", "Kostenlos, ohne Werbung – hilf mit, das Nächste zu finanzieren", "Gratis, sin anuncios: ayuda a financiar lo que viene", "Gratuit, sans publicité — aidez à financer la suite", "Gratis, senza pubblicità: aiuta a finanziare ciò che verrà", "無料・広告なし。次の開発を支えてください", "무료, 광고 없음 — 다음 개발을 후원해 주세요", "Grátis, sem anúncios — ajude a financiar o que vem a seguir", "免费、无广告——帮助资助接下来的开发"],
};
export const SUPPORT_LANGUAGES = L;
export const SUPPORT_STRINGS = T;

/** The language to use: ?lang= (for testing), else the browser's, matched to the nine we have. */
export function pickLanguage(want) {
  const w = String(want || "").toLowerCase();
  if (w.startsWith("zh")) return "zh-Hans";
  if (w.startsWith("pt")) return "pt-BR";
  return L.find((l) => l.toLowerCase() === w.split("-")[0]) || "en";
}
export const tr = (lang, key, name = "SnapEye") => (T[key][Math.max(0, L.indexOf(lang))] ?? T[key][0]).replace("%@", name);

const ICON = {
  bug: '<path d="M9 9a3 3 0 0 1 6 0v6a3 3 0 0 1-6 0zM3 13h3M18 13h3M5 6l3 2M19 6l-3 2M5 20l3-2M19 20l-3-2"/>',
  feature: '<path d="M9 18h6M10 21h4M12 3a6 6 0 0 0-4 10.5c.7.7 1 1.5 1 2.5h6c0-1 .3-1.8 1-2.5A6 6 0 0 0 12 3z"/>',
  question: '<circle cx="12" cy="12" r="9"/><path d="M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.7.3-1 .9-1 1.7M12 17h.01"/>',
  star: '<path d="m12 3 2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1L3.2 9.5l6.1-.9z"/>',
  share: '<path d="M12 15V3M8 7l4-4 4 4M5 12v8h14v-8"/>',
  apps: '<rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5"/><rect x="4" y="13" width="7" height="7" rx="1.5"/><rect x="13" y="13" width="7" height="7" rx="1.5"/>',
  heart: '<path d="M12 20s-7-4.4-9-9a5 5 0 0 1 9-3 5 5 0 0 1 9 3c-2 4.6-9 9-9 9z"/>',
};
const ico = (k) => `<svg class="sico" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICON[k]}</svg>`;
const out = '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M14 4h6v6M20 4l-9 9M18 14v6H4V6h6"/></svg>';

/** funding: false in a build whose store does not allow outside funding links. */
export function supportCard({ lang, funding }) {
  const n = "SnapEye", t = (k) => tr(lang, k, n);
  const link = (id, key, href, icon, sub, extra = "") => `<a class="srow" data-testid="support-${id}" href="${esc(href)}" target="_blank" rel="noopener noreferrer" data-ext>${ico(icon)}<span class="stext"><b>${esc(t(key))}</b>${sub ? `<span class="muted small">${esc(t(sub))}</span>` : ""}</span><span class="muted">${out}</span></a>${extra}`;
  return `<div class="card support" data-testid="support" lang="${lang}">
    <h3>${esc(t("header_feedback"))}</h3>
    <div class="slist">${link("bug", "bug", SUPPORT_LINKS.issues, "bug")}${link("feature", "feature", SUPPORT_LINKS.issues, "feature")}${link("question", "question", SUPPORT_LINKS.faq, "question")}</div>
    <p class="muted small">${esc(t("why_write"))}</p>
    <h3>${esc(t("enjoying"))}</h3>
    <div class="slist">${link("star", "star", SUPPORT_LINKS.repo, "star", "star_sub")}
      <button class="srow" data-testid="support-share" data-share>${ico("share")}<span class="stext"><b>${esc(t("share"))}</b><span class="muted small" data-copied hidden>${esc(t("copied"))}</span></span></button>
      ${link("apps", "apps", SUPPORT_LINKS.apps, "apps", "apps_sub")}
      ${funding ? link("fund", "fund", SUPPORT_LINKS.support, "heart", "fund_sub") : ""}</div>
    <p class="muted small">${esc(t("why_rate"))}</p>
  </div>`;
}

/** Opens links in the system browser from the desktop app (the web view must not navigate away). */
export function mountSupport(root, ctx) {
  const inv = window.__TAURI__?.core?.invoke;
  root.querySelectorAll("a[data-ext]").forEach((a) => a.addEventListener("click", (e) => {
    if (!inv) return; e.preventDefault();
    inv("studio_open_url", { url: a.href }).catch((err) => { ctx.ui.error = err?.message || String(err); ctx.send("dismiss_notice", 0); });
  }));
  const share = root.querySelector("[data-share]");
  share?.addEventListener("click", async () => {
    const url = SUPPORT_LINKS.page;
    try { if (navigator.share) { await navigator.share({ title: "SnapEye", url }); return; } } catch (e) { if (e?.name === "AbortError") return; }
    try { await navigator.clipboard.writeText(url); root.querySelector("[data-copied]").hidden = false; } catch {}
  });
}

/** Whether the funding row belongs in this build (the desktop app knows its own store; a browser tab: yes). */
export async function fundingAllowed() {
  const inv = window.__TAURI__?.core?.invoke;
  if (inv) { try { return !!(await inv("studio_support_info")).funding; } catch { return true; } }
  return !new URLSearchParams(location.search).has("store");
}
