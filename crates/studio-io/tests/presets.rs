//! The preset table every platform shows: every entry makes a valid destination, every address parses
//! like the real connector parses it, everything is in nine languages, and every service names the
//! pages its facts came from.
use std::sync::Arc;
use studio_io::broadcast::{Broadcaster, DestKind};
use studio_io::presets::{all, find, Loc, PASTE_ADDRESS};
use studio_io::rtmp::RtmpUrl;
use studio_io::secrets::{MemoryStore, SecretStore};

fn filled(l: &Loc) -> bool {
    l.all().iter().all(|t| !t.trim().is_empty())
}

#[test]
fn every_preset_makes_a_valid_destination() {
    let store: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let mut b = Broadcaster::new(store, None);
    for p in all() {
        // Where the service gives no fixed address the person pastes one; use a stand-in for the check.
        let url = if p.url.is_empty() {
            "rtmp://example.invalid/live"
        } else {
            p.url
        };
        let url = if p.kind == DestKind::Srt {
            "example.invalid:9000"
        } else if p.kind == DestKind::Whip {
            "https://example.invalid/whip"
        } else {
            url
        };
        b.upsert(p.spec(p.id, None, Some(url)))
            .unwrap_or_else(|e| panic!("{}: {e}", p.id));
        assert!(
            p.width >= 160 && p.height >= 90 && (5..=60).contains(&p.fps),
            "{}",
            p.id
        );
        assert!(p.video_kbps >= 300 && p.audio_kbps >= 64, "{}", p.id);
        assert_eq!(p.keyframe_secs, 2, "{}", p.id);
    }
    assert!(find("nope").is_none());
    assert!(all().len() >= 12);
}

#[test]
fn fixed_addresses_and_regions_parse() {
    for p in all()
        .iter()
        .filter(|p| p.kind == DestKind::Rtmp && !p.url.is_empty())
    {
        RtmpUrl::new(p.url, "key").unwrap_or_else(|e| panic!("{}: {e}", p.id));
        for r in p.regions {
            RtmpUrl::new(r.url, "key").unwrap_or_else(|e| panic!("{} {}: {e}", p.id, r.id));
            assert!(filled(&r.name), "{} {}", p.id, r.id);
        }
        if let Some(first) = p.regions.first() {
            assert_eq!(
                first.url, p.url,
                "{}: the first region is the default",
                p.id
            );
        }
        assert_eq!(p.url_for(Some("no-such-region")), p.url);
    }
    let mux = find("mux").unwrap();
    assert_eq!(
        mux.url_for(Some("us-west")),
        "rtmps://us-west.live.mux.com/app"
    );
}

#[test]
fn everything_is_in_nine_languages() {
    for p in all() {
        assert!(filled(&p.where_to_find), "{}", p.id);
        // Not just the English copied over.
        let en = p.where_to_find.en;
        assert!(
            p.where_to_find.all()[1..].iter().all(|t| *t != en),
            "{} has an untranslated line",
            p.id
        );
    }
    assert!(filled(&PASTE_ADDRESS));
    assert_eq!(PASTE_ADDRESS.get("de-DE"), PASTE_ADDRESS.de);
    assert_eq!(PASTE_ADDRESS.get("pt_BR"), PASTE_ADDRESS.pt_br);
    assert_eq!(PASTE_ADDRESS.get("zh-Hans-CN"), PASTE_ADDRESS.zh_hans);
    assert_eq!(PASTE_ADDRESS.get("sv"), PASTE_ADDRESS.en);
}

#[test]
fn every_service_names_where_its_facts_came_from() {
    for p in all() {
        assert_eq!(p.is_custom(), p.sources.is_empty(), "{}", p.id);
        if p.is_custom() {
            assert!(p.url.is_empty(), "{}: a custom entry has no address", p.id);
        }
        for s in p.sources {
            assert!(s.url.starts_with("https://"), "{}: {}", p.id, s.url);
            assert!(
                s.read.len() == 10 && s.read.starts_with("20"),
                "{}: read date",
                p.id
            );
            assert!(s.how == "page" || s.how == "search excerpt", "{}", p.id);
        }
        // An address filled in for everybody must be backed by a source.
        assert!(p.url.is_empty() || !p.sources.is_empty(), "{}", p.id);
    }
    // Names are plain text, with no logos or marks.
    assert!(all().iter().all(|p| p.name.is_ascii()));
}

#[test]
fn services_without_a_fixed_address_say_where_both_values_are_shown() {
    use studio_io::presets::split_pasted_url;
    for p in all().iter().filter(|p| !p.is_custom() && p.url.is_empty()) {
        let en = p.where_to_find.en;
        assert!(en.starts_with("Copy the "), "{}: {en}", p.id);
        assert!(
            en.contains("URL") || en.contains("address"),
            "{}: names the address",
            p.id
        );
        assert!(en.to_lowercase().contains("key"), "{}: names the key", p.id);
    }
    assert_eq!(
        split_pasted_url("rtmps://a.rtmps.youtube.com:443/live2/abcd-1234-efgh"),
        Some((
            "rtmps://a.rtmps.youtube.com:443/live2".into(),
            "abcd-1234-efgh".into()
        ))
    );
    assert_eq!(
        split_pasted_url("  rtmp://ingest.example.net/app/live_123_abc  "),
        Some((
            "rtmp://ingest.example.net/app".into(),
            "live_123_abc".into()
        ))
    );
    // a key with a query (Facebook style) keeps its query
    assert_eq!(
        split_pasted_url("rtmps://live-api-s.facebook.com:443/rtmp/FB-1-0-abc?s_bl=1&s_psm=1"),
        Some((
            "rtmps://live-api-s.facebook.com:443/rtmp".into(),
            "FB-1-0-abc?s_bl=1&s_psm=1".into()
        ))
    );
    // a bare server address is left alone
    for bare in [
        "rtmps://live.cloudflare.com:443/live/",
        "rtmp://host/app",
        "rtmp://host",
        "srt://h:1",
        "https://x/y/z",
        "",
    ] {
        assert_eq!(split_pasted_url(bare), None, "{bare}");
    }
}
