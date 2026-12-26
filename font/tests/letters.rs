use font::{all, dot, find, has, HEIGHT, MISSING, WIDTH};
use std::collections::HashMap;

#[test]
fn every_letter_is_found_and_no_other() {
    let letters: Vec<char> = all().map(|(c, _)| c).collect();
    assert_eq!(letters.len(), 507);
    assert!(letters.windows(2).all(|w| w[0] < w[1]));
    for c in '\0'..=char::MAX {
        let here = letters.binary_search(&c).is_ok();
        assert_eq!(has(c), here, "{c:?}");
        assert_eq!(here && (c.is_control() || c.is_whitespace() && c != ' '), false, "{c:?}");
    }
    for (c, dots) in all() {
        assert!(std::ptr::eq(find(c).unwrap(), dots), "{c}");
    }
    assert!((' '..='~').all(has));
}

#[test]
fn letters_keep_to_their_room() {
    for (c, dots) in all() {
        // The last row stays empty, or lines would touch.
        assert!(dots.iter().all(|column| column >> (HEIGHT - 1) == 0), "{c}");
        assert_eq!(dots.iter().all(|column| *column == 0), c == ' ', "{c:?}");
        assert!(!dot(dots, WIDTH - 1, 0) && !dot(dots, 0, HEIGHT) && !dot(dots, usize::MAX, usize::MAX));
    }
    let e: Vec<String> = (0..HEIGHT).map(|y| (0..5).map(|x| if dot(find('é').unwrap(), x, y) { '#' } else { '.' }).collect()).collect();
    assert_eq!(e, EXPECTED_E);
}
const EXPECTED_E: [&str; 11] = [".....", "...#.", "..#..", ".....", ".###.", "#...#", "#####", "#....", ".###.", ".....", "....."];

/// Nothing passes for a missing letter, nor for another one except where print has the same
/// shape too. The cursor turns the dots of rows 1 to 8 around, and that is no letter either.
#[test]
fn only_letters_that_are_twins_in_print_look_the_same() {
    let mut shapes: HashMap<[u16; 5], String> = HashMap::new();
    for (c, dots) in all() {
        assert_ne!(*dots, MISSING, "{c}");
        shapes.entry(*dots).or_default().push(c);
    }
    let mut twins: Vec<&str> = shapes.values().filter(|s| s.chars().count() > 1).map(|s| s.as_str()).collect();
    twins.sort();
    assert_eq!(twins, TWINS);
    for (dots, c) in &shapes {
        assert!(!shapes.contains_key(&dots.map(|column| column ^ 0x1FE)), "{c}");
    }
}
const TWINS: &[&str] = &["3З", "AΑА", "BΒВ", "CС", "EΕЕ", "HΗН", "IΙІ", "JЈ", "KΚК", "MΜМ", "NΝ", "OΟО", "PΡР", "SЅ", "TΤТ", "XΧХ", "YΥ", "ZΖ", "aа", "cс", "eе", "iі", "jј", "oοо", "pр", "sѕ", "vν", "xх", "yу", "µμ", "ÁΆ", "ÈЀ", "ÉΈ", "ËЁ", "ÍΊ", "ÏΪЇ", "ÐĐ", "ÓΌ", "ÝΎ", "èѐ", "ëё", "ïї", "óό", "ħћ", "ĸκк", "ŸΫ", "ΓГ", "ΠП", "ΦФ", "τт", "φф"];
