use super::*;

#[test]
fn menu_actions_keep_identity_even_when_labels_collide() {
    let a = Entry::new("Same".into(), Action::Start(10));
    let b = Entry::new("Same".into(), Action::Start(11));
    assert_ne!(a, b);
    let unsafe_label = Entry::new(format!("a\t{}\0", "竹".repeat(100)), Action::Download(2));
    assert!(!unsafe_label.label.contains(char::is_control));
    assert!(unsafe_label.label.chars().count() <= 81);
}

#[test]
fn tray_mark_has_opaque_background_and_visible_bamboo_at_each_resolution() {
    for n in [16, 22, 32, 48] {
        let data = icon::argb(n);
        assert_eq!(data.len(), n * n * 4);
        assert!(data.chunks_exact(4).all(|px| px[0] == 255));
        assert!(data.chunks_exact(4).any(|px| px[2] > 185));
        assert!(
            data.chunks_exact(4)
                .any(|px| px[1] > 140 && px[1] > px[2] && px[2] > px[3])
        );
    }
}
