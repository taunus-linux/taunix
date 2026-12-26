use super::*;

fn every_char() -> Vec<char> {
    let mut v = Vec::new();
    for l in &LAYERS {
        for r in &l.rows {
            v.extend(r.keys.iter().filter(|k| k.kind == Kind::Char).flat_map(|k| k.value.chars()));
        }
    }
    for r in NUMPAD {
        v.extend(r.iter().filter(|k| k.kind == Kind::Char).flat_map(|k| k.value.chars()));
    }
    for (b, alts) in ALTERNATES {
        v.push(*b);
        for a in alts.chars() {
            v.push(a);
            v.push(upper(a));
        }
    }
    v
}

#[test]
fn everything_is_typeable() {
    let missing: Vec<_> = every_char().into_iter().filter(|c| keys_for(*c).is_none()).collect();
    assert!(missing.is_empty(), "no key code for {missing:?}");
}

#[test]
fn evdev_spot_checks() {
    assert_eq!(keys_for('q'), Some((16, 0)));
    assert_eq!(keys_for('Q'), Some((16, SHIFT)));
    assert_eq!((keys_for('a'), keys_for('m')), (Some((30, 0)), Some((50, 0))));
    assert_eq!(
        (keys_for('1'), keys_for('0'), keys_for('-')),
        (Some((2, 0)), Some((11, 0)), Some((12, 0)))
    );
    assert_eq!((keys_for('@'), keys_for('?')), (Some((3, SHIFT)), Some((53, SHIFT))));
    assert_eq!((keys_for(' '), keys_for('`')), (Some((57, 0)), Some((41, 0))));
    assert_eq!((keys_for('ä'), keys_for('Ä')), (Some((16, ALTGR)), Some((16, ALTGR | SHIFT))));
    assert_eq!((keys_for('€'), keys_for('ß')), (Some((6, ALTGR)), Some((31, ALTGR))));
    assert_eq!(upper('ß'), 'ß');
    assert_eq!(upper('ö'), 'Ö');
}

#[test]
fn layout_geometry() {
    for l in &LAYERS {
        for r in &l.rows {
            let w = r.indent * 2.0 + r.keys.iter().map(|k| k.width).sum::<f32>();
            assert!((w - 10.0).abs() < 1e-6, "{} row is {w} units", l.name);
            for k in r.keys {
                if k.kind == Kind::Mode {
                    assert!(LAYERS.iter().any(|l| l.name == k.value), "{}", k.value);
                }
            }
        }
    }
    for r in NUMPAD {
        assert_eq!(r.iter().map(|k| k.width).sum::<f32>(), 4.0);
        assert!(!r.iter().any(|k| k.kind == Kind::Enter), "Enter lives on the main block only");
    }
    for (d, s) in SHIFT_DIGITS {
        assert_eq!(keys_for(*s), Some((keys_for(*d).unwrap().0, SHIFT)));
    }
    assert!(KEYMAP.contains("us(altgr-intl)"));
}

#[test]
fn typeable_count() {
    // catches an entry lost from (or doubled in) the level tables
    assert_eq!(typeable(), 141);
}

#[test]
fn addresses_need_no_other_layer() {
    let letters: Vec<Key> = layer("abc").rows.iter().flat_map(|r| r.keys.iter().copied()).collect();
    assert!(letters.iter().any(|k| k.value == "@") && letters.iter().any(|k| k.value == "."));
    assert!(alternates('.').contains('/') && alternates('.').contains(':'));
}

#[test]
fn one_backspace_at_a_time() {
    for l in &LAYERS {
        let all = l.rows.iter().flat_map(|r| r.keys).chain(NUMPAD.iter().copied().flatten());
        assert_eq!(all.filter(|k| k.kind == Kind::Back).count(), 1, "{}", l.name);
    }
}
