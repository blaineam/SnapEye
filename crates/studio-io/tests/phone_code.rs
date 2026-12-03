use studio_io::phone_code::*;

/// Produced by `encodeCode` in docs/app/phone.js (Node 24) for the SDP below.
const FROM_JS: &str = "1LYzBCoJAGIRfZdhzrvuvpinsobAgCJGsTl1ErYRyRVchoncPzdMwzDffhxkWMn27lS1bsI6FbFDi2l5rrSwQJPYx9okLkj4XXHAat05ZYxglMLGZure6b8LNOY4OWwhM1EsNVVFqBDhHiX06pPbxlNjp-pLsEHgjkavZLib37GrLfND18_1veVYXVZGZMiQQ-qKBJHICx6clgQLJyVtx4lJg6TqSYN4NHroz45t9fw";

#[test]
fn reads_a_code_made_by_the_browser() {
    let d = decode(FROM_JS).unwrap();
    assert_eq!(d.kind, "offer");
    assert!(d.sdp.starts_with("v=0\r\no=- 1 2 IN IP4 127.0.0.1"));
    assert!(d.sdp.contains("a=group:BUNDLE 0 1"));
    assert_eq!(
        host_candidates(&d.sdp),
        vec![("192.168.1.20".to_owned(), 54321)]
    );
    // And what we write, the browser can read: same JSON, same framing, deflate-raw.
    let again = encode(&d);
    assert_eq!(decode(&again).unwrap(), d);
}
