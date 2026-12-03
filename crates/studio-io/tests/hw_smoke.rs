//! The real device back ends, without any device: they must load, enumerate and fail in words.
#![cfg(any(feature = "midi-hw", feature = "streamdeck-hw"))]

#[cfg(feature = "midi-hw")]
#[test]
fn midi_with_no_such_port_fails_in_words() {
    use studio_io::midi::hw::{input_names, MidirPort};
    use studio_io::midi::MidiSource;
    let _ = input_names(); // must not panic whatever the machine has
    let mut p = MidirPort::named("no such controller 7f3a");
    let e = p.connect(Box::new(|_| {})).unwrap_err();
    assert!(!e.is_empty());
}

#[cfg(feature = "streamdeck-hw")]
#[test]
fn stream_deck_enumeration_works_without_a_deck() {
    let found = studio_io::streamdeck::hw::find();
    // Whatever is plugged in is a known model; on a runner it is nothing.
    for (m, path) in found {
        assert!(m.keys >= 15 && !path.is_empty());
    }
    let e = studio_io::streamdeck::hw::HidDeck::open("/no/such/device").err();
    assert!(e.is_some());
}
