use studio_color::compare::*;
use studio_color::gamut::*;
use studio_color::scopes::{self, Kind};
use studio_color::space::Mat3;
use studio_color::Picture;

fn close(a: &Mat3, b: [[f32; 3]; 3], tol: f32) {
    for i in 0..3 {
        for j in 0..3 {
            assert!(
                (a.0[i][j] - b[i][j]).abs() < tol,
                "[{i}][{j}] {} vs {}",
                a.0[i][j],
                b[i][j]
            );
        }
    }
}

#[test]
fn rgb_to_xyz_matrices_match_the_published_ones() {
    // sRGB: IEC 61966-2-1; P3 D65: SMPTE EG 432-1 as Apple prints it; Rec.2020: ITU-R BT.2020.
    close(
        &to_xyz(Gamut::Rec709),
        [
            [0.4124, 0.3576, 0.1805],
            [0.2126, 0.7152, 0.0722],
            [0.0193, 0.1192, 0.9505],
        ],
        2e-4,
    );
    close(
        &to_xyz(Gamut::DisplayP3),
        [
            [0.4866, 0.2657, 0.1982],
            [0.2290, 0.6917, 0.0793],
            [0.0000, 0.0451, 1.0439],
        ],
        2e-4,
    );
    close(
        &to_xyz(Gamut::Rec2020),
        [
            [0.6370, 0.1446, 0.1689],
            [0.2627, 0.6780, 0.0593],
            [0.0000, 0.0281, 1.0610],
        ],
        2e-4,
    );
}

#[test]
fn gamut_conversions_match_the_published_ones_and_round_trip() {
    close(
        &convert(Gamut::Rec709, Gamut::DisplayP3),
        [
            [0.8225, 0.1774, 0.0000],
            [0.0332, 0.9669, 0.0000],
            [0.0171, 0.0724, 0.9108],
        ],
        3e-4,
    );
    close(
        &convert(Gamut::Rec709, Gamut::Rec2020),
        [
            [0.6274, 0.3293, 0.0433],
            [0.0691, 0.9195, 0.0114],
            [0.0164, 0.0880, 0.8956],
        ],
        3e-4,
    );
    for g in [Gamut::Rec709, Gamut::DisplayP3, Gamut::Rec2020] {
        // White stays white and the round trip returns the colour.
        let w = convert(g, Gamut::Rec2020).apply([1.0, 1.0, 1.0]);
        assert!(w.iter().all(|v| (v - 1.0).abs() < 1e-4), "{g:?} {w:?}");
        let c = [0.2, 0.6, 0.35];
        let there = convert(g, Gamut::DisplayP3).apply(c);
        let back = convert(Gamut::DisplayP3, g).apply(there);
        assert!(back.iter().zip(c).all(|(a, b)| (a - b).abs() < 1e-4));
    }
}

#[test]
fn p3_red_is_outside_srgb_and_compress_keeps_it_red_and_in_range() {
    let p3_red = [1.0, 0.0, 0.0];
    let s = convert(Gamut::DisplayP3, Gamut::Rec709).apply(p3_red);
    assert!(s[0] > 1.0 && s[1] < 0.0, "{s:?}");
    let c = compress(s, [0.2126, 0.7152, 0.0722]);
    assert!(c.iter().all(|v| (0.0..=1.0).contains(v)), "{c:?}");
    assert!(c[0] > c[1] && c[0] > c[2], "still red: {c:?}");
    // A colour already in range is untouched.
    assert_eq!(
        compress([0.2, 0.3, 0.4], [0.2126, 0.7152, 0.0722]),
        [0.2, 0.3, 0.4]
    );
}

#[test]
fn transfer_curves_hit_their_published_points() {
    // ST 2084: 0 -> 0, 10 000 cd/m2 -> 1, 100 cd/m2 -> about 0.508, 203 cd/m2 (HDR white) -> about 0.581.
    assert!(pq_encode(0.0).abs() < 1e-6);
    assert!((pq_encode(1.0) - 1.0).abs() < 1e-6);
    assert!((pq_encode(100.0 / 10000.0) - 0.5081).abs() < 1e-3);
    assert!((pq_encode(203.0 / 10000.0) - 0.581).abs() < 2e-3);
    // BT.2100 HLG: 1/12 -> 0.5, 1 -> 1.
    assert!((hlg_encode(1.0 / 12.0) - 0.5).abs() < 1e-5);
    assert!((hlg_encode(1.0) - 1.0).abs() < 1e-4);
    // Rec.2020 matches Rec.709 to within a hair at 10 bit; the toe is 4.5x.
    assert!((linear_to_rec2020(0.01) - 0.045).abs() < 1e-6);
    for i in 0..=100 {
        let v = i as f32 / 100.0;
        assert!((rec2020_to_linear(linear_to_rec2020(v)) - v).abs() < 1e-4);
        assert!((pq_decode(pq_encode(v)) - v).abs() < 2e-3 * v.max(0.05) + 1e-5);
        assert!((hlg_decode(hlg_encode(v)) - v).abs() < 1e-4);
    }
}

fn flat(w: u32, h: u32, c: [u8; 3]) -> Vec<u8> {
    (0..w * h).flat_map(|_| [c[0], c[1], c[2], 255]).collect()
}

#[test]
fn compare_views_have_the_right_shape_and_content() {
    let (a, b) = (flat(4, 2, [200, 0, 0]), flat(4, 2, [0, 0, 200]));
    let (pa, pb) = (Picture::new(4, 2, &a), Picture::new(4, 2, &b));
    let (w, h, sbs) = side_by_side(pa, pb);
    assert_eq!((w, h), (9, 2));
    assert_eq!(&sbs[0..4], &[200, 0, 0, 255]);
    assert_eq!(&sbs[4 * 4..4 * 4 + 4], &[255, 255, 255, 255], "divider");
    assert_eq!(&sbs[5 * 4..5 * 4 + 4], &[0, 0, 200, 255]);
    let s = split(pa, pb, 2);
    assert_eq!(&s[0..4], &[200, 0, 0, 255]);
    assert_eq!(&s[2 * 4..2 * 4 + 4], &[255, 255, 255, 255]);
    assert_eq!(&s[3 * 4..3 * 4 + 4], &[0, 0, 200, 255]);
    assert_eq!(&split(pa, pb, 0)[4..8], &[0, 0, 200, 255]);
    assert_eq!(&split(pa, pb, 99)[0..4], &[200, 0, 0, 255]);
}

#[test]
fn difference_is_black_for_equal_pictures_and_grows_with_error() {
    let a = flat(8, 8, [120, 120, 120]);
    let b = flat(8, 8, [125, 120, 120]);
    let c = flat(8, 8, [180, 120, 120]);
    let pa = Picture::new(8, 8, &a);
    assert!(difference(pa, pa, 40.0).chunks(4).all(|p| p[0] == 0));
    let small = difference(pa, Picture::new(8, 8, &b), 40.0)[0];
    let big = difference(pa, Picture::new(8, 8, &c), 40.0)[0];
    assert!(small > 0 && big > small, "{small} {big}");
    let (mean, p95) = difference_stats(pa, Picture::new(8, 8, &c));
    assert!(mean > 5.0 && (p95 - mean).abs() < 1e-3, "{mean} {p95}");
    assert_eq!(difference_stats(pa, pa), (0.0, 0.0));
}

#[test]
fn scopes_render_a_graticule_and_a_trace_where_the_signal_is() {
    let grey = flat(16, 16, [128, 128, 128]);
    let pic = Picture::new(16, 16, &grey);
    let g = scopes::waveform(pic, 16, 64);
    let img = scopes::render(&g, Kind::Waveform);
    assert_eq!(img.len(), 16 * 64 * 4);
    // Trace row for level 128 is bright green; the 100 % graticule row is the grey line.
    let row = 63 - 128 * 63 / 255;
    let i = (row * 16 + 5) * 4;
    assert!(img[i + 1] > 200 && img[i] < 160, "{:?}", &img[i..i + 4]);
    assert_eq!(&img[12..15], &[58, 64, 74]);
    // Neutral on the vectorscope sits in the centre, white.
    let v = scopes::render(&scopes::vectorscope(pic, 65), Kind::Vectorscope);
    let c = (32 * 65 + 32) * 4;
    assert!(v[c] > 240 && v[c + 1] > 240 && v[c + 2] > 240);
    // A red picture lights only the red third of the parade.
    let red = flat(16, 16, [250, 5, 5]);
    let p = scopes::render(
        &scopes::parade(Picture::new(16, 16, &red), 8, 64),
        Kind::Parade,
    );
    let at = |third: usize, level: usize| {
        let r = 63 - level * 63 / 255;
        let i = (r * 24 + third * 8 + 3) * 4;
        [p[i], p[i + 1], p[i + 2]]
    };
    let (rr, gg, bb) = (at(0, 250), at(1, 5), at(2, 5));
    assert!(
        rr[0] > 200 && rr[1] < 130,
        "red trace is red and high: {rr:?}"
    );
    assert!(
        gg[1] > 200 && gg[0] < 130,
        "green trace is green and low: {gg:?}"
    );
    assert!(
        bb[2] > 200 && bb[0] < 130,
        "blue trace is blue and low: {bb:?}"
    );
    let top_of_green = at(1, 250);
    assert!(
        top_of_green[1] < 80,
        "no green trace up at 250: {top_of_green:?}"
    );
}
