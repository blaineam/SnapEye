#![allow(clippy::needless_range_loop)]
use studio_color::cdl::{Cdl, Grade};
use studio_color::lut::{Lut3d, LutError};
use studio_color::scopes;
use studio_color::space::*;
use studio_color::stats::Stats;
use studio_color::{wb, Picture};

#[test]
fn ciede2000_matches_the_published_test_data() {
    // Sharma, Wu and Dalal (2005), supplementary test data.
    let cases = [
        ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
        ([50.0, 3.1571, -77.2803], [50.0, 0.0, -82.7485], 2.8615),
        ([50.0, 2.8361, -74.0200], [50.0, 0.0, -82.7485], 3.4412),
        ([50.0, -1.3802, -84.2814], [50.0, 0.0, -82.7485], 1.0000),
        ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
        ([50.0, 2.5, 0.0], [50.0, 0.0, -2.5], 4.3065),
        ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
        ([50.0, 2.5, 0.0], [61.0, -5.0, 29.0], 22.8977),
        ([50.0, 2.5, 0.0], [56.0, -27.0, -3.0], 31.9030),
        (
            [60.2574, -34.0099, 36.2677],
            [60.4626, -34.1751, 39.4387],
            1.2644,
        ),
    ];
    for (a, b, want) in cases {
        let got = delta_e_2000(a, b);
        assert!((got - want).abs() < 2e-3, "{a:?} {b:?}: {got} vs {want}");
        let back = delta_e_2000(b, a);
        assert!((got - back).abs() < 1e-3, "symmetric");
    }
}

#[test]
fn transfer_functions_round_trip_and_hit_the_anchors() {
    for i in 0..=255u8 {
        assert_eq!(encode8(decode8(i)), i);
    }
    assert!((srgb_to_linear(0.5) - 0.2140).abs() < 1e-3);
    assert!((linear_to_srgb(0.18) - 0.4614).abs() < 1e-3);
    for v in [0.0f32, 0.01, 0.2, 0.5, 1.0] {
        assert!((rec709_to_linear(linear_to_rec709(v)) - v).abs() < 1e-4);
    }
}

#[test]
fn lab_and_oklab_round_trip_and_white_is_neutral() {
    let white = linear_to_lab([1.0; 3]);
    assert!((white[0] - 100.0).abs() < 0.05 && white[1].abs() < 0.05 && white[2].abs() < 0.05);
    for c in [[0.2f32, 0.5, 0.1], [0.9, 0.1, 0.4], [0.02, 0.02, 0.02]] {
        let b = lab_to_linear(linear_to_lab(c));
        let o = oklab_to_linear(linear_to_oklab(c));
        for k in 0..3 {
            assert!((b[k] - c[k]).abs() < 1e-3, "lab {c:?} {b:?}");
            assert!((o[k] - c[k]).abs() < 1e-3, "oklab {c:?} {o:?}");
        }
    }
    let ok = linear_to_oklab([1.0; 3]);
    assert!((ok[0] - 1.0).abs() < 1e-3 && ok[1].abs() < 1e-3);
}

#[test]
fn matrix_inverse() {
    let m = Mat3([[1.0, 0.2, 0.0], [0.1, 0.9, 0.3], [0.0, 0.2, 1.1]]);
    let p = m.mul(&m.inverse().unwrap());
    for i in 0..3 {
        for j in 0..3 {
            assert!((p.0[i][j] - if i == j { 1.0 } else { 0.0 }).abs() < 1e-5);
        }
    }
    assert!(Mat3([[1.0; 3]; 3]).inverse().is_none());
}

#[test]
fn cdl_identity_and_known_values() {
    assert_eq!(Cdl::IDENTITY.apply([0.3, 0.5, 0.7]), [0.3, 0.5, 0.7]);
    let c = Cdl {
        slope: [2.0, 1.0, 1.0],
        offset: [0.0, 0.1, 0.0],
        power: [1.0, 1.0, 2.0],
        saturation: 1.0,
    };
    let o = c.apply([0.25, 0.25, 0.5]);
    assert!((o[0] - 0.5).abs() < 1e-6 && (o[1] - 0.35).abs() < 1e-6 && (o[2] - 0.25).abs() < 1e-6);
    let grey = Cdl {
        saturation: 0.0,
        ..Cdl::IDENTITY
    }
    .apply([0.8, 0.2, 0.2]);
    assert!((grey[0] - grey[1]).abs() < 1e-6 && (grey[1] - grey[2]).abs() < 1e-6);
}

#[test]
fn cube_files_round_trip_and_reject_what_they_do_not_support() {
    let g = Grade {
        cdl: Cdl {
            slope: [1.1, 1.0, 0.9],
            ..Cdl::IDENTITY
        },
        ..Grade::identity()
    };
    let lut = g.bake_lut(17);
    let text = lut.to_cube("test");
    let back = Lut3d::from_cube(&text).unwrap();
    assert!(lut.max_diff(&back) < 1e-5);
    // Baked LUT agrees with the grade it came from.
    for p in [[10u8, 200, 90], [255, 255, 255], [0, 0, 0], [128, 64, 32]] {
        let a = g.apply_rgb8(p);
        let baked = Grade {
            lut: Some(lut.clone()),
            ..Grade::identity()
        }
        .apply_rgb8(p);
        for k in 0..3 {
            assert!(a[k].abs_diff(baked[k]) <= 2, "{p:?}: {a:?} vs {baked:?}");
        }
    }
    assert!(matches!(
        Lut3d::from_cube("LUT_1D_SIZE 4\n0 0 0\n"),
        Err(LutError::Unsupported(_))
    ));
    assert!(matches!(
        Lut3d::from_cube("LUT_3D_SIZE 2\n0 0 0\n"),
        Err(LutError::Count { .. })
    ));
    assert!(Lut3d::from_cube("LUT_3D_SIZE 2\n0 0 x\n").is_err());
    assert!(Lut3d::from_cube("# comment only\n").is_err());
    let id = Lut3d::identity(5);
    let o = id.sample([0.3, 0.6, 0.9]);
    assert!((o[0] - 0.3).abs() < 1e-6 && (o[1] - 0.6).abs() < 1e-6 && (o[2] - 0.9).abs() < 1e-6);
}

fn solid(w: u32, h: u32, px: [u8; 3]) -> Vec<u8> {
    (0..w * h)
        .flat_map(|_| [px[0], px[1], px[2], 255])
        .collect()
}

#[test]
fn stats_percentiles_and_means() {
    let (w, h) = (16, 16);
    let mut d = Vec::new();
    for y in 0..h {
        for _ in 0..w {
            let v = if y < 8 { 50 } else { 200 };
            d.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let s = Stats::of(Picture::new(w, h, &d), 1);
    assert_eq!(s.count, 256);
    assert!((s.percentile(0, 0.25) - 50.0 / 255.0).abs() < 0.01);
    assert!((s.percentile(0, 0.75) - 200.0 / 255.0).abs() < 0.01);
    assert!(s.mean_chroma < 1e-3);
}

#[test]
fn white_balance_estimators_recover_a_cast() {
    // A grey scene shot through a warm cast: r up, b down.
    let (w, h) = (32, 32);
    let mut d = Vec::new();
    for i in 0..w * h {
        let v = 0.05 + 0.6 * (i as f32 / (w * h) as f32);
        let p = [encode8(v * 1.3), encode8(v), encode8(v * 0.7)];
        d.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    let pic = Picture::new(w, h, &d);
    for est in [wb::grey_world(pic, 1), wb::neutral_areas(pic, 1)] {
        assert!((est.gains[0] - 1.0 / 1.3).abs() < 0.05, "{est:?}");
        assert!((est.gains[2] - 1.0 / 0.7).abs() < 0.12, "{est:?}");
    }
    let wp = wb::white_patch(pic, 1, 0.05);
    assert!((wp.gains[0] - 1.0 / 1.3).abs() < 0.1, "{wp:?}");
    let (cct, _) = wb::grey_world(pic, 1).illuminant_cct_tint();
    assert!(
        cct < 5500.0,
        "a warm cast reads as a low colour temperature: {cct}"
    );
    // A neutral picture needs no correction.
    let n = solid(8, 8, [120, 120, 120]);
    let g = wb::grey_world(Picture::new(8, 8, &n), 1);
    assert_eq!(g.gains, [1.0; 3]);
}

#[test]
fn scopes_put_known_pictures_in_known_places() {
    let d = solid(8, 8, [255, 0, 0]);
    let pic = Picture::new(8, 8, &d);
    let wf = scopes::waveform(pic, 4, 64);
    // red luma = 0.2126*255 = 54 -> row from the top
    let col_sum: u32 = (0..64).map(|r| wf.at(0, r)).sum();
    assert_eq!(col_sum, 16);
    let par = scopes::parade(pic, 4, 32);
    assert_eq!(par.cols, 12);
    assert_eq!((0..32).map(|r| par.at(0, r)).sum::<u32>(), 16);
    assert_eq!(par.at(0, 0), 16, "red channel is at full scale (top row)");
    assert_eq!(par.at(4, 31), 16, "green is at zero (bottom row)");
    let vs = scopes::vectorscope(pic, 33);
    assert_eq!(vs.counts.iter().sum::<u32>(), 64);
    assert_eq!(vs.at(12, 0), 64, "pure red: top edge, left of centre");
    let grey = solid(8, 8, [100, 100, 100]);
    let v = scopes::vectorscope(Picture::new(8, 8, &grey), 33);
    assert_eq!(v.at(16, 16), 64, "grey sits in the centre");
    let h = scopes::histogram(pic);
    assert_eq!(h[0][255], 64);
    assert_eq!(h[1][0], 64);
    assert_eq!(scopes::to_gray(&v).len(), 33 * 33);
}
